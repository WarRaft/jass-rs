//! Extract Function: whole statements of a function (lines selected, of
//! one block) made a function of their own, called where they were.
//!
//! The function's locals and parameters they use are worked out:
//! - one they read is a parameter (a JASS parameter is the function's
//!   own copy, so setting it there changes nothing outside);
//! - one they set that's read after them (or anywhere else in a loop
//!   around them, its next round) is the value the new function returns,
//!   `set x = F(...)` in their place; JASS returns one value, so two such
//!   refuse it;
//! - one they only set, read nowhere after, is a local of the new
//!   function; one only they use moves there whole (its `local` line
//!   with it, when its initial value reads no name and calls nothing:
//!   made later, it's the same).
//!
//! Refused, saying why: a `return` among them, an `exitwhen` of a loop
//! around them, a local array (JASS can't pass one), a local they declare
//! that's used after them, lines that aren't whole statements of one
//! block, a method's lines.
//!
//! Extract Local ([`extract_local`]): an expression selected made a local
//! of the function, the expression's place its name. JASS declares
//! locals at a function's top: the local goes after its last one, set
//! right above the statement (`set n = e`); an expression of a local's
//! initial value makes a local declared right above that one, and one
//! that reads nothing (literals) is the local's own initial value. Its
//! type is the expression's (a literal's, a name's, a call's, an
//! operator's). Refused when it would be made at another time: the right
//! side of an `and`/`or` that calls or reads an array (made only when the
//! left lets it), after a call of its statement when it reads a name (the
//! call may change it), an `elseif`'s condition, a `debug` statement's.

use std::collections::{BTreeSet, HashMap};

use crate::ast::{Expr, ExprKind, FunctionDecl, Stmt, TopLevel};
use crate::lexer::Dialect;
use crate::token::{Kw, TokenKind};

/// What Extract Function made.
#[derive(Debug, Clone, PartialEq)]
pub struct Extracted {
    /// The whole file after.
    pub text: String,
    /// The new function's first line (from 1) in `text`.
    pub line: usize,
    /// Its parameters, in order, and what it returns (None: nothing).
    pub params: Vec<String>,
    pub returns: Option<String>,
    /// The function the lines were in.
    pub from: String,
}

/// A use of a name in the function: its line, whether it reads, writes.
#[derive(Debug, Clone, Copy)]
struct Use {
    line: usize,
    read: bool,
    write: bool,
    /// At the selection's own level (not inside an `if` or `loop` of it).
    top: bool,
}

