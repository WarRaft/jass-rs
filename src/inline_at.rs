//! Inline, the Refactor menu's: what a name stands for put where it's
//! used.
//!
//! - A local ([`inline_local`]): set once (its initial value, or one
//!   `set` at the function's own level), each read made its value, its
//!   `local` line (and that `set`) gone. Refused when the value would
//!   differ: a name it reads set between, a call between when it reads a
//!   global (or an array), a value that calls used more than once or not
//!   right after.
//! - A call ([`inline_call`]): of a function that returns one value
//!   (`return e` alone: the call made `e`), or one that returns nothing,
//!   no locals and no `return` in it (`call F(...)` made its lines). Its
//!   parameters made the arguments; an argument that calls (or reads a
//!   global the body may change) only where it's used once, in order, not
//!   on an `and`/`or`'s right. At the function's name all the file's
//!   calls ([`inline_call`] with no position); [`remove_function`] takes
//!   it away after (the project's to say: a use in any file).
//!
//! Parentheses are put where the operators' order needs them (JASS: `and`
//! binds looser than `or`).

use std::collections::HashSet;

use parser_rs::Span;

use crate::ast::{Access, BinOp, Expr, ExprKind, FunctionDecl, Stmt, TopLevel, UnaryOp};
use crate::extract::{called_before, function_at, reads_anything, roots, stmt_end, visit, Role};
use crate::lexer::Dialect;
use crate::token::{Kw, TokenKind};

/// What an inlining made.
#[derive(Debug, Clone, PartialEq)]
pub struct Inlined {
    /// The whole file after.
    pub text: String,
    /// How many uses (calls) were inlined.
    pub count: usize,
    /// What was inlined.
    pub name: String,
    /// The calls left, each with why (inlining all of a file's).
    pub kept: Vec<String>,
}

/// The byte where line `line`, column `col` (both from 1, in characters)
/// of `src` is; past its end, the end.
pub(crate) fn offset(src: &str, line: usize, col: usize) -> usize {
    let mut at = 0;
    for (i, l) in parser_rs::lines::split_inclusive(src).enumerate() {
        if i + 1 == line {
            let body = l.trim_end_matches(['\r', '\n']);
            return at + body.char_indices().nth(col.saturating_sub(1)).map_or(body.len(), |(b, _)| b);
        }
        at += l.len();
    }
    src.len()
}

/// `src` with each span replaced by its text (spans that don't overlap;
/// two at one place come in the order given).
pub(crate) fn splice(src: &str, edits: Vec<(Span, String)>) -> String {
    let mut at: Vec<(usize, usize, usize, String)> = edits.into_iter().enumerate().map(|(i, (s, t))| (offset(src, s.start_line, s.start_col), offset(src, s.end_line, s.end_col), i, t)).collect();
    at.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.cmp(&a.2)));
    let mut out = src.to_string();
    for (a, b, _, t) in at {
        out.replace_range(a..b.max(a), &t);
    }
    out
}

/// Where an expression stands: what holds it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ctx {
    /// Alone: a statement's value, an argument, an index.
    Free,
    /// An operator's operand: `-x`, `not x`.
    Unary,
    /// A binary operator's (its level), on its right side or not.
    Bin(u8, bool),
}

/// How tightly an operator binds (the parser's levels).
fn op_level(op: BinOp) -> u8 {
    match op {
        BinOp::And => 1,
        BinOp::Or => 2,
        BinOp::Eq | BinOp::NotEq => 3,
        BinOp::Gt | BinOp::Lt | BinOp::GtEq | BinOp::LtEq => 4,
        BinOp::Add | BinOp::Sub => 5,
        BinOp::Mul | BinOp::Div | BinOp::Mod => 6,
    }
}

/// `e`'s level as written in `src` (in parentheses: an operand's), and
/// whether it's a `not`.
fn level(e: &Expr, src: &str) -> (u8, bool) {
    if crate::walk::text(src, e.span).starts_with('(') {
        return (9, false);
    }
    match &e.kind {
        ExprKind::Binary(_, op, _) => (op_level(*op), false),
        ExprKind::Unary(UnaryOp::Not, _) => (7, true),
        ExprKind::Unary(..) => (7, false),
        _ => (9, false),
    }
}

