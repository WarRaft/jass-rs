//! `ExecuteFunc`'s name worked out as the map is built: what each call
//! names, when its argument's value can be told without running it (a
//! literal; `+` of those; a constant global, a local set once, of those),
//! so it's a call of that function like any other (go to definition,
//! references, rename, unused). One whose value is told only as the game
//! runs is `dynamic-execute-func`'s error: nothing can say what it
//! calls (so no function of no parameters can be told unused).

use std::collections::HashMap;

use parser_rs::{Diagnostic, Span};

use crate::ast::{Expr, ExprKind, FunctionDecl, Program, Stmt, StructMember, TopLevel};

/// One `ExecuteFunc` call: the name its argument comes to, if that's told
/// as the map is built, and the argument.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub name: Option<String>,
    /// The string the name is written as, when it's one literal (where it
    /// is, its quotes left out): a reference there, renamed with the
    /// function.
    pub literal: Option<Span>,
    /// When it isn't told: the text it surely begins and ends with
    /// (`"RaceMethods_" + id`: that and nothing).
    pub ends: (String, String),
    /// The argument.
    pub arg: Span,
    pub line: usize,
}

/// A value worked out: the string, and the literal it is when it's one.
struct Value {
    text: String,
    literal: Option<Span>,
}

/// Every `ExecuteFunc` call of `program`, in its functions and methods.
pub fn calls(program: &Program) -> Vec<Call> {
    let mut constants: HashMap<&str, &Expr> = HashMap::new();
    each_global(&program.items, &mut |g| {
        if g.is_constant
            && !g.is_array
            && let Some(e) = &g.initializer
        {
            constants.insert(&g.name, e);
        }
    });
    let mut out = Vec::new();
    each_function(&program.items, &mut |body| {
        let f = Locals::of(body);
        walk(body, &mut |name, args, line| {
            if name != "ExecuteFunc" || args.len() != 1 {
                return;
            }
            let v = value(&args[0], &constants, &f, 0);
            let ends = if v.is_some() { Default::default() } else { (end(&args[0], true, &constants, &f), end(&args[0], false, &constants, &f)) };
            out.push(Call { ends, name: v.as_ref().map(|v| v.text.clone()), literal: v.and_then(|v| v.literal), arg: args[0].span, line });
        });
    });
    out
}

/// `dynamic-execute-func`: an `ExecuteFunc` whose name is told only as the
/// game runs.
pub fn check(program: &Program, diags: &mut Vec<Diagnostic>) {
    for c in calls(program).into_iter().filter(|c| c.name.is_none()) {
        diags.push(
            Diagnostic::error(
                parser_rs::rule::DYNAMIC_EXECUTE_FUNC,
                "ExecuteFunc of a name told only as the game runs: which function it calls can't be known (a literal, or constants and locals set once of literals, can)",
                c.line,
            )
            .at(c.arg),
        );
    }
}

/// A function's locals set once (where declared, never `set`): each its
/// value.
struct Locals<'a> {
    once: HashMap<&'a str, &'a Expr>,
}

impl<'a> Locals<'a> {
    fn of(body: &'a [Stmt]) -> Self {
        let mut declared: HashMap<&'a str, Option<&'a Expr>> = HashMap::new();
        let mut set: Vec<&'a str> = Vec::new();
        fn scan<'a>(stmts: &'a [Stmt], declared: &mut HashMap<&'a str, Option<&'a Expr>>, set: &mut Vec<&'a str>) {
            for s in stmts {
                match s {
                    Stmt::Local { name, initializer, is_array, .. } => {
                        declared.insert(name, if *is_array { None } else { initializer.as_ref() });
                    }
                    Stmt::Set { name, .. } => set.push(name),
                    Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                        branches.iter().for_each(|(_, b)| scan(b, declared, set));
                        else_branch.iter().for_each(|b| scan(b, declared, set));
                    }
                    Stmt::Loop { body, .. } => scan(body, declared, set),
                    Stmt::Debug { stmt, .. } => scan(std::slice::from_ref(stmt), declared, set),
                    _ => {}
                }
            }
        }
        scan(body, &mut declared, &mut set);
        let once = declared.into_iter().filter(|(n, _)| !set.contains(n)).filter_map(|(n, e)| Some((n, e?))).collect();
        Locals { once }
    }
}

/// The text `e`, whose value isn't told, begins (`first`) or ends with.
fn end(e: &Expr, first: bool, constants: &HashMap<&str, &Expr>, locals: &Locals) -> String {
    match &e.kind {
        ExprKind::Binary(a, crate::ast::BinOp::Add, b) => {
            let side = if first { a } else { b };
            value(side, constants, locals, 0).map_or_else(|| end(side, first, constants, locals), |v| v.text)
        }
        _ => String::new(),
    }
}

