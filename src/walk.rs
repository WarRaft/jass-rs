//! Every expression of a program, each with its function's locals and
//! parameters and whether `not ...` written in its place would need
//! parentheses: what the rewriting lints (`alive`, `boolean`) look
//! through.

use std::collections::HashMap;

use crate::ast::{BinOp, Expr, ExprKind, Program, Stmt, StructMember, TopLevel};

/// A function's (a method's) locals and parameters: their types.
#[derive(Default)]
pub struct Scope<'a> {
    pub types: HashMap<&'a str, &'a str>,
}

/// Each expression a statement holds (a condition, a value, an
/// argument ...), with its function's scope.
pub fn roots<'a>(program: &'a Program, f: &mut dyn FnMut(&'a Expr, &Scope<'a>)) {
    items(&program.items, f);
}

fn items<'a>(list: &'a [TopLevel], f: &mut dyn FnMut(&'a Expr, &Scope<'a>)) {
    for item in list {
        match item {
            TopLevel::Function(d) => function(&d.sig.params, &d.body, f),
            TopLevel::Library(l) => items(&l.items, f),
            TopLevel::StaticIf { .. } => {
                for i in item.static_if_items() {
                    items(std::slice::from_ref(i), f);
                }
            }
            TopLevel::Struct(crate::ast::StructDecl { members, .. }) | TopLevel::Module(crate::ast::TypeDecl { members, .. }) => {
                for m in crate::ast::all_members(members) {
                    if let StructMember::Method(crate::ast::MethodDecl { sig, body: Some(body), .. }) = m {
                        function(&sig.params, body, f);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Each expression a function's body holds, with its scope (`roots`' for one function).
pub fn function<'a>(params: &'a [crate::ast::Param], body: &'a [Stmt], f: &mut dyn FnMut(&'a Expr, &Scope<'a>)) {
    let mut scope = Scope::default();
    for p in params {
        scope.types.insert(p.name.as_str(), p.type_name.as_str());
    }
    locals(body, &mut scope);
    stmts(body, &scope, f);
}

fn locals<'a>(body: &'a [Stmt], scope: &mut Scope<'a>) {
    for s in body {
        match s {
            Stmt::Local { type_name, is_array: false, name, .. } => {
                scope.types.insert(name.as_str(), type_name.as_str());
            }
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                branches.iter().for_each(|(_, b)| locals(b, scope));
                else_branch.iter().for_each(|b| locals(b, scope));
            }
            Stmt::Loop { body, .. } => locals(body, scope),
            _ => {}
        }
    }
}

fn stmts<'a>(body: &'a [Stmt], scope: &Scope<'a>, f: &mut dyn FnMut(&'a Expr, &Scope<'a>)) {
    for s in body {
        match s {
            Stmt::Local { initializer: Some(e), .. } => f(e, scope),
            Stmt::Set { index, value, .. } => {
                index.iter().for_each(|i| f(i, scope));
                f(value, scope);
            }
            Stmt::Call { args, .. } => args.iter().for_each(|a| f(a, scope)),
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                for (c, b) in branches {
                    f(c, scope);
                    stmts(b, scope, f);
                }
                else_branch.iter().for_each(|b| stmts(b, scope, f));
            }
            Stmt::Loop { body, .. } => stmts(body, scope, f),
            Stmt::ExitWhen { cond, .. } => f(cond, scope),
            Stmt::Return { value: Some(e), .. } => f(e, scope),
            Stmt::Debug { stmt, .. } => stmts(std::slice::from_ref(stmt), scope, f),
            Stmt::SetMember { target, index, value, .. } => {
                f(target, scope);
                index.iter().for_each(|i| f(i, scope));
                f(value, scope);
            }
            Stmt::CallMethod { call, .. } => f(call, scope),
            _ => {}
        }
    }
}

/// `e` and what's in it, each with whether `not ...` in its place would
/// need parentheses (`not` goes as `and`/`or`'s operand, a condition, an
/// argument; in a comparison, arithmetic or `not`, in parentheses). `f`
/// says whether to go on into it.
pub fn exprs<'a>(e: &'a Expr, tight: bool, f: &mut dyn FnMut(&'a Expr, bool) -> bool) {
    if !f(e, tight) {
        return;
    }
    let inner = match &e.kind {
        ExprKind::Binary(_, BinOp::And | BinOp::Or, _) => false,
        ExprKind::Binary(..) | ExprKind::Unary(..) => true,
        _ => false,
    };
    for c in e.children() {
        let t = match &e.kind {
            ExprKind::Call(..) | ExprKind::MethodCall(..) | ExprKind::ArrayAccess(..) | ExprKind::Index(..) => false,
            _ => inner,
        };
        exprs(c, t, f);
    }
}

/// `span`'s text of `src`.
pub fn text(src: &str, s: parser_rs::Span) -> String {
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    let mut out = String::new();
    for l in s.start_line..=s.end_line {
        let line: Vec<char> = lines.get(l - 1).map(|x| x.chars().collect()).unwrap_or_default();
        let from = if l == s.start_line { s.start_col - 1 } else { 0 };
        let to = if l == s.end_line { (s.end_col - 1).min(line.len()) } else { line.len() };
        out.extend(&line[from.min(to)..to]);
        if l != s.end_line {
            out.push('\n');
        }
    }
    out
}