/// Lines `first` to `last` (from 1, both in; blank and comment lines at
/// their ends left out) of `src` made the function `name`: or why not.
pub fn extract_function(src: &str, dialect: Dialect, first: usize, last: usize, name: &str) -> Result<Extracted, String> {
    let program = crate::parse_with(src, dialect).map_err(|e| format!("the file doesn't parse ({}:{}): {}", e.line, e.col, e.message))?;
    let lexed = parser_rs::tokenize_lossy(src, dialect.spec());
    let endloops: Vec<usize> = lexed.tokens.iter().filter(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndLoop))).map(|t| t.line).collect();
    let endfunctions: Vec<usize> = lexed.tokens.iter().filter(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))).map(|t| t.line).collect();
    let lines: Vec<&str> = parser_rs::lines::split_inclusive(src).collect();
    let code = |n: usize| lines.get(n - 1).is_some_and(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"));
    // One name of the dialect: no keyword, no number.
    if !is_name(name, dialect) {
        return Err(format!("'{name}' isn't a name"));
    }
    let (mut first, mut last) = (first.max(1), last.min(lines.len()));
    while first <= last && !code(first) {
        first += 1;
    }
    while last >= first && !code(last) {
        last -= 1;
    }
    if first > last {
        return Err("no code selected".into());
    }
    // The function the lines are in.
    let end_of = |line: usize| endfunctions.iter().copied().find(|&e| e > line);
    let (f, f_end, private) = function_at(&program.items, first, &end_of).ok_or("not in a function (a method's lines aren't extracted)")?;
    if last >= f_end {
        return Err("the lines go past the function's end".into());
    }
    let stmt_end = |s: &Stmt| stmt_end(s, &endloops);
    // The block whose statements the lines are, and the loops around it.
    let mut loops: Vec<(usize, usize)> = Vec::new();
    let chosen = block_of(&f.body, first, last, &stmt_end, &mut loops).ok_or("the lines aren't whole statements of one block")?;
    for s in &chosen {
        let mut bad = None;
        visit(s, &mut |s, in_loop| match s {
            Stmt::Return { .. } => bad = Some("a return is among them"),
            Stmt::ExitWhen { .. } if !in_loop => bad = Some("an exitwhen of a loop around them is among them"),
            _ => {}
        }, false);
        if let Some(b) = bad {
            return Err(format!("not extracted: {b}"));
        }
    }
    // Every name the function's locals and parameters are, with its type.
    let mut types: HashMap<&str, (&str, bool)> = HashMap::new();
    let mut declared_at: HashMap<&str, (usize, Option<&Expr>)> = HashMap::new();
    for p in &f.sig.params {
        types.insert(&p.name, (&p.type_name, false));
    }
    let mut all_locals = Vec::new();
    for s in &f.body {
        visit(s, &mut |s, _| {
            if let Stmt::Local { .. } = s {
                all_locals.push(s.clone());
            }
        }, false);
    }
    for s in &all_locals {
        if let Stmt::Local { type_name, is_array, name, initializer, line, .. } = s {
            types.insert(name, (type_name, *is_array));
            declared_at.insert(name, (*line, initializer.as_ref()));
        }
    }
    // Their uses, by line.
    let mut uses: HashMap<String, Vec<Use>> = HashMap::new();
    for s in &f.body {
        record(s, &types, &mut uses, first, last, &chosen);
    }
    let inside = |u: &Use| (first..=last).contains(&u.line);
    let after = |u: &Use| u.line > last || loops.iter().any(|&(a, b)| (a..=b).contains(&u.line) && !(first..=last).contains(&u.line));
    let mut params: Vec<String> = Vec::new();
    let mut returned: Vec<String> = Vec::new();
    let mut own: Vec<String> = Vec::new();
    let mut moved: Vec<String> = Vec::new();
    // In the order they're first used among the lines.
    let mut order: Vec<(&String, usize)> = uses.iter().filter_map(|(n, us)| us.iter().filter(|u| inside(u)).map(|u| u.line).min().map(|l| (n, l))).collect();
    order.sort_by_key(|(n, l)| (*l, (*n).clone()));
    for (n, _) in order {
        let us = &uses[n];
        let (_, array) = types[n.as_str()];
        let decl = declared_at.get(n.as_str()).copied();
        // Declared among the lines: theirs; used after them, refused.
        if let Some((at, _)) = decl
            && (first..=last).contains(&at)
        {
            if us.iter().any(|u| !inside(u)) {
                return Err(format!("not extracted: '{n}' is declared among the lines and used after them"));
            }
            continue;
        }
        if array {
            return Err(format!("not extracted: '{n}' is a local array (JASS can't pass one)"));
        }
        let read_in = us.iter().any(|u| inside(u) && u.read);
        let write_in = us.iter().any(|u| inside(u) && u.write);
        let used_out = us.iter().any(|u| !inside(u) && decl.is_none_or(|(at, _)| u.line != at));
        let read_after = us.iter().any(|u| after(u) && u.read);
        // Used by these lines only: its local moves (a value made with no call).
        if !used_out
            && let Some((_, init)) = decl
            && init.is_none_or(|e| !reads_anything(e))
        {
            moved.push(n.clone());
            continue;
        }
        // Set first at the lines' own level, read only after that: the value before isn't wanted.
        let fresh = us.iter().filter(|u| inside(u) && u.write).min_by_key(|u| u.line).is_some_and(|u| u.top && !u.read && us.iter().filter(|r| inside(r) && r.read).all(|r| r.line > u.line));
        if write_in && read_after {
            returned.push(n.clone());
        }
        if fresh {
            own.push(n.clone());
        } else if read_in || write_in {
            params.push(n.clone());
        }
    }
    if returned.len() > 1 {
        return Err(format!("not extracted: {} are set here and read after (JASS returns one value)", returned.join(", ")));
    }
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let indent_of = |l: &str| l.len() - l.trim_start().len();
    let fn_line = lines[f.sig.line - 1];
    let f_indent = &fn_line[..indent_of(fn_line)];
    let body_indent = (first..=last).filter(|&n| !lines[n - 1].trim().is_empty()).map(|n| indent_of(lines[n - 1])).min().unwrap_or(0);
    let call_indent = &lines[first - 1][..indent_of(lines[first - 1])];
    let sig_params: Vec<String> = params.iter().map(|p| format!("{} {p}", types[p.as_str()].0)).collect();
    let returns = returned.first().map(|r| types[r.as_str()].0.to_string());
    let mut f_text = format!(
        "{f_indent}{}function {name} takes {} returns {}{nl}",
        if private { "private " } else { "" },
        if sig_params.is_empty() { "nothing".to_string() } else { sig_params.join(", ") },
        returns.as_deref().unwrap_or("nothing")
    );
    // Its locals: those moved (with their line's text), then its own.
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    for m in &moved {
        let (at, _) = declared_at[m.as_str()];
        f_text.push_str(&format!("{f_indent}    {}{nl}", lines[at - 1].trim()));
        gone.insert(at);
    }
    for o in &own {
        f_text.push_str(&format!("{f_indent}    local {} {o}{nl}", types[o.as_str()].0));
    }
    for n in first..=last {
        let l = lines[n - 1].trim_end_matches(['\r', '\n']);
        let rest = if l.trim().is_empty() { "" } else { &l[body_indent.min(indent_of(l))..] };
        f_text.push_str(&if rest.is_empty() { nl.to_string() } else { format!("{f_indent}    {rest}{nl}") });
    }
    if let Some(r) = returned.first() {
        f_text.push_str(&format!("{f_indent}    return {r}{nl}"));
    }
    f_text.push_str(&format!("{f_indent}endfunction{nl}{nl}"));
    let args = params.join(", ");
    let call = match returned.first() {
        Some(r) => format!("{call_indent}set {r} = {name}({args}){nl}"),
        None => format!("{call_indent}call {name}({args}){nl}"),
    };
    // Above the function, its comment lines above it with it.
    let mut top = f.sig.line;
    while top > 1 && lines[top - 2].trim_start().starts_with("//") && !lines[top - 2].trim_start().starts_with("//!") {
        top -= 1;
    }
    let mut out = String::with_capacity(src.len() + f_text.len());
    for (i, l) in lines.iter().enumerate() {
        let n = i + 1;
        if n == top {
            out.push_str(&f_text);
        }
        if gone.contains(&n) || (n > first && n <= last) {
            continue;
        }
        if n == first {
            out.push_str(&call);
            continue;
        }
        out.push_str(l);
    }
    crate::parse_with(&out, dialect).map_err(|e| format!("not extracted: the file wouldn't parse after ({}:{}): {}", e.line, e.col, e.message))?;
    Ok(Extracted { text: out, line: top, params, returns, from: f.sig.name.clone() })
}