/// `text` (of level `lvl`) put where `ctx` is: in parentheses when the
/// order would change without them (a `not` under an operator always).
fn wrap(text: String, lvl: (u8, bool), ctx: Ctx) -> String {
    let need = match ctx {
        Ctx::Free => false,
        Ctx::Unary => lvl.0 < 9,
        Ctx::Bin(l, right) => lvl.0 < l || (lvl.0 == l && right) || lvl.1,
    };
    if need { format!("({text})") } else { text }
}

/// Each node of `e`, with where it stands and whether it's made only
/// sometimes (on an `and`/`or`'s right).
fn each_ctx<'a>(e: &'a Expr, ctx: Ctx, cond: bool, f: &mut dyn FnMut(&'a Expr, Ctx, bool)) {
    f(e, ctx, cond);
    match &e.kind {
        ExprKind::Binary(a, op, b) => {
            let l = op_level(*op);
            let short = matches!(op, BinOp::And | BinOp::Or);
            each_ctx(a, Ctx::Bin(l, false), cond, f);
            each_ctx(b, Ctx::Bin(l, true), cond || short, f);
        }
        ExprKind::Unary(_, x) => each_ctx(x, Ctx::Unary, cond, f),
        _ => {
            for c in e.children() {
                each_ctx(c, Ctx::Free, cond, f);
            }
        }
    }
}

/// Whether `e` calls (a function, a method).
fn calls(e: &Expr) -> bool {
    let mut found = false;
    crate::walk::exprs(e, false, &mut |x, _| {
        found |= matches!(x.kind, ExprKind::Call(..) | ExprKind::MethodCall(..));
        !found
    });
    found
}

/// The names `e` reads (variables, arrays), and whether it reads what
/// isn't one of `own` (a global, a member).
fn reads(e: &Expr, own: &HashSet<&str>) -> (Vec<String>, bool) {
    let (mut names, mut global) = (Vec::new(), false);
    crate::walk::exprs(e, false, &mut |x, _| {
        match &x.kind {
            ExprKind::Var(v) | ExprKind::ArrayAccess(v, _) => {
                global |= !own.contains(v.as_str()) || matches!(x.kind, ExprKind::ArrayAccess(..)) && !own.contains(v.as_str());
                names.push(v.clone());
            }
            ExprKind::Member(..) | ExprKind::Index(..) | ExprKind::This => global = true,
            _ => {}
        }
        true
    });
    (names, global)
}

/// A function's locals and parameters.
fn own_names(f: &FunctionDecl) -> HashSet<&str> {
    let mut out: HashSet<&str> = f.sig.params.iter().map(|p| p.name.as_str()).collect();
    for s in &f.body {
        if let Stmt::Local { name, .. } = s {
            out.insert(name);
        }
    }
    out
}

/// The name at line `line`, column `col` (from 1; just after it too).
fn name_at(src: &str, dialect: Dialect, line: usize, col: usize) -> Option<String> {
    let lexed = parser_rs::tokenize_lossy(src, dialect.spec());
    lexed.tokens.iter().find(|t| t.line == line && t.col <= col && col <= t.end_col && matches!(t.kind, TokenKind::Ident(_))).map(|t| match &t.kind {
        TokenKind::Ident(n) => n.clone(),
        _ => unreachable!(),
    })
}

fn parse(src: &str, dialect: Dialect) -> Result<crate::ast::Program, String> {
    crate::parse_with(src, dialect).map_err(|e| format!("the file doesn't parse ({}:{}): {}", e.line, e.col, e.message))
}

fn endfunctions(src: &str, dialect: Dialect) -> Vec<usize> {
    let lexed = parser_rs::tokenize_lossy(src, dialect.spec());
    lexed.tokens.iter().filter(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))).map(|t| t.line).collect()
}

fn endloops(src: &str, dialect: Dialect) -> Vec<usize> {
    let lexed = parser_rs::tokenize_lossy(src, dialect.spec());
    lexed.tokens.iter().filter(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndLoop))).map(|t| t.line).collect()
}

/// A whole line, its end with it.
fn whole_line(n: usize) -> Span {
    Span::new(n, 1, n + 1, 1)
}

fn checked(out: String, dialect: Dialect) -> Result<String, String> {
    crate::parse_with(&out, dialect).map_err(|e| format!("not inlined: the file wouldn't parse after ({}:{}): {}", e.line, e.col, e.message))?;
    Ok(out)
}

