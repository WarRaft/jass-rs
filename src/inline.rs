//! Functions that needn't be: one of no parameters doing one thing,
//! called once (`inline-function`: its call becomes what it does), and
//! one with nothing in it (`empty-function`: it and its calls go). Which
//! are is the project's to say (a function's uses are in any file); this
//! module finds the candidates of a file, counts their mentions, and
//! rewrites a file for the names the project chose ([`apply`]).

use std::collections::{HashMap, HashSet};

use parser_rs::{apply_edits, tokenize_lossy, Edit, Span};

use crate::ast::{Expr, ExprKind, FunctionDecl, Program, Stmt, TopLevel};
use crate::effect::{expr_effect, game, Code, Scope};
use crate::lexer::Dialect;
use crate::token::TokenKind;

/// What a function of no parameters does, when it's one thing: its value
/// (`return e`), or one statement (a call, a set) on a line of its own.
fn one_thing(f: &FunctionDecl) -> Option<&Stmt> {
    if !f.sig.params.is_empty() || f.body.len() != 1 {
        return None;
    }
    let s = &f.body[0];
    let ok = match (s, &f.sig.returns) {
        (Stmt::Return { value: Some(_), .. }, Some(_)) => true,
        (Stmt::Call { .. } | Stmt::Set { .. }, None) => true,
        _ => false,
    };
    (ok && !names_in_stmt(s).contains(&f.sig.name)).then_some(s)
}

/// The functions of `program` (at its top) of no parameters that do one
/// thing, or will once `condition-chain` has made their guards one
/// `return` ([`crate::chain::of`]): the candidates of `inline-function`.
pub fn inlinable(program: &Program) -> Vec<String> {
    top(program).filter(|f| (one_thing(f).is_some() || (f.sig.params.is_empty() && crate::chain::of(f).is_some())) && !special(&f.sig.name)).map(|f| f.sig.name.clone()).collect()
}

/// The names `program`'s functions call with no arguments, by name: a
/// call, not `function F` (code given to the game, never inlined).
pub fn called(program: &Program) -> HashSet<String> {
    let mut out = HashSet::new();
    for f in functions(program) {
        each_stmt(&f.body, &mut |s| {
            if let Stmt::Call { name, args, .. } = s
                && args.is_empty()
            {
                out.insert(name.clone());
            }
        });
        each_expr(&f.body, &mut |e| {
            if let ExprKind::Call(n, args) = &e.kind
                && args.is_empty()
            {
                out.insert(n.clone());
            }
        });
    }
    out
}

/// The functions of `program` (at its top) of no parameters with nothing
/// in them: those of `empty-function` (one taking parameters may be a
/// stub its doc comment declares as something).
pub fn empty(program: &Program) -> Vec<&FunctionDecl> {
    top(program).filter(|f| f.body.is_empty() && f.sig.params.is_empty() && f.sig.returns.is_none() && !special(&f.sig.name)).collect()
}

/// `main` and `config`: the game's to call.
fn special(name: &str) -> bool {
    name == "main" || name == "config"
}

fn top(program: &Program) -> impl Iterator<Item = &FunctionDecl> {
    program.items.iter().filter_map(|i| match i {
        TopLevel::Function(f) => Some(f),
        _ => None,
    })
}

/// How many times each of `names` is written in `src` (as a name, or a
/// whole string: `ExecuteFunc("F")`), its declaration too.
pub fn mentions(src: &str, dialect: Dialect, names: &HashSet<String>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for t in tokenize_lossy(src, dialect.spec()).tokens {
        let n = match &t.kind {
            TokenKind::Ident(n) | TokenKind::Str(n) => n,
            _ => continue,
        };
        if names.contains(n) {
            *out.entry(n.clone()).or_insert(0) += 1;
        }
    }
    out
}

/// The calls of `names` in `program` that can go with them: a `call F(...)`
/// statement on a line of its own (no comment there) whose arguments do
/// at most `@effect read`. Each name's count.
pub fn removable_calls(program: &Program, src: &str, dialect: Dialect, names: &HashSet<String>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for (name, _) in droppable_calls(program, src, dialect, names) {
        *out.entry(name).or_insert(0) += 1;
    }
    out
}

/// Those calls: each name and line.
fn droppable_calls(program: &Program, src: &str, dialect: Dialect, names: &HashSet<String>) -> Vec<(String, usize)> {
    let game = game();
    let world = Code::new(program, Some(src), &*game);
    let lexed = tokenize_lossy(src, dialect.spec());
    let commented: HashSet<usize> = lexed.comments.iter().flat_map(|c| c.start_line..=c.end_line).collect();
    let mut out = Vec::new();
    for f in functions(program) {
        // Its parameters and locals: read, they're set (an argument of
        // them does nothing).
        let mut scope = Scope::default();
        for n in f.sig.params.iter().map(|p| p.name.as_str()).chain(locals(&f.body)) {
            scope.own.insert(n.to_string());
            scope.set.insert(n.to_string());
        }
        each_stmt(&f.body, &mut |s| {
            if let Stmt::Call { name, args, line, .. } = s
                && names.contains(name)
                && !commented.contains(line)
                && args.iter().all(|a| expr_effect(a, &scope, &world).droppable())
            {
                out.push((name.clone(), *line));
            }
        });
    }
    out
}

