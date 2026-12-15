//! `boolean-compare`: a boolean compared with `true`, `false` or `null`
//! (`x == true`, `x != false`, the World Editor's `(...) != null`): it
//! says `x` or `not x` in more words. The game's VM compares booleans by
//! their truth, not their bits, and a boolean against `null` as against
//! `false` (Game.dll 1.26a, wc3-run's `tests/maps/booleans`: `IsUnitType`,
//! whose true isn't 1, the same with and without `== true`, in a
//! condition and a filter too). Its fix ([`apply`]) writes `x`
//! (`== true`, `!= false`, `!= null`) or `not x` (`== false`, `!= true`,
//! `== null`), the literal on either side; a boolean negated twice
//! (`not not x`, World Editor's `not ( not ( x ) )`) is `x` too. Against
//! `null` only what's
//! known to be a boolean (a comparison, `and`/`or`/`not`, a boolean
//! variable or function): a handle against `null` is another thing.

use std::collections::HashMap;

use crate::ast::{BinOp, Expr, ExprKind, Program, TopLevel, UnaryOp};
use crate::lexer::Dialect;
use crate::walk::Scope;

/// A comparison found: its span, the boolean's span, whether it's
/// `not` the boolean, whether that goes in parentheses where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub span: parser_rs::Span,
    pub value: parser_rs::Span,
    pub negate: bool,
    pub wrap: bool,
    /// `not not x`, not a comparison.
    pub double: bool,
}

/// The file's globals' types and functions' return types.
#[derive(Default)]
struct File<'a> {
    types: HashMap<&'a str, &'a str>,
    returns: HashMap<&'a str, Option<&'a str>>,
}

fn file_of<'a>(items: &'a [TopLevel], file: &mut File<'a>) {
    for item in items {
        match item {
            TopLevel::Globals(g) => {
                for d in g {
                    file.types.insert(d.name.as_str(), d.type_name.as_str());
                }
            }
            TopLevel::Function(f) => {
                file.returns.insert(f.sig.name.as_str(), f.sig.returns.as_deref());
            }
            TopLevel::Native(sig) => {
                file.returns.insert(sig.name.as_str(), sig.returns.as_deref());
            }
            TopLevel::Library(l) => file_of(&l.items, file),
            _ => {}
        }
    }
}

/// Whether `e` is known to be a boolean.
fn boolean(e: &Expr, scope: &Scope, file: &File) -> bool {
    match &e.kind {
        ExprKind::BoolLiteral(_) | ExprKind::Unary(UnaryOp::Not, _) => true,
        ExprKind::Binary(_, op, _) => matches!(op, BinOp::Eq | BinOp::NotEq | BinOp::Gt | BinOp::Lt | BinOp::GtEq | BinOp::LtEq | BinOp::And | BinOp::Or),
        ExprKind::Var(v) | ExprKind::ArrayAccess(v, _) => {
            let t = scope.types.get(v.as_str()).copied().or_else(|| file.types.get(v.as_str()).copied());
            match t {
                Some(t) => t == "boolean",
                None => crate::fix::game_type(v).is_some_and(|t| t == "boolean"),
            }
        }
        ExprKind::Call(n, _) => match file.returns.get(n.as_str()) {
            Some(r) => *r == Some("boolean"),
            None => crate::fix::game_return(n).is_some_and(|t| t == "boolean"),
        },
        _ => false,
    }
}

/// `true` (`Some(true)`), `false` or `null` (`Some(false)`, null too).
fn literal(e: &Expr) -> Option<(bool, bool)> {
    match e.kind {
        ExprKind::BoolLiteral(b) => Some((b, false)),
        ExprKind::Null => Some((false, true)),
        _ => None,
    }
}