/// Whether `name` is one name of the dialect: no keyword, no number.
pub(crate) fn is_name(name: &str, dialect: Dialect) -> bool {
    let named = parser_rs::tokenize_lossy(name, dialect.spec());
    named.errors.is_empty() && matches!(named.tokens.as_slice(), [t, _] if matches!(t.kind, TokenKind::Ident(_)))
}

/// The function holding line `line`, its `endfunction`'s line, whether
/// it's private: at the top or in a library or scope.
pub(crate) fn function_at<'a>(items: &'a [TopLevel], line: usize, end_of: &dyn Fn(usize) -> Option<usize>) -> Option<(&'a FunctionDecl, usize, bool)> {
    for i in items {
        match i {
            TopLevel::Function(f) if f.sig.line < line => {
                let end = end_of(f.sig.line)?;
                if line < end {
                    return Some((f, end, f.sig.modifiers.access == crate::ast::Access::Private));
                }
            }
            TopLevel::Library(l) if l.line < line && line < l.end_line => return function_at(&l.items, line, end_of),
            _ => {}
        }
    }
    None
}

/// A statement's last line.
pub(crate) fn stmt_end(s: &Stmt, endloops: &[usize]) -> usize {
    match s {
        Stmt::If { end_line, .. } | Stmt::StaticIf { end_line, .. } => *end_line,
        Stmt::Loop { body, line } => {
            let after = body.last().map_or(*line, |b| stmt_end(b, endloops));
            endloops.iter().copied().find(|&e| e > after || (body.is_empty() && e >= *line && e > *line)).unwrap_or(after)
        }
        Stmt::Debug { stmt, .. } => stmt_end(stmt, endloops),
        _ => s.line(),
    }
}