/// What Inline does at line `line`, column `col` of `src`: a local's
/// name (`Local`), a call's (`Call`), a function's own name where it's
/// declared (`Function`: all its calls).
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Local(String),
    Call(String),
    Function(String),
}

/// [`Target`] at the position, or why nothing inlines there.
pub fn target(src: &str, dialect: Dialect, line: usize, col: usize) -> Result<Target, String> {
    let program = parse(src, dialect)?;
    let name = name_at(src, dialect, line, col).ok_or("put the cursor on a local's name or a call")?;
    // A function's own name where it's declared.
    fn declared(items: &[TopLevel], name: &str, line: usize) -> bool {
        items.iter().any(|i| match i {
            TopLevel::Function(f) => f.sig.name == name && f.sig.line == line,
            TopLevel::Library(l) => declared(&l.items, name, line),
            _ => false,
        })
    }
    if declared(&program.items, &name, line) {
        return Ok(Target::Function(name));
    }
    let ends = endfunctions(src, dialect);
    let end_of = |l: usize| ends.iter().copied().find(|&e| e > l);
    let (f, _, _) = function_at(&program.items, line, &end_of).ok_or("not in a function (a method's code isn't inlined)")?;
    if f.body.iter().any(|s| matches!(s, Stmt::Local { name: n, .. } if *n == name)) {
        return Ok(Target::Local(name));
    }
    if f.sig.params.iter().any(|p| p.name == name) {
        return Err(format!("'{name}' is a parameter: only a local inlines"));
    }
    let mut call = false;
    for s in &f.body {
        visit(s, &mut |s, _| {
            if let Stmt::Call { name: n, line: l, .. } = s
                && *n == name
                && *l == line
            {
                call = true;
            }
            for (root, _) in roots(s) {
                crate::walk::exprs(root, false, &mut |x, _| {
                    if let ExprKind::Call(n, _) = &x.kind
                        && *n == name
                        && x.span.start_line == line
                    {
                        call = true;
                    }
                    true
                });
            }
        }, false);
    }
    if call {
        return Ok(Target::Call(name));
    }
    Err(format!("'{name}' isn't a local or a call here"))
}