fn check<'a>(e: &'a Expr, scope: &Scope, file: &File) -> Option<(&'a Expr, bool)> {
    // `not not x`, `not (not (x))` (parentheses aren't nodes): x.
    if let ExprKind::Unary(UnaryOp::Not, inner) = &e.kind
        && let ExprKind::Unary(UnaryOp::Not, x) = &inner.kind
    {
        return Some((x, false));
    }
    let ExprKind::Binary(a, op @ (BinOp::Eq | BinOp::NotEq), b) = &e.kind else { return None };
    let (x, (value, null)) = match (literal(a), literal(b)) {
        (None, Some(l)) => (&**a, l),
        (Some(l), None) => (&**b, l),
        _ => return None,
    };
    if null && !boolean(x, scope, file) {
        return None;
    }
    // `x == true`, `x != false`: x; `x == false`, `x != true`: not x.
    Some((x, (*op == BinOp::Eq) != value))
}

/// Every such comparison of `program`.
pub fn found(program: &Program) -> Vec<Found> {
    let mut file = File::default();
    file_of(&program.items, &mut file);
    let mut out = Vec::new();
    crate::walk::roots(program, &mut |root, scope| {
        crate::walk::exprs(root, false, &mut |e, tight| match check(e, scope, &file) {
            Some((x, negate)) => {
                out.push(Found { span: e.span, value: x.span, negate, wrap: tight, double: matches!(e.kind, ExprKind::Unary(..)) });
                false
            }
            None => true,
        })
    });
    out
}

/// `boolean-compare`'s warnings.
pub fn lint(program: &Program) -> Vec<parser_rs::Diagnostic> {
    found(program)
        .into_iter()
        .map(|f| {
            let what = if f.negate { "`not` it" } else { "it" };
            let message = if f.double { "a boolean negated twice: it says the same".to_string() } else { format!("a boolean compared with true, false or null: {what} says the same") };
            parser_rs::Diagnostic::warning(parser_rs::rule::BOOLEAN_COMPARE, message, f.span.start_line).at(f.span)
        })
        .collect()
}

/// Whether `e` is an operator's expression not in parentheses of its own
/// (`a == b`, not `(a == b)`).
fn bare(e: &Expr, src: &str) -> bool {
    if !matches!(e.kind, ExprKind::Binary(..) | ExprKind::Unary(..)) {
        return false;
    }
    let own = crate::walk::text(src, e.span).starts_with('(') && e.children().first().is_some_and(|c| (c.span.start_line, c.span.start_col) != (e.span.start_line, e.span.start_col));
    !own
}

/// `src` with every such comparison written `x` or `not x`; how many.
pub fn apply(src: &str, dialect: Dialect) -> (String, usize) {
    let Ok(program) = crate::parse_with(src, dialect) else { return (src.to_string(), 0) };
    // The outermost of nested ones (`(x == true) != false`): the inner
    // ones in the next round.
    let found = found(&program);
    let mut edits: Vec<parser_rs::Edit> = Vec::new();
    for f in &found {
        let x = crate::walk::text(src, f.value);
        let value = by_span(&program, f.value);
        let compound = value.as_ref().is_some_and(|v| bare(v, src));
        let text = if f.negate {
            let inner = if compound { format!("({x})") } else { x };
            if f.wrap { format!("(not {inner})") } else { format!("not {inner}") }
        } else if compound && f.wrap {
            format!("({x})")
        } else {
            x
        };
        edits.push(parser_rs::Edit { span: f.span, text });
    }
    let n = edits.len();
    let out = parser_rs::apply_edits(src, &edits);
    // A boolean compared inside the one rewritten: again on the result.
    if n > 0 && out != src {
        let (again, m) = apply(&out, dialect);
        return (again, n + m);
    }
    (out, n)
}

/// The expression of `program` at `span`.
fn by_span(program: &Program, span: parser_rs::Span) -> Option<Expr> {
    let mut hit = None;
    crate::walk::roots(program, &mut |root, _| {
        crate::walk::exprs(root, false, &mut |e, _| {
            if e.span == span && hit.is_none() {
                hit = Some(e.clone());
            }
            hit.is_none()
        })
    });
    hit
}

#[cfg(test)]
#[path = "boolean.test.rs"]
mod tests;