/// The statements of one block lines `first` to `last` are exactly, the
/// loops around that block (their lines) gathered on the way.
fn block_of(body: &[Stmt], first: usize, last: usize, end: &dyn Fn(&Stmt) -> usize, loops: &mut Vec<(usize, usize)>) -> Option<Vec<Stmt>> {
    let from = body.iter().position(|s| s.line() == first);
    let to = body.iter().position(|s| end(s) == last);
    if let (Some(a), Some(b)) = (from, to)
        && a <= b
    {
        return Some(body[a..=b].to_vec());
    }
    let s = body.iter().find(|s| s.line() < first && last <= end(s))?;
    match s {
        Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
            branches.iter().map(|(_, b)| b).chain(else_branch.iter()).find_map(|b| block_of(b, first, last, end, loops))
        }
        Stmt::Loop { body, line } => {
            loops.push((*line, end(s)));
            block_of(body, first, last, end, loops)
        }
        _ => None,
    }
}

/// `s` and every statement in it, each with whether a loop of `s` is around it.
pub(crate) fn visit(s: &Stmt, f: &mut dyn FnMut(&Stmt, bool), in_loop: bool) {
    f(s, in_loop);
    match s {
        Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
            for b in branches.iter().map(|(_, b)| b).chain(else_branch.iter()) {
                for x in b {
                    visit(x, f, in_loop);
                }
            }
        }
        Stmt::Loop { body, .. } => {
            for x in body {
                visit(x, f, true);
            }
        }
        Stmt::Debug { stmt, .. } => visit(stmt, f, in_loop),
        _ => {}
    }
}

/// Whether `e` reads a name or calls: its value may differ when made later.
pub(crate) fn reads_anything(e: &Expr) -> bool {
    let mut found = false;
    crate::walk::exprs(e, false, &mut |x, _| {
        if matches!(x.kind, ExprKind::Call(..) | ExprKind::MethodCall(..) | ExprKind::Var(_) | ExprKind::ArrayAccess(..) | ExprKind::Member(..) | ExprKind::Index(..) | ExprKind::FuncRef(_) | ExprKind::This) {
            found = true;
        }
        !found
    });
    found
}

/// The uses of the function's locals and parameters (`types`) in `s`.
fn record(s: &Stmt, types: &HashMap<&str, (&str, bool)>, uses: &mut HashMap<String, Vec<Use>>, first: usize, last: usize, chosen: &[Stmt]) {
    let top = chosen.iter().any(|c| std::ptr::eq(c, s) || c == s && c.line() == s.line());
    let reads = |e: &Expr, uses: &mut HashMap<String, Vec<Use>>| {
        crate::walk::exprs(e, false, &mut |x, _| {
            if let ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) = &x.kind
                && types.contains_key(n.as_str())
            {
                uses.entry(n.clone()).or_default().push(Use { line: x.span.start_line, read: true, write: false, top: false });
            }
            true
        });
    };
    match s {
        Stmt::Local { name, initializer, line, .. } => {
            if let Some(e) = initializer {
                reads(e, uses);
                uses.entry(name.clone()).or_default().push(Use { line: *line, read: false, write: true, top });
            }
        }
        Stmt::Set { name, index, op, value, line, .. } => {
            if let Some(i) = index {
                reads(i, uses);
            }
            reads(value, uses);
            if types.contains_key(name.as_str()) {
                // An element set leaves the rest: the array is read too.
                let read = op.is_some() || index.is_some();
                uses.entry(name.clone()).or_default().push(Use { line: *line, read, write: true, top });
            }
        }
        Stmt::Call { args, .. } => args.iter().for_each(|a| reads(a, uses)),
        Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
            for (c, b) in branches {
                reads(c, uses);
                b.iter().for_each(|x| record(x, types, uses, first, last, chosen));
            }
            for x in else_branch.iter().flatten() {
                record(x, types, uses, first, last, chosen);
            }
        }
        Stmt::Loop { body, .. } => body.iter().for_each(|x| record(x, types, uses, first, last, chosen)),
        Stmt::ExitWhen { cond, .. } => reads(cond, uses),
        Stmt::Return { value, .. } => value.iter().for_each(|v| reads(v, uses)),
        Stmt::Debug { stmt, .. } => record(stmt, types, uses, first, last, chosen),
        Stmt::SetMember { target, index, value, .. } => {
            reads(target, uses);
            index.iter().for_each(|i| reads(i, uses));
            reads(value, uses);
        }
        Stmt::CallMethod { call, .. } => reads(call, uses),
    }
}

