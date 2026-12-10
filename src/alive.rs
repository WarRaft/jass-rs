//! `life-405`: a unit's life compared with 0.405 (`.405`) to tell whether
//! it's alive (`GetUnitState(u, UNIT_STATE_LIFE) > .405`,
//! `GetUnitStateSwap(UNIT_STATE_LIFE, u) < 0.405` ...). A myth spread
//! through many maps: a unit is dead by its flag, not its life; `common.ai`'s
//! `UnitAlive(u)` tells it ([`crate::ai`]: the build declares it). Only
//! that number: other thresholds are left as written. Its fix
//! ([`apply`]) writes `UnitAlive(u)` (`>`, `>=`) or `not UnitAlive(u)`
//! (`<`, `<=`), the number on either side.

use crate::ast::{BinOp, Expr, ExprKind, Program, Stmt, TopLevel};
use crate::lexer::Dialect;

/// A comparison found: its span, the unit's expression's span, alive (or
/// dead).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub span: parser_rs::Span,
    pub unit: parser_rs::Span,
    pub alive: bool,
    /// Its parent binds tighter than `not` would: `not ...` in parentheses.
    pub wrap: bool,
}

fn is_405(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::RealLiteral(v) if (v - 0.405).abs() < 1e-9)
}

/// The unit whose life `e` reads (`GetUnitState(u, UNIT_STATE_LIFE)`,
/// `GetUnitStateSwap(UNIT_STATE_LIFE, u)`).
fn life_of(e: &Expr) -> Option<&Expr> {
    let ExprKind::Call(name, args) = &e.kind else { return None };
    let life = |a: &Expr| matches!(&a.kind, ExprKind::Var(v) if v == "UNIT_STATE_LIFE");
    match (name.as_str(), args.as_slice()) {
        ("GetUnitState", [u, s]) if life(s) => Some(u),
        ("GetUnitStateSwap", [s, u]) if life(s) => Some(u),
        _ => None,
    }
}

fn check(e: &Expr, parent_tight: bool, out: &mut Vec<Found>) {
    if let ExprKind::Binary(a, op, b) = &e.kind {
        let alive = match (life_of(a), is_405(b), life_of(b), is_405(a), op) {
            (Some(u), true, _, _, BinOp::Gt | BinOp::GtEq) => Some((u, true)),
            (Some(u), true, _, _, BinOp::Lt | BinOp::LtEq) => Some((u, false)),
            (_, _, Some(u), true, BinOp::Lt | BinOp::LtEq) => Some((u, true)),
            (_, _, Some(u), true, BinOp::Gt | BinOp::GtEq) => Some((u, false)),
            _ => None,
        };
        if let Some((u, alive)) = alive {
            out.push(Found { span: e.span, unit: u.span, alive, wrap: parent_tight });
            return;
        }
    }
    // `not` goes as `and`/`or`'s operand, a condition, an argument; in
    // anything else (a comparison, arithmetic, `not`), in parentheses.
    let tight = match &e.kind {
        ExprKind::Binary(_, BinOp::And | BinOp::Or, _) => false,
        ExprKind::Binary(..) | ExprKind::Unary(..) => true,
        _ => false,
    };
    for c in e.children() {
        let t = match &e.kind {
            ExprKind::Call(..) | ExprKind::MethodCall(..) | ExprKind::ArrayAccess(..) | ExprKind::Index(..) => false,
            _ => tight,
        };
        check(c, t, out);
    }
}

fn stmts(body: &[Stmt], out: &mut Vec<Found>) {
    for s in body {
        match s {
            Stmt::Local { initializer: Some(e), .. } => check(e, false, out),
            Stmt::Set { index, value, .. } => {
                index.iter().for_each(|i| check(i, false, out));
                check(value, false, out);
            }
            Stmt::Call { args, .. } => args.iter().for_each(|a| check(a, false, out)),
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                for (c, b) in branches {
                    check(c, false, out);
                    stmts(b, out);
                }
                else_branch.iter().for_each(|b| stmts(b, out));
            }
            Stmt::Loop { body, .. } => stmts(body, out),
            Stmt::ExitWhen { cond, .. } => check(cond, false, out),
            Stmt::Return { value: Some(e), .. } => check(e, false, out),
            Stmt::Debug { stmt, .. } => stmts(std::slice::from_ref(stmt), out),
            Stmt::SetMember { target, index, value, .. } => {
                check(target, false, out);
                index.iter().for_each(|i| check(i, false, out));
                check(value, false, out);
            }
            Stmt::CallMethod { call, .. } => check(call, false, out),
            _ => {}
        }
    }
}

fn items(items: &[TopLevel], out: &mut Vec<Found>) {
    for item in items {
        match item {
            TopLevel::Function(f) => stmts(&f.body, out),
            TopLevel::Library(l) => items_of(&l.items, out),
            TopLevel::StaticIf { .. } => items_of(&item.static_if_items().cloned().collect::<Vec<_>>(), out),
            TopLevel::Struct(crate::ast::StructDecl { members, .. }) | TopLevel::Module(crate::ast::TypeDecl { members, .. }) => {
                for m in crate::ast::all_members(members) {
                    if let crate::ast::StructMember::Method(crate::ast::MethodDecl { body: Some(body), .. }) = m {
                        stmts(body, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn items_of(list: &[TopLevel], out: &mut Vec<Found>) {
    items(list, out)
}

/// Every such comparison of `program`.
pub fn found(program: &Program) -> Vec<Found> {
    let mut out = Vec::new();
    items(&program.items, &mut out);
    out
}

/// `life-405`'s warnings.
pub fn lint(program: &Program) -> Vec<parser_rs::Diagnostic> {
    found(program)
        .into_iter()
        .map(|f| {
            let what = if f.alive { "UnitAlive(u)" } else { "not UnitAlive(u)" };
            parser_rs::Diagnostic::warning(parser_rs::rule::LIFE_405, format!("a unit's life against 0.405 doesn't tell whether it's alive (it's dead by its flag): {what} does"), f.span.start_line).at(f.span)
        })
        .collect()
}

/// `src` with every such comparison written with `UnitAlive`; how many.
pub fn apply(src: &str, dialect: Dialect) -> (String, usize) {
    let Ok(program) = crate::parse_with(src, dialect) else { return (src.to_string(), 0) };
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    let text_of = |s: parser_rs::Span| -> String {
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
    };
    let found = found(&program);
    let edits: Vec<parser_rs::Edit> = found
        .iter()
        .map(|f| {
            let call = format!("UnitAlive({})", text_of(f.unit));
            let text = match (f.alive, f.wrap) {
                (true, _) => call,
                (false, false) => format!("not {call}"),
                (false, true) => format!("(not {call})"),
            };
            parser_rs::Edit { span: f.span, text }
        })
        .collect();
    (parser_rs::apply_edits(src, &edits), edits.len())
}

#[cfg(test)]
#[path = "alive.test.rs"]
mod tests;