/// The local whose name is at line `line`, column `col` (from 1) of
/// `src` inlined: each read its value, its `local` line gone.
pub fn inline_local(src: &str, dialect: Dialect, line: usize, col: usize) -> Result<Inlined, String> {
    let program = parse(src, dialect)?;
    let ends = endfunctions(src, dialect);
    let end_of = |l: usize| ends.iter().copied().find(|&e| e > l);
    let (f, _, _) = function_at(&program.items, line, &end_of).ok_or("not in a function (a method's code isn't inlined)")?;
    let name = name_at(src, dialect, line, col).ok_or("put the cursor on a local's name")?;
    if f.sig.params.iter().any(|p| p.name == name) {
        return Err(format!("'{name}' is a parameter: only a local inlines"));
    }
    let Some((is_array, init, decl_line)) = f.body.iter().find_map(|s| match s {
        Stmt::Local { name: n, is_array, initializer, line, .. } if *n == name => Some((*is_array, initializer.clone(), *line)),
        _ => None,
    }) else {
        return Err(format!("'{name}' isn't a local of this function"));
    };
    if is_array {
        return Err(format!("'{name}' is an array: only a local of one value inlines"));
    }
    // Where it's set.
    let mut sets: Vec<(usize, Stmt, bool)> = Vec::new();
    for s in &f.body {
        visit(s, &mut |x, _| {
            if let Stmt::Set { name: n, .. } = x
                && *n == name
            {
                sets.push((x.line(), x.clone(), std::ptr::eq(s, x)));
            }
        }, false);
    }
    let (value, w_line, set_line) = match (init, sets.as_slice()) {
        (Some(e), []) => (e, decl_line, None),
        (None, [(l, Stmt::Set { index: None, op: None, value, .. }, top)]) => {
            if !top {
                return Err(format!("'{name}' is set inside an if or a loop: its value there isn't sure"));
            }
            (value.clone(), *l, Some(*l))
        }
        (None, [(_, _, _)]) => return Err(format!("'{name}' is set by +=, -=: not one value")),
        (None, []) => return Err(format!("'{name}' is never set")),
        _ => return Err(format!("'{name}' is set more than once")),
    };
    // Its reads.
    struct Read {
        span: Span,
        ctx: Ctx,
        cond: bool,
        role: Role,
        root: Expr,
        node: Expr,
        stmt: usize,
    }
    let mut found: Vec<Read> = Vec::new();
    for s in &f.body {
        visit(s, &mut |x, _| {
            for (root, role) in roots(x) {
                each_ctx(root, Ctx::Free, false, &mut |e, ctx, cond| {
                    if matches!(&e.kind, ExprKind::Var(v) if *v == name) {
                        found.push(Read { span: e.span, ctx, cond, role, root: root.clone(), node: e.clone(), stmt: x.line() });
                    }
                });
            }
        }, false);
    }
    if found.iter().any(|r| r.span.start_line <= w_line) {
        return Err(format!("'{name}' is read before it's set (or by its own value)"));
    }
    let own = own_names(f);
    let (names, global) = reads(&value, &own);
    let calls_in = calls(&value);
    if found.is_empty() && calls_in {
        return Err(format!("'{name}' is never read, and its value calls: the call would be lost"));
    }
    // Between the set and the last read (a loop around a read: all of it).
    let loops = endloops(src, dialect);
    let mut end = found.iter().map(|r| r.span.end_line).max().unwrap_or(w_line);
    for s in &f.body {
        visit(s, &mut |x, _| {
            if let Stmt::Loop { line: l, .. } = x {
                let e = stmt_end(x, &loops);
                if found.iter().any(|r| (*l..=e).contains(&r.span.start_line)) {
                    end = end.max(e);
                }
            }
        }, false);
    }
    let between = |l: usize| w_line < l && l <= end;
    let mut problem = None;
    for s in &f.body {
        visit(s, &mut |x, _| {
            if problem.is_some() || !between(x.line()) {
                return;
            }
            match x {
                Stmt::Set { name: t, .. } | Stmt::Local { name: t, initializer: Some(_), .. } if names.contains(t) => problem = Some(format!("'{t}' changes before a use: the value would differ")),
                _ if global && (matches!(x, Stmt::Call { .. } | Stmt::CallMethod { .. }) || roots(x).iter().any(|(r, _)| calls(r))) => problem = Some("a call before a use may change what its value reads".to_string()),
                _ => {}
            }
        }, false);
    }
    if let Some(p) = problem {
        return Err(format!("not inlined: {p}"));
    }
    if calls_in {
        if found.len() > 1 {
            return Err("not inlined: its value calls a function: inlined, it would be called at each use".into());
        }
        let r = &found[0];
        // The next statement (locals of no value between).
        let at = f.body.iter().position(|s| s.line() == w_line).unwrap_or(0);
        let next = f.body[at + 1..].iter().find(|s| !matches!(s, Stmt::Local { initializer: None, .. }) && !matches!(s, Stmt::Local { initializer: Some(e), .. } if !reads_anything(e)));
        let holds = next.is_some_and(|n| n.line() <= r.stmt && r.stmt <= stmt_end(n, &loops) && n.line() == r.stmt);
        if !holds || r.cond || !matches!(r.role, Role::Plain | Role::Initial) || called_before(&r.root, &r.node) {
            return Err("not inlined: its value calls a function, and its use isn't made right after it".into());
        }
    }
    let text = crate::walk::text(src, value.span);
    let lvl = level(&value, src);
    let mut edits: Vec<(Span, String)> = found.iter().map(|r| (r.span, wrap(text.clone(), lvl, r.ctx))).collect();
    edits.push((whole_line(decl_line), String::new()));
    if let Some(l) = set_line {
        edits.push((whole_line(l), String::new()));
    }
    let out = checked(splice(src, edits), dialect)?;
    Ok(Inlined { text: out, count: found.len(), name, kept: Vec::new() })
}

/// A function to inline: its own text, and what of its library it names
/// that's seen only there.
#[derive(Debug, Clone, PartialEq)]
pub struct Callee {
    pub name: String,
    /// Its lines, `function` to `endfunction`.
    pub text: String,
    /// The library (scope) it's in.
    pub library: Option<String>,
    /// The private (public) names of its library its body names.
    pub hidden: Vec<String>,
    /// Its lines in its file (from 1, both in).
    pub first: usize,
    pub last: usize,
}

