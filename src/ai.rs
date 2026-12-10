//! `common.ai`'s natives in a map's code. The game loads `common.ai` only
//! under AI scripts, but its natives (`UnitAlive` ...) work in a map's
//! script declared there as `native`s before its first function.
//!
//! - jass-vm (the sources): they're known as the game's, used without a
//!   declaration; a build declares the ones its script uses
//!   (wc3-build's `Options::ai_natives`).
//! - Strict JASS (the game's own): a use of one with no `native` of it
//!   before the first function is an error, `ai-native` ([`undeclared`]),
//!   whose fix puts the declaration there.

use crate::ast::{Program, TopLevel};
use crate::lexer::Dialect;
use crate::token::TokenKind;

/// A native of `common.ai`: its name and its declaration as written in a
/// map's script (`native UnitAlive takes unit id returns boolean`).
#[derive(Debug, Clone, PartialEq)]
pub struct Native {
    pub name: String,
    pub line: String,
}

/// The natives `common_ai` (its text) declares.
pub fn natives(common_ai: &str) -> Vec<Native> {
    let Ok(p) = crate::parse_with(common_ai, Dialect::Strict) else { return Vec::new() };
    p.items
        .iter()
        .filter_map(|i| match i {
            TopLevel::Native(s) => {
                let takes = if s.params.is_empty() { "nothing".to_string() } else { s.params.iter().map(|p| format!("{} {}", p.type_name, p.name)).collect::<Vec<_>>().join(", ") };
                let constant = if s.is_constant { "constant " } else { "" };
                Some(Native { name: s.name.clone(), line: format!("{constant}native {} takes {takes} returns {}", s.name, s.returns.as_deref().unwrap_or("nothing")) })
            }
            _ => None,
        })
        .collect()
}

/// `natives` as declarations, for the names a file of a map sees.
pub fn declarations(natives: &[Native]) -> crate::names::Declarations {
    let text: String = natives.iter().map(|n| format!("{}\n", n.line)).collect();
    crate::parse_with(&text, Dialect::Strict).map(|p| crate::names::Declarations::of(&p)).unwrap_or_default()
}

/// `ai-native` of strict JASS `src` (`program` its tree): each of
/// `natives` it names without declaring it before its first function, at
/// its first use, with a fix declaring it there.
pub fn undeclared(src: &str, program: &Program, natives: &[Native]) -> Vec<parser_rs::Diagnostic> {
    if natives.is_empty() {
        return Vec::new();
    }
    // Its own natives before the first function.
    let mut declared = std::collections::HashSet::new();
    let mut first_function = None;
    for item in &program.items {
        match item {
            TopLevel::Native(s) if first_function.is_none() => {
                declared.insert(s.name.as_str());
            }
            TopLevel::Function(f) => {
                first_function.get_or_insert(f.sig.line);
            }
            _ => {}
        }
    }
    // Its own functions and natives of the name: not the game's.
    let own: std::collections::HashSet<&str> = program
        .items
        .iter()
        .filter_map(|i| match i {
            TopLevel::Function(f) => Some(f.sig.name.as_str()),
            TopLevel::Native(s) => Some(s.name.as_str()),
            _ => None,
        })
        .collect();
    let Ok(tokens) = crate::lexer::Lexer::tokenize_with(src, Dialect::Strict) else { return Vec::new() };
    let mut out = Vec::new();
    let mut said = std::collections::HashSet::new();
    let at = first_function.unwrap_or(1);
    for t in &tokens {
        let TokenKind::Ident(name) = &t.kind else { continue };
        if declared.contains(name.as_str()) || said.contains(name.as_str()) {
            continue;
        }
        let Some(n) = natives.iter().find(|n| &n.name == name) else { continue };
        if own.contains(name.as_str()) && !declared.contains(name.as_str()) && program.items.iter().any(|i| matches!(i, TopLevel::Function(f) if &f.sig.name == name)) {
            continue;
        }
        said.insert(name.as_str());
        let span = parser_rs::Span::new(t.line, t.col, t.line, t.col + name.chars().count());
        let fix = parser_rs::Fix { title: format!("Declare it before the first function ({})", n.line), edits: vec![parser_rs::Edit { span: parser_rs::Span::new(at, 1, at, 1), text: format!("{}\n", n.line) }] };
        out.push(
            parser_rs::Diagnostic::error(parser_rs::rule::AI_NATIVE, format!("'{name}' is common.ai's native, which the game loads only for AI scripts: declare it before the first function ({})", n.line), t.line)
                .at(span)
                .with_fix(fix),
        );
    }
    out
}

#[cfg(test)]
#[path = "ai.test.rs"]
mod tests;
