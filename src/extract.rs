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
    let named = parser_rs::tokenize_lossy(name, dialect.spec());
    let is_name = named.errors.is_empty() && matches!(named.tokens.as_slice(), [t, _] if matches!(t.kind, TokenKind::Ident(_)));
    if !is_name {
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

/// The function holding line `line`, its `endfunction`'s line, whether
/// it's private: at the top or in a library or scope.
fn function_at<'a>(items: &'a [TopLevel], line: usize, end_of: &dyn Fn(usize) -> Option<usize>) -> Option<(&'a FunctionDecl, usize, bool)> {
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
fn stmt_end(s: &Stmt, endloops: &[usize]) -> usize {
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
fn visit(s: &Stmt, f: &mut dyn FnMut(&Stmt, bool), in_loop: bool) {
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
fn reads_anything(e: &Expr) -> bool {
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

#[cfg(test)]
#[path = "extract.test.rs"]
mod tests;
