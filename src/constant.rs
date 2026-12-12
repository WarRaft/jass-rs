//! `constant-condition`: an `or` of `x != a` and `x != b` (the same `x`,
//! `a` and `b` other literals) is always true, an `and` of `x == a` and
//! `x == b` always false: World Editor's "or" of "not equal to" where
//! "and" was meant (Edemium's `GetDestructableTypeId(d) != 'B00V' or
//! GetDestructableTypeId(d) != 'B00S' or ...`). Only said: what was meant
//! is the author's to tell. `x` the same text; reals aside (a NaN is
//! unequal to all).

use crate::ast::{BinOp, Expr, ExprKind, Program};

/// A literal's value as written (`'hfoo'` and `0x68666F6F` one).
fn literal(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::IntLiteral(i) => Some(format!("i{i}")),
        ExprKind::StringLiteral(s) => Some(format!("s{s}")),
        _ => None,
    }
}

/// `e` as `x op literal` (either side): x's text and the literal.
fn compared(e: &Expr, op: BinOp, src: &str) -> Option<(String, String)> {
    let ExprKind::Binary(a, o, b) = &e.kind else { return None };
    if *o != op {
        return None;
    }
    match (literal(a), literal(b)) {
        (None, Some(l)) => Some((crate::walk::text(src, a.span).split_whitespace().collect::<Vec<_>>().join(" "), l)),
        (Some(l), None) => Some((crate::walk::text(src, b.span).split_whitespace().collect::<Vec<_>>().join(" "), l)),
        _ => None,
    }
}

/// The chain of `op`'s operands (`a or b or c`), parentheses of their own
/// taken through.
fn chain<'a>(e: &'a Expr, op: BinOp, out: &mut Vec<&'a Expr>) {
    match &e.kind {
        ExprKind::Binary(a, o, b) if *o == op => {
            chain(a, op, out);
            chain(b, op, out);
        }
        _ => out.push(e),
    }
}

/// `constant-condition`'s warnings of `program` (its text `src`).
pub fn lint(program: &Program, src: &str) -> Vec<parser_rs::Diagnostic> {
    let mut out = Vec::new();
    crate::walk::roots(program, &mut |root, _| {
        crate::walk::exprs(root, false, &mut |e, _| {
            let (op, cmp, value) = match &e.kind {
                ExprKind::Binary(_, BinOp::Or, _) => (BinOp::Or, BinOp::NotEq, "true"),
                ExprKind::Binary(_, BinOp::And, _) => (BinOp::And, BinOp::Eq, "false"),
                _ => return true,
            };
            let mut ops = Vec::new();
            chain(e, op, &mut ops);
            let found: Vec<(String, String)> = ops.iter().filter_map(|o| compared(o, cmp, src)).collect();
            let hit = found.iter().enumerate().find_map(|(i, (x, l))| found[i + 1..].iter().find(|(y, m)| y == x && m != l).map(|_| x.clone()));
            if let Some(x) = hit {
                let (what, joined) = if op == BinOp::Or { ("!=", "or") } else { ("==", "and") };
                out.push(
                    parser_rs::Diagnostic::warning(parser_rs::rule::CONSTANT_CONDITION, format!("always {value}: '{x}' {what} two values, joined by '{joined}' (meant '{}'?)", if op == BinOp::Or { "and" } else { "or" }), e.span.start_line).at(e.span),
                );
                // Its operands' chains: the same one.
                return false;
            }
            true
        })
    });
    out
}

#[cfg(test)]
#[path = "constant.test.rs"]
mod tests;