/// What Extract Local made.
#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    /// The whole file after.
    pub text: String,
    /// The local's line (from 1) in `text`.
    pub line: usize,
    pub type_name: String,
    /// The function it's in.
    pub from: String,
}

/// Where an expression is in its statement.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Role {
    /// A local's initial value.
    Initial,
    /// Made where the statement runs.
    Plain,
    /// An `elseif`'s condition: made only when the conditions above aren't.
    ElseIf,
    /// In a `debug` statement: made only in debug mode.
    Debug,
}

/// The expressions statement `s` holds (of its own line: an `if`'s
/// conditions, not its branches), each with its role.
pub(crate) fn roots(s: &Stmt) -> Vec<(&Expr, Role)> {
    match s {
        Stmt::Local { initializer: Some(e), .. } => vec![(e, Role::Initial)],
        Stmt::Set { index, value, .. } => index.iter().chain([value]).map(|e| (e, Role::Plain)).collect(),
        Stmt::Call { args, .. } => args.iter().map(|e| (e, Role::Plain)).collect(),
        Stmt::If { branches, .. } | Stmt::StaticIf { branches, .. } => branches.iter().enumerate().map(|(i, (c, _))| (c, if i == 0 { Role::Plain } else { Role::ElseIf })).collect(),
        Stmt::ExitWhen { cond, .. } => vec![(cond, Role::Plain)],
        Stmt::Return { value: Some(e), .. } => vec![(e, Role::Plain)],
        Stmt::Debug { stmt, .. } => roots(stmt).into_iter().map(|(e, _)| (e, Role::Debug)).collect(),
        Stmt::SetMember { target, index, value, .. } => [target].into_iter().chain(index).chain([value]).map(|e| (e, Role::Plain)).collect(),
        Stmt::CallMethod { call, .. } => vec![(call, Role::Plain)],
        _ => Vec::new(),
    }
}

/// The node of `e` spanning `want` exactly, and whether it's on an
/// `and`/`or`'s right side (made only when the left lets it).
fn node_at(e: &Expr, want: parser_rs::Span, right: bool) -> Option<(&Expr, bool)> {
    if e.span == want {
        return Some((e, right));
    }
    let inside = |s: parser_rs::Span| (s.start_line, s.start_col) <= (want.start_line, want.start_col) && (want.end_line, want.end_col) <= (s.end_line, s.end_col);
    if !inside(e.span) {
        return None;
    }
    let short = matches!(e.kind, ExprKind::Binary(_, crate::ast::BinOp::And | crate::ast::BinOp::Or, _));
    e.children().into_iter().enumerate().find_map(|(i, c)| node_at(c, want, right || (short && i == 1)))
}

/// Whether `e` calls, or reads an array or a member: what may fail or
/// cost when made where it wasn't.
fn calls_or_indexes(e: &Expr) -> bool {
    let mut found = false;
    crate::walk::exprs(e, false, &mut |x, _| {
        if matches!(x.kind, ExprKind::Call(..) | ExprKind::MethodCall(..) | ExprKind::ArrayAccess(..) | ExprKind::Member(..) | ExprKind::Index(..)) {
            found = true;
        }
        !found
    });
    found
}

/// The calls of `root` made before `e` (starting before it, `e` not in them).
pub(crate) fn called_before(root: &Expr, e: &Expr) -> bool {
    let at = (e.span.start_line, e.span.start_col);
    let mut found = false;
    crate::walk::exprs(root, false, &mut |x, _| {
        let holds = (x.span.start_line, x.span.start_col) <= at && (e.span.end_line, e.span.end_col) <= (x.span.end_line, x.span.end_col);
        if matches!(x.kind, ExprKind::Call(..) | ExprKind::MethodCall(..)) && !holds && (x.span.start_line, x.span.start_col) < at {
            found = true;
        }
        !found
    });
    found
}