/// Every name `stmts` mention (read, set, call).
fn mentioned(stmts: &[Stmt]) -> HashSet<String> {
    let mut out = HashSet::new();
    for s in stmts {
        visit(s, &mut |x, _| {
            match x {
                Stmt::Set { name, .. } | Stmt::Call { name, .. } => {
                    out.insert(name.clone());
                }
                _ => {}
            }
            for (root, _) in roots(x) {
                crate::walk::exprs(root, false, &mut |e, _| {
                    if let ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) | ExprKind::Call(n, _) | ExprKind::FuncRef(n) = &e.kind {
                        out.insert(n.clone());
                    }
                    true
                });
            }
        }, false);
    }
    out
}

/// Function `name` of `src` (at its top or in a library) as a [`Callee`].
pub fn callee(src: &str, dialect: Dialect, name: &str) -> Result<Callee, String> {
    let program = parse(src, dialect)?;
    fn find<'a>(items: &'a [TopLevel], name: &str, lib: Option<&'a crate::ast::LibraryDecl>) -> Option<(&'a FunctionDecl, Option<&'a crate::ast::LibraryDecl>)> {
        items.iter().find_map(|i| match i {
            TopLevel::Function(f) if f.sig.name == name => Some((f, lib)),
            TopLevel::Library(l) => find(&l.items, name, Some(l)),
            _ => None,
        })
    }
    let Some((f, lib)) = find(&program.items, name, None) else {
        // What else it is.
        fn other(items: &[TopLevel], name: &str) -> Option<&'static str> {
            items.iter().find_map(|i| match i {
                TopLevel::Native(s) if s.name == name => Some("a native: it has no lines to inline"),
                TopLevel::Struct(st) if st.name == name => Some("a struct: Name(x) is a cast, not a call"),
                TopLevel::Library(l) => other(&l.items, name),
                _ => None,
            })
        }
        return Err(match other(&program.items, name) {
            Some(what) => format!("'{name}' is {what}"),
            None => format!("'{name}' isn't a function its file declares as one (a method, made by a textmacro ...)"),
        });
    };
    let ends = endfunctions(src, dialect);
    let last = ends.iter().copied().find(|&e| e > f.sig.line).ok_or("its endfunction isn't there")?;
    let lines: Vec<&str> = parser_rs::lines::split_inclusive(src).collect();
    let text: String = lines[f.sig.line - 1..last].concat();
    let mut hidden = Vec::new();
    if let Some(l) = lib {
        let names = mentioned(&f.body);
        for i in &l.items {
            let (n, access) = match i {
                TopLevel::Function(g) => (vec![g.sig.name.clone()], g.sig.modifiers.access),
                TopLevel::Globals(gs) => {
                    for g in gs {
                        if g.modifiers.access != Access::Default && names.contains(&g.name) {
                            hidden.push(g.name.clone());
                        }
                    }
                    continue;
                }
                TopLevel::Global(g) => (vec![g.name.clone()], g.modifiers.access),
                _ => continue,
            };
            if access != Access::Default {
                hidden.extend(n.into_iter().filter(|x| names.contains(x)));
            }
        }
    }
    Ok(Callee { name: name.to_string(), text, library: lib.map(|l| l.name.clone()), hidden, first: f.sig.line, last })
}

/// The library (scope) holding line `line`, by name.
fn library_at(items: &[TopLevel], line: usize) -> Option<String> {
    items.iter().find_map(|i| match i {
        TopLevel::Library(l) if l.line < line && line < l.end_line => library_at(&l.items, line).or(Some(l.name.clone())),
        _ => None,
    })
}

/// A call of the callee: a `call F(...)` statement, or `F(...)` in a value.
#[derive(Clone)]
struct Site {
    /// The statement's line, and its text's span for a value.
    line: usize,
    node: Option<(Expr, Ctx, Expr)>,
    args: Vec<Expr>,
    debug: bool,
    start: (usize, usize),
}