/// `src` with the functions `inline` (each declared here and called once,
/// here) put in place of their call, and the functions
/// `drop` (empty) taken out with every call of them here: the text, how
/// many were inlined, how many dropped. A call is inlined only where
/// what it does means the same (no local or parameter of the caller
/// named as what it reads); code that doesn't parse after is left as it
/// was.
pub fn apply(src: &str, dialect: Dialect, inline: &HashSet<String>, drop: &HashSet<String>) -> (String, usize, usize) {
    // A round inlines into callers that aren't inlined themselves; the
    // next, what that put into them (a chain of them, one at a round).
    let (mut text, mut ni, mut nd) = (src.to_string(), 0, 0);
    let mut drop = drop.clone();
    for _ in 0..32 {
        let (out, i, d) = apply_once(&text, dialect, inline, &drop);
        drop.clear();
        ni += i;
        nd += d;
        if out == text {
            break;
        }
        text = out;
    }
    (text, ni, nd)
}

fn apply_once(src: &str, dialect: Dialect, inline: &HashSet<String>, drop: &HashSet<String>) -> (String, usize, usize) {
    let Ok(program) = crate::parse_with(src, dialect) else { return (src.to_string(), 0, 0) };
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    let mut edits: Vec<Edit> = Vec::new();
    let mut taken: HashSet<usize> = HashSet::new();
    let whole = |from: usize, to: usize| -> Edit {
        // Lines `from..=to` (from 1), their line breaks with them.
        let end = if to < lines.len() { Span::new(from, 1, to + 1, 1) } else { Span::new(from, 1, to, lines[to - 1].chars().count() + 1) };
        Edit { span: end, text: String::new() }
    };
    let end_of = |f: &FunctionDecl| (f.sig.line..=lines.len()).find(|&l| lines[l - 1].trim_start().starts_with("endfunction")).unwrap_or(f.sig.line);
    let declared: HashMap<&str, &FunctionDecl> = top(&program).map(|f| (f.sig.name.as_str(), f)).collect();
    let (mut ni, mut nd) = (0, 0);

    // Inlined: the call replaced by what the function does; only a
    // function named twice here, declared and called (`function F`, a
    // string, a second call: it stays).
    let named = mentions(src, dialect, inline);
    for name in inline {
        if named.get(name) != Some(&2) {
            continue;
        }
        let Some(callee) = find_callee(&program, name) else { continue };
        let Some(thing) = one_thing(callee) else { continue };
        let reads = names_in_stmt(thing);
        let mut done = false;
        for caller in functions(&program) {
            // Not into one inlined itself this round (its lines go).
            if caller.sig.name == *name || done || (inline.contains(&caller.sig.name) && named.get(&caller.sig.name) == Some(&2)) {
                continue;
            }
            let own: HashSet<&str> = caller.sig.params.iter().map(|p| p.name.as_str()).chain(locals(&caller.body)).collect();
            if reads.iter().any(|r| own.contains(r.as_str())) {
                continue;
            }
            match thing {
                Stmt::Return { value: Some(v), .. } => {
                    let mut at = None;
                    each_expr(&caller.body, &mut |e| {
                        if let ExprKind::Call(n, args) = &e.kind
                            && n == name
                            && args.is_empty()
                        {
                            at = Some(e.span);
                        }
                    });
                    if let Some(span) = at {
                        edits.push(Edit { span, text: format!("({})", text_of(&lines, v.span)) });
                        done = true;
                    }
                }
                _ => {
                    let mut at = None;
                    each_stmt(&caller.body, &mut |s| {
                        if let Stmt::Call { name: n, args, line, .. } = s
                            && n == name
                            && args.is_empty()
                        {
                            at = Some(*line);
                        }
                    });
                    let body_line = thing.line();
                    if let Some(line) = at
                        && lines[body_line - 1].trim().len() > 0
                        && !taken.contains(&line)
                    {
                        let indent: String = lines[line - 1].chars().take_while(|c| c.is_whitespace()).collect();
                        let len = lines[line - 1].chars().count();
                        edits.push(Edit { span: Span::new(line, 1, line, len + 1), text: format!("{indent}{}", lines[body_line - 1].trim()) });
                        taken.insert(line);
                        done = true;
                    }
                }
            }
        }
        // Its call put in: the function goes.
        if done
            && let Some(f) = declared.get(name.as_str())
        {
            let end = end_of(f);
            if (f.sig.line..=end).all(|l| !taken.contains(&l)) {
                edits.push(whole(f.sig.line, end));
                taken.extend(f.sig.line..=end);
                ni += 1;
            }
        }
    }

    // Empty: its calls and itself.
    if !drop.is_empty() {
        for (_, line) in droppable_calls(&program, src, dialect, drop) {
            if taken.insert(line) {
                edits.push(whole(line, line));
            }
        }
        let here = mentions(src, dialect, drop);
        let calls = removable_calls(&program, src, dialect, drop);
        for name in drop {
            // Every mention here but its declaration a call that goes.
            let all_go = here.get(name).copied().unwrap_or(0) == 1 + calls.get(name).copied().unwrap_or(0);
            if all_go && let Some(f) = declared.get(name.as_str()) {
                let end = end_of(f);
                if (f.sig.line..=end).all(|l| !taken.contains(&l)) {
                    edits.push(whole(f.sig.line, end));
                    taken.extend(f.sig.line..=end);
                    nd += 1;
                }
            }
        }
    }
    if edits.is_empty() {
        return (src.to_string(), 0, 0);
    }
    edits.sort_by_key(|e| (e.span.start_line, e.span.start_col));
    let out = apply_edits(src, &edits);
    if crate::parse_with(&out, dialect).is_err() {
        return (src.to_string(), 0, 0);
    }
    (out, ni, nd)
}