/// `e`'s type, when it's known: a literal's, a name's (`scope`: the
/// function's locals and parameters; then what's declared: `seen`, the
/// file's, the game's), a call's, an operator's.
pub(crate) fn type_of(e: &Expr, scope: &HashMap<&str, (&str, bool)>, seen: &[&crate::names::Declarations]) -> Option<String> {
    use crate::ast::{BinOp, UnaryOp};
    let global = |n: &str| seen.iter().find_map(|d| d.globals.get(n).map(|g| g.type_name.clone())).or_else(|| crate::fix::game_type(n));
    match &e.kind {
        ExprKind::IntLiteral(_) => Some("integer".into()),
        ExprKind::RealLiteral(_) => Some("real".into()),
        ExprKind::StringLiteral(_) => Some("string".into()),
        ExprKind::BoolLiteral(_) => Some("boolean".into()),
        ExprKind::FuncRef(_) => Some("code".into()),
        ExprKind::Var(v) => scope.get(v.as_str()).filter(|(_, a)| !a).map(|(t, _)| t.to_string()).or_else(|| global(v)),
        ExprKind::ArrayAccess(v, _) => scope.get(v.as_str()).map(|(t, _)| t.to_string()).or_else(|| global(v)),
        ExprKind::Call(n, _) => match seen.iter().find_map(|d| d.functions.get(n)) {
            Some(sig) => Some(sig.returns.clone().unwrap_or_else(|| "nothing".into())),
            None => crate::fix::game_return(n),
        },
        ExprKind::Unary(UnaryOp::Not, _) => Some("boolean".into()),
        ExprKind::Unary(_, x) => type_of(x, scope, seen),
        ExprKind::Binary(_, BinOp::And | BinOp::Or | BinOp::Eq | BinOp::NotEq | BinOp::Gt | BinOp::Lt | BinOp::GtEq | BinOp::LtEq, _) => Some("boolean".into()),
        ExprKind::Binary(_, BinOp::Mod, _) => Some("integer".into()),
        ExprKind::Binary(a, op, b) => {
            let (ta, tb) = (type_of(a, scope, seen)?, type_of(b, scope, seen)?);
            match (ta.as_str(), tb.as_str()) {
                ("integer", "integer") => Some("integer".into()),
                ("real", "integer" | "real") | ("integer", "real") => Some("real".into()),
                ("string", "string") if *op == BinOp::Add => Some("string".into()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether the game declares function `n` (a native, common.j's or Blizzard.j's).
pub(crate) fn known_game_function(n: &str) -> bool {
    crate::declarations::current().by_name.get(n).is_some_and(|d| d.declaration.split_whitespace().any(|w| w == "native" || w == "function"))
}

/// The expression `from` to `to` (lines and columns from 1, `to` just
/// after it) of `src` made the local `name`, or why not; `seen`: what the
/// file sees declared (the project's, for the local's type and a name
/// that's taken).
pub fn extract_local(src: &str, dialect: Dialect, from: (usize, usize), to: (usize, usize), name: &str, seen: &crate::names::Declarations) -> Result<Local, String> {
    let program = crate::parse_with(src, dialect).map_err(|e| format!("the file doesn't parse ({}:{}): {}", e.line, e.col, e.message))?;
    if !is_name(name, dialect) {
        return Err(format!("'{name}' isn't a name"));
    }
    let own = crate::names::Declarations::of(&program);
    let decls = [seen, &own];
    let lines: Vec<&str> = parser_rs::lines::split_inclusive(src).collect();
    let chars = |l: usize| -> Vec<char> { lines.get(l.wrapping_sub(1)).map(|x| x.trim_end_matches(['\r', '\n']).chars().collect()).unwrap_or_default() };
    // The selection, its spaces at either end left out.
    let (mut a, mut b) = (from, to);
    while a < b && chars(a.0).get(a.1 - 1).is_none_or(|c| c.is_whitespace()) {
        a = if a.1 > chars(a.0).len() { (a.0 + 1, 1) } else { (a.0, a.1 + 1) };
    }
    while a < b && (b.1 == 1 || chars(b.0).get(b.1 - 2).is_none_or(|c| c.is_whitespace())) {
        b = if b.1 == 1 { (b.0 - 1, chars(b.0 - 1).len() + 1) } else { (b.0, b.1 - 1) };
    }
    if a >= b {
        return Err("no expression selected".into());
    }
    let lexed = parser_rs::tokenize_lossy(src, dialect.spec());
    let endfunctions: Vec<usize> = lexed.tokens.iter().filter(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))).map(|t| t.line).collect();
    let end_of = |line: usize| endfunctions.iter().copied().find(|&e| e > line);
    let (f, _, _) = function_at(&program.items, a.0, &end_of).ok_or("not in a function (a method's code isn't extracted)")?;
    // The statement and the expression.
    let want = parser_rs::Span::new(a.0, a.1, b.0, b.1);
    let parens = parser_rs::Span::new(a.0, a.1.saturating_sub(1), b.0, b.1 + 1);
    let mut found = None;
    for s in &f.body {
        visit(s, &mut |s, _| {
            if found.is_some() {
                return;
            }
            for (root, role) in roots(s) {
                if let Some((e, right)) = node_at(root, want, false).or_else(|| node_at(root, parens, false).filter(|(e, _)| crate::walk::text(src, e.span).starts_with('('))) {
                    found = Some((s.clone(), root.clone(), e.clone(), right, role));
                    return;
                }
            }
        }, false);
    }
    let (stmt, root, e, right, role) = found.ok_or("select a whole expression of a statement")?;
    match role {
        Role::ElseIf => return Err("not extracted: an elseif's condition is made only when the conditions above aren't".into()),
        Role::Debug => return Err("not extracted: a debug statement's value is made only in debug mode".into()),
        _ => {}
    }
    if right && calls_or_indexes(&e) {
        return Err("not extracted: on the right of and/or it's made only when the left lets it".into());
    }
    if called_before(&root, &e) && reads_anything(&e) {
        return Err("not extracted: a call before it in the statement may change it".into());
    }
    // The function's locals and parameters.
    let mut scope: HashMap<&str, (&str, bool)> = HashMap::new();
    for p in &f.sig.params {
        scope.insert(&p.name, (&p.type_name, false));
    }
    let mut last_local = None;
    for s in &f.body {
        if let Stmt::Local { type_name, is_array, name, line, .. } = s {
            scope.insert(name, (type_name, *is_array));
            last_local = Some(*line);
        }
    }
    if scope.keys().any(|n| n.eq_ignore_ascii_case(name)) || decls.iter().any(|d| d.globals.contains_key(name) || d.functions.contains_key(name)) || crate::fix::game_types().contains_key(name) || known_game_function(name) {
        return Err(format!("'{name}' is taken"));
    }
    let ty = type_of(&e, &scope, &decls).ok_or("not extracted: its type isn't known")?;
    if ty == "nothing" {
        return Err("not extracted: it calls a function that returns nothing".into());
    }
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let indent = |n: usize| -> String { lines[n - 1].chars().take_while(|c| matches!(c, ' ' | '\t')).collect() };
    let text = crate::walk::text(src, e.span);
    let mut edits: Vec<(parser_rs::Span, String)> = vec![(e.span, name.to_string())];
    let line_start = |n: usize| parser_rs::Span::new(n, 1, n, 1);
    let at = match (role, &stmt) {
        (Role::Initial, Stmt::Local { line, .. }) => {
            edits.push((line_start(*line), format!("{}local {ty} {name} = {text}{nl}", indent(*line))));
            *line
        }
        _ => {
            let (after, ind) = match last_local {
                Some(l) => (l + 1, indent(l)),
                None => (f.sig.line + 1, format!("{}    ", indent(f.sig.line))),
            };
            if reads_anything(&e) {
                edits.push((line_start(after), format!("{ind}local {ty} {name}{nl}")));
                edits.push((line_start(stmt.line()), format!("{}set {name} = {text}{nl}", indent(stmt.line()))));
            } else {
                edits.push((line_start(after), format!("{ind}local {ty} {name} = {text}{nl}")));
            }
            after
        }
    };
    let out = crate::inline_at::splice(src, edits);
    crate::parse_with(&out, dialect).map_err(|e| format!("not extracted: the file wouldn't parse after ({}:{}): {}", e.line, e.col, e.message))?;
    Ok(Local { text: out, line: at, type_name: ty, from: f.sig.name.clone() })
}

#[cfg(test)]
#[path = "extract.test.rs"]
mod tests;