/// The calls of `name` in `program`'s functions, in the order written.
fn sites(program: &crate::ast::Program, name: &str) -> Vec<Site> {
    let mut out = Vec::new();
    fn functions(items: &[TopLevel]) -> Vec<&FunctionDecl> {
        items
            .iter()
            .flat_map(|i| match i {
                TopLevel::Function(f) => vec![f],
                TopLevel::Library(l) => functions(&l.items),
                _ => vec![],
            })
            .collect()
    }
    for f in functions(&program.items) {
        for s in &f.body {
            visit(s, &mut |x, _| {
                let (inner, debug) = match x {
                    Stmt::Debug { stmt, .. } => (&**stmt, true),
                    _ => (x, false),
                };
                if let Stmt::Call { name: n, args, line, .. } = inner
                    && n == name
                {
                    out.push(Site { line: *line, node: None, args: args.clone(), debug, start: (*line, 0) });
                }
                for (root, _) in roots(x) {
                    each_ctx(root, Ctx::Free, false, &mut |e, ctx, _| {
                        if let ExprKind::Call(n, args) = &e.kind
                            && n == name
                        {
                            out.push(Site { line: x.line(), node: Some((e.clone(), ctx, root.clone())), args: args.clone(), debug, start: (e.span.start_line, e.span.start_col) });
                        }
                    });
                }
            }, false);
        }
    }
    out.sort_by_key(|s| s.start);
    out.dedup_by_key(|s| s.start);
    out
}

/// `span` of a text whose first character is at `origin`, as the text's own.
fn rebase(s: Span, origin: (usize, usize)) -> Span {
    let p = |l: usize, c: usize| if l == origin.0 { (1, c + 1 - origin.1) } else { (l - origin.0 + 1, c) };
    let (a, b) = (p(s.start_line, s.start_col), p(s.end_line, s.end_col));
    Span::new(a.0, a.1, b.0, b.1)
}

