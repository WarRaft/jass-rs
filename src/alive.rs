//! `life-405`: a unit's life compared with 0.405 (`.405`) to tell whether
//! it's alive (`GetUnitState(u, UNIT_STATE_LIFE) > .405`,
//! `GetUnitStateSwap(UNIT_STATE_LIFE, u) < 0.405` ...). A myth spread
//! through many maps: a unit is dead by its flag, not its life; `common.ai`'s
//! `UnitAlive(u)` tells it ([`crate::ai`]: the build declares it). Only
//! that number: other thresholds are left as written. Its fix
//! ([`apply`]) writes `UnitAlive(u)` (`>`, `>=`) or `not UnitAlive(u)`
//! (`<`, `<=`), the number on either side.

use crate::ast::{BinOp, Expr, ExprKind, Program};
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

fn check(e: &Expr) -> Option<(&Expr, bool)> {
    let ExprKind::Binary(a, op, b) = &e.kind else { return None };
    match (life_of(a), is_405(b), life_of(b), is_405(a), op) {
        (Some(u), true, _, _, BinOp::Gt | BinOp::GtEq) => Some((u, true)),
        (Some(u), true, _, _, BinOp::Lt | BinOp::LtEq) => Some((u, false)),
        (_, _, Some(u), true, BinOp::Lt | BinOp::LtEq) => Some((u, true)),
        (_, _, Some(u), true, BinOp::Gt | BinOp::GtEq) => Some((u, false)),
        _ => None,
    }
}

/// Every such comparison of `program`.
pub fn found(program: &Program) -> Vec<Found> {
    let mut out = Vec::new();
    crate::walk::roots(program, &mut |root, _| {
        crate::walk::exprs(root, false, &mut |e, tight| match check(e) {
            Some((u, alive)) => {
                out.push(Found { span: e.span, unit: u.span, alive, wrap: tight });
                false
            }
            None => true,
        })
    });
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
    let text_of = |s: parser_rs::Span| crate::walk::text(src, s);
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
