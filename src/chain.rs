//! `condition-chain`: a boolean function whose body is guards, each
//! `if E then return true|false endif` (no `else`, nothing more in it),
//! then a `return X`: the World Editor's conditions
//! (`Trig_..._Func002C`, `Trig_..._Conditions`), one `if` an operand of
//! its "and" or "or". It says one value in many lines: `not E and ...` for
//! a guard returning false, `E or ...` for one returning true, in order,
//! `X` last (`and true`, `or false` dropped). JASS's `and` and `or` stop
//! as soon as they know, so the conditions are evaluated as the guards
//! did. Its fix (`fix.rs`, `condition-chain`) writes it so; after it,
//! one called once is `inline-function`'s.

use crate::ast::{Expr, ExprKind, FunctionDecl, Program, Stmt, TopLevel};

/// A guard: its condition and what it returns.
pub struct Guard<'a> {
    pub cond: &'a Expr,
    pub returns: bool,
    pub line: usize,
}

/// A function's guards and what it returns after them, if it's one.
pub fn of(f: &FunctionDecl) -> Option<(Vec<Guard<'_>>, &Expr)> {
    if f.sig.returns.as_deref() != Some("boolean") || f.body.len() < 2 {
        return None;
    }
    let (last, guards) = f.body.split_last()?;
    let Stmt::Return { value: Some(x), .. } = last else { return None };
    let guards = guards
        .iter()
        .map(|s| match s {
            Stmt::If { branches, else_branch: None, line, .. } => match branches.as_slice() {
                [(cond, body)] => match body.as_slice() {
                    [Stmt::Return { value: Some(Expr { kind: ExprKind::BoolLiteral(b), .. }), .. }] => Some(Guard { cond, returns: *b, line: *line }),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some((guards, x))
}

/// The functions of `program` (at its top, in its libraries) that are.
pub fn found(program: &Program) -> Vec<&FunctionDecl> {
    fn go<'a>(items: &'a [TopLevel], out: &mut Vec<&'a FunctionDecl>) {
        for item in items {
            match item {
                TopLevel::Function(f) if of(f).is_some() => out.push(f),
                TopLevel::Library(l) => go(&l.items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    go(&program.items, &mut out);
    out
}

/// `condition-chain`'s warnings.
pub fn lint(program: &Program) -> Vec<parser_rs::Diagnostic> {
    found(program)
        .into_iter()
        .map(|f| parser_rs::Diagnostic::warning(parser_rs::rule::CONDITION_CHAIN, format!("function '{}' returns its conditions by 'if's: one 'return' of them says it", f.sig.name), f.sig.line))
        .collect()
}

#[cfg(test)]
#[path = "chain.test.rs"]
mod tests;