/// The callee's call `site` of `src` inlined, or why not.
fn inline_site(src: &str, dialect: Dialect, program: &crate::ast::Program, site: &Site, callee: &Callee) -> Result<String, String> {
    let g_prog = parse(&callee.text, dialect).map_err(|e| format!("its function: {e}"))?;
    let g = g_prog.items.iter().find_map(|i| if let TopLevel::Function(f) = i { Some(f) } else { None }).ok_or("its function doesn't parse")?;
    if site.debug {
        return Err("not inlined: a debug statement's call".into());
    }
    let ends = endfunctions(src, dialect);
    let end_of = |l: usize| ends.iter().copied().find(|&e| e > l);
    let (f, _, _) = function_at(&program.items, site.line, &end_of).ok_or("not in a function")?;
    if f.sig.name == g.sig.name {
        return Err("not inlined: it calls itself".into());
    }
    // What the function is.
    let value = match (&g.sig.returns, g.body.as_slice()) {
        (Some(_), [Stmt::Return { value: Some(e), .. }]) => Some(e),
        (None, body) => {
            let mut bad = None;
            for s in body {
                visit(s, &mut |x, _| match x {
                    Stmt::Local { .. } => bad = Some("it has locals"),
                    Stmt::Return { .. } => bad = Some("it has a return"),
                    _ => {}
                }, false);
            }
            if let Some(b) = bad {
                return Err(format!("not inlined: {b} (a function inlines when it returns one value, return x alone, or returns nothing with no locals and no return)"));
            }
            None
        }
        _ => return Err("not inlined: a function inlines when it returns one value (return x alone), or returns nothing with no locals and no return".into()),
    };
    if mentioned(&g.body).contains(&g.sig.name) {
        return Err("not inlined: it calls itself".into());
    }
    let params: Vec<&str> = g.sig.params.iter().map(|p| p.name.as_str()).collect();
    if site.args.len() != params.len() {
        return Err(format!("the call gives {} arguments, the function takes {}", site.args.len(), params.len()));
    }
    for s in &g.body {
        let mut set = None;
        visit(s, &mut |x, _| {
            if let Stmt::Set { name, .. } = x
                && params.contains(&name.as_str())
            {
                set = Some(name.clone());
            }
        }, false);
        if let Some(p) = set {
            return Err(format!("not inlined: it sets its parameter '{p}'"));
        }
    }
    // Its names must mean the same here.
    let own = own_names(f);
    let free: Vec<String> = mentioned(&g.body).into_iter().filter(|n| !params.contains(&n.as_str())).collect();
    if let Some(n) = free.iter().find(|n| own.contains(n.as_str())) {
        return Err(format!("not inlined: '{n}' is a local here, and the function's '{n}' isn't it"));
    }
    if !callee.hidden.is_empty() && library_at(&program.items, site.line) != callee.library {
        return Err(format!("not inlined: it names {} of library {}, not seen here", callee.hidden.join(", "), callee.library.clone().unwrap_or_default()));
    }
    // The parameters' uses in it.
    struct Use {
        i: usize,
        span: Span,
        ctx: Ctx,
        cond: bool,
        root: Expr,
        node: Expr,
    }
    let mut uses: Vec<Use> = Vec::new();
    let mut body_reads_global = false;
    let gown: HashSet<&str> = params.iter().copied().collect();
    let mut collect = |root: &Expr, uses: &mut Vec<Use>| {
        body_reads_global |= reads(root, &gown).1;
        each_ctx(root, Ctx::Free, false, &mut |e, ctx, cond| {
            if let ExprKind::Var(v) = &e.kind
                && let Some(i) = params.iter().position(|p| p == v)
            {
                uses.push(Use { i, span: e.span, ctx, cond, root: root.clone(), node: e.clone() });
            }
        });
    };
    match value {
        Some(e) => collect(e, &mut uses),
        None => {
            for s in &g.body {
                visit(s, &mut |x, _| {
                    for (root, _) in roots(x) {
                        collect(root, &mut uses);
                    }
                }, false);
            }
        }
    }
    uses.sort_by_key(|u| (u.span.start_line, u.span.start_col));
    let effects = match value {
        Some(e) => calls(e),
        None => true,
    };
    let arg_calls: Vec<bool> = site.args.iter().map(calls).collect();
    let arg_global: Vec<bool> = site.args.iter().map(|a| reads(a, &own).1).collect();
    let any_call = arg_calls.iter().any(|c| *c);
    if any_call && (body_reads_global || (0..params.len()).any(|j| !arg_calls[j] && arg_global[j])) {
        return Err("not inlined: an argument calls, and what's read with it (a global) would be read at another time".into());
    }
    let mut order = Vec::new();
    for (i, a) in site.args.iter().enumerate() {
        let n = uses.iter().filter(|u| u.i == i).count();
        let text = crate::walk::text(src, a.span);
        if n == 0 && arg_calls[i] {
            return Err(format!("not inlined: the argument '{text}' calls, and the function doesn't use it: the call would be lost"));
        }
        let pure = !arg_calls[i] && !(arg_global[i] && effects);
        if pure {
            continue;
        }
        if value.is_none() {
            return Err(format!("not inlined: the argument '{text}' calls or reads a global, and the function's lines would make it at another time: pass a variable"));
        }
        let u = uses.iter().find(|u| u.i == i).expect("counted");
        if n > 1 || u.cond || called_before(&u.root, &u.node) {
            return Err(format!("not inlined: the argument '{text}' calls or reads a global: the function uses it more than once, or after a call, or on an and/or's right"));
        }
        order.push(u.span.start_line * 100_000 + u.span.start_col);
    }
    if order.windows(2).any(|w| w[0] > w[1]) {
        return Err("not inlined: the arguments that call would be made in another order".into());
    }
    let arg_text = |u: &Use| wrap(crate::walk::text(src, site.args[u.i].span), level(&site.args[u.i], src), u.ctx);
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = parser_rs::lines::split_inclusive(src).collect();
    let indent: String = lines[site.line - 1].chars().take_while(|c| matches!(c, ' ' | '\t')).collect();
    let edit = match (value, &site.node) {
        (Some(e), node) => {
            let origin = (e.span.start_line, e.span.start_col);
            let own_text = crate::walk::text(&callee.text, e.span);
            let edits = uses.iter().map(|u| (rebase(u.span, origin), arg_text(u))).collect();
            let made = splice(&own_text, edits);
            // One parameter alone: the argument's level.
            let lvl = match uses.as_slice() {
                [u] if u.span == e.span => level(&site.args[u.i], src),
                _ => level(e, &callee.text),
            };
            match node {
                Some((n, ctx, _)) => (n.span, wrap(made, lvl, *ctx)),
                None => {
                    // `call F(...)`: a value stands as a statement only when it's a call.
                    let as_call = matches!(e.kind, ExprKind::Call(..)) && !own_text.starts_with('(');
                    if as_call {
                        (whole_line(site.line), format!("{indent}call {made}{nl}"))
                    } else if !effects && !any_call {
                        (whole_line(site.line), String::new())
                    } else {
                        return Err("not inlined: its value isn't a call, and calls: as a statement it can't stand".into());
                    }
                }
            }
        }
        (None, Some(_)) => return Err("not inlined: it returns nothing".into()),
        (None, None) => {
            let edits = uses.iter().map(|u| (u.span, arg_text(u))).collect();
            let made = splice(&callee.text, edits);
            let body: Vec<&str> = parser_rs::lines::split_inclusive(&made).collect();
            let inner = &body[1..body.len().saturating_sub(1)];
            let code: Vec<&&str> = inner.iter().filter(|l| !l.trim().is_empty()).collect();
            let cut = code.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            let mut text = String::new();
            let (mut a, mut b) = (0, inner.len());
            while a < b && inner[a].trim().is_empty() {
                a += 1;
            }
            while b > a && inner[b - 1].trim().is_empty() {
                b -= 1;
            }
            for l in &inner[a..b] {
                let l = l.trim_end_matches(['\r', '\n']);
                if l.trim().is_empty() {
                    text.push_str(nl);
                } else {
                    text.push_str(&format!("{indent}{}{nl}", &l[cut.min(l.len() - l.trim_start().len())..]));
                }
            }
            (whole_line(site.line), text)
        }
    };
    checked(splice(src, vec![edit]), dialect)
}