/// `e`'s string value, if it's told as the map is built.
fn value(e: &Expr, constants: &HashMap<&str, &Expr>, locals: &Locals, depth: usize) -> Option<Value> {
    if depth > 16 {
        return None;
    }
    match &e.kind {
        ExprKind::StringLiteral(s) => {
            // Its text between the quotes, when it's written as it is (no escapes).
            let inner = Span::new(e.span.start_line, e.span.start_col + 1, e.span.end_line, e.span.end_col.saturating_sub(1));
            let plain = e.span.start_line == e.span.end_line && e.span.end_col.saturating_sub(e.span.start_col) == s.chars().count() + 2;
            Some(Value { text: s.clone(), literal: plain.then_some(inner) })
        }
        ExprKind::Binary(a, crate::ast::BinOp::Add, b) => {
            let (a, b) = (value(a, constants, locals, depth + 1)?, value(b, constants, locals, depth + 1)?);
            Some(Value { text: a.text + &b.text, literal: None })
        }
        // A local first: it hides a global of its name.
        ExprKind::Var(n) => match locals.once.get(n.as_str()) {
            Some(init) => value(init, constants, locals, depth + 1),
            None => value(constants.get(n.as_str())?, constants, &Locals { once: HashMap::new() }, depth + 1),
        },
        _ => None,
    }
}

fn each_global<'a>(items: &'a [TopLevel], f: &mut impl FnMut(&'a crate::ast::GlobalDecl)) {
    for item in items {
        match item {
            TopLevel::Globals(g) => g.iter().for_each(&mut *f),
            TopLevel::Global(g) => f(g),
            TopLevel::Library(l) => each_global(&l.items, f),
            TopLevel::StaticIf { .. } => each_global_refs(item.static_if_items(), f),
            _ => {}
        }
    }
}

fn each_global_refs<'a>(items: impl Iterator<Item = &'a TopLevel>, f: &mut impl FnMut(&'a crate::ast::GlobalDecl)) {
    for item in items {
        each_global(std::slice::from_ref(item), f);
    }
}

/// Each function's and method's body.
fn each_function<'a>(items: &'a [TopLevel], f: &mut impl FnMut(&'a [Stmt])) {
    for item in items {
        match item {
            TopLevel::Function(FunctionDecl { body, .. }) => f(body),
            TopLevel::Library(l) => each_function(&l.items, f),
            TopLevel::StaticIf { .. } => {
                for i in item.static_if_items() {
                    each_function(std::slice::from_ref(i), f);
                }
            }
            TopLevel::Struct(s) => methods(&s.members, f),
            TopLevel::Module(t) => methods(&t.members, f),
            _ => {}
        }
    }
}

fn methods<'a>(members: &'a [StructMember], f: &mut impl FnMut(&'a [Stmt])) {
    for m in crate::ast::all_members(members) {
        if let StructMember::Method(md) = m
            && let Some(body) = &md.body
        {
            f(body);
        }
    }
}

/// Every call in `stmts` (statements' and expressions'): its name, its
/// arguments, its line.
fn walk<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a str, &'a [Expr], usize)) {
    fn expr<'a>(e: &'a Expr, line: usize, f: &mut impl FnMut(&'a str, &'a [Expr], usize)) {
        if let ExprKind::Call(n, args) = &e.kind {
            f(n, args, line);
        }
        for c in e.children() {
            expr(c, line, f);
        }
    }
    for s in stmts {
        match s {
            Stmt::Call { name, args, line, .. } => {
                f(name, args, *line);
                args.iter().for_each(|a| expr(a, *line, f));
            }
            Stmt::Local { initializer, line, .. } => initializer.iter().for_each(|e| expr(e, *line, f)),
            Stmt::Set { index, value, line, .. } => {
                index.iter().for_each(|e| expr(e, *line, f));
                expr(value, *line, f);
            }
            Stmt::If { branches, else_branch, line, .. } | Stmt::StaticIf { branches, else_branch, line, .. } => {
                for (c, b) in branches {
                    expr(c, *line, f);
                    walk(b, f);
                }
                else_branch.iter().for_each(|b| walk(b, f));
            }
            Stmt::Loop { body, .. } => walk(body, f),
            Stmt::ExitWhen { cond, line } => expr(cond, *line, f),
            Stmt::Return { value, line } => value.iter().for_each(|e| expr(e, *line, f)),
            Stmt::Debug { stmt, .. } => walk(std::slice::from_ref(stmt), f),
            Stmt::SetMember { target, index, value, line, .. } => {
                expr(target, *line, f);
                index.iter().for_each(|e| expr(e, *line, f));
                expr(value, *line, f);
            }
            Stmt::CallMethod { call, line, .. } => expr(call, *line, f),
        }
    }
}

#[cfg(test)]
#[path = "execute.test.rs"]
mod tests;