fn find_callee<'a>(program: &'a Program, name: &str) -> Option<&'a FunctionDecl> {
    top(program).find(|f| f.sig.name == name)
}

/// The text of `span` in `lines`.
fn text_of(lines: &[&str], span: Span) -> String {
    let mut out = String::new();
    for l in span.start_line..=span.end_line {
        let chars: Vec<char> = lines[l - 1].chars().collect();
        let from = if l == span.start_line { span.start_col - 1 } else { 0 };
        let to = if l == span.end_line { (span.end_col - 1).min(chars.len()) } else { chars.len() };
        out.extend(&chars[from.min(to)..to]);
        if l != span.end_line {
            out.push('\n');
        }
    }
    out
}

/// The functions of `program` and of its libraries (methods aside).
fn functions(program: &Program) -> Vec<&FunctionDecl> {
    fn walk<'a>(items: &'a [TopLevel], out: &mut Vec<&'a FunctionDecl>) {
        for i in items {
            match i {
                TopLevel::Function(f) => out.push(f),
                TopLevel::Library(l) => walk(&l.items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&program.items, &mut out);
    out
}

fn locals(body: &[Stmt]) -> Vec<&str> {
    let mut out = Vec::new();
    each_stmt(body, &mut |s| {
        if let Stmt::Local { name, .. } = s {
            out.push(name.as_str());
        }
    });
    out
}

/// Every statement, nested ones too.
fn each_stmt<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                branches.iter().for_each(|(_, b)| each_stmt(b, f));
                else_branch.iter().for_each(|b| each_stmt(b, f));
            }
            Stmt::Loop { body, .. } => each_stmt(body, f),
            Stmt::Debug { stmt, .. } => each_stmt(std::slice::from_ref(stmt), f),
            _ => {}
        }
    }
}

/// Every expression, nested ones too.
fn each_expr<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a Expr)) {
    fn expr<'a>(e: &'a Expr, f: &mut impl FnMut(&'a Expr)) {
        f(e);
        for c in e.children() {
            expr(c, f);
        }
    }
    each_stmt(stmts, &mut |s| match s {
        Stmt::Local { initializer, .. } => initializer.iter().for_each(|e| expr(e, f)),
        Stmt::Set { index, value, .. } => {
            index.iter().for_each(|e| expr(e, f));
            expr(value, f);
        }
        Stmt::Call { args, .. } => args.iter().for_each(|e| expr(e, f)),
        Stmt::If { branches, .. } | Stmt::StaticIf { branches, .. } => branches.iter().for_each(|(c, _)| expr(c, f)),
        Stmt::ExitWhen { cond, .. } => expr(cond, f),
        Stmt::Return { value, .. } => value.iter().for_each(|e| expr(e, f)),
        Stmt::SetMember { target, index, value, .. } => {
            expr(target, f);
            index.iter().for_each(|e| expr(e, f));
            expr(value, f);
        }
        Stmt::CallMethod { call, .. } => expr(call, f),
        _ => {}
    });
}

/// The names a statement reads, sets or calls.
fn names_in_stmt(s: &Stmt) -> HashSet<String> {
    let mut out = HashSet::new();
    if let Stmt::Set { name, .. } | Stmt::Call { name, .. } = s {
        out.insert(name.clone());
    }
    each_expr(std::slice::from_ref(s), &mut |e| match &e.kind {
        ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) | ExprKind::Call(n, _) | ExprKind::FuncRef(n) => {
            out.insert(n.clone());
        }
        _ => {}
    });
    out
}

#[cfg(test)]
#[path = "inline.test.rs"]
mod tests;