/// The callee's call at line `line`, column `col` (from 1) of `src`
/// inlined; with no position, every call of the file (those that can't
/// be, kept, each with why).
pub fn inline_call(src: &str, dialect: Dialect, at: Option<(usize, usize)>, callee: &Callee) -> Result<Inlined, String> {
    let program = parse(src, dialect)?;
    if let Some((line, col)) = at {
        let all = sites(&program, &callee.name);
        // The innermost call around the cursor, else the line's `call`.
        let holds = |s: &Site| s.node.as_ref().is_some_and(|(n, _, _)| (n.span.start_line, n.span.start_col) <= (line, col) && (line, col) <= (n.span.end_line, n.span.end_col));
        let site = all
            .iter()
            .filter(|s| holds(s))
            .min_by_key(|s| s.node.as_ref().map(|(n, _, _)| (n.span.end_line - n.span.start_line, n.span.end_col.wrapping_sub(n.span.start_col))))
            .or_else(|| all.iter().find(|s| s.node.is_none() && s.line == line))
            .ok_or(format!("no call of '{}' here", callee.name))?;
        let text = inline_site(src, dialect, &program, site, callee)?;
        return Ok(Inlined { text, count: 1, name: callee.name.clone(), kept: Vec::new() });
    }
    let (mut cur, mut skip, mut count, mut kept) = (src.to_string(), 0, 0, Vec::new());
    for _ in 0..10_000 {
        let program = parse(&cur, dialect)?;
        let all = sites(&program, &callee.name);
        let Some(site) = all.get(skip) else { break };
        match inline_site(&cur, dialect, &program, site, callee) {
            Ok(t) => {
                cur = t;
                count += 1;
            }
            Err(e) => {
                kept.push(format!("line {}: {e}", site.line));
                skip += 1;
            }
        }
    }
    Ok(Inlined { text: cur, count, name: callee.name.clone(), kept })
}

/// Function `name` taken out of `src` (its comment lines right above it,
/// and a blank line after it, with it): the text after, and what went.
pub fn remove_function(src: &str, dialect: Dialect, name: &str) -> Result<(String, String), String> {
    let c = callee(src, dialect, name)?;
    let lines: Vec<&str> = parser_rs::lines::split_inclusive(src).collect();
    let mut first = c.first;
    while first > 1 && lines[first - 2].trim_start().starts_with("//") && !lines[first - 2].trim_start().starts_with("//!") {
        first -= 1;
    }
    let mut last = c.last;
    if lines.get(last).is_some_and(|l| l.trim().is_empty()) && (first == 1 || lines[first - 2].trim().is_empty()) {
        last += 1;
    }
    let gone: String = lines[first - 1..last].concat();
    let out = checked(splice(src, vec![(Span::new(first, 1, last + 1, 1), String::new())]), dialect)?;
    Ok((out, gone))
}

#[cfg(test)]
#[path = "inline_at.test.rs"]
mod tests;
