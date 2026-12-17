//! `keyword-name`: a name in strict JASS that's a keyword in vJASS
//! (`this`, `struct`, `method` ...; [`crate::token::VJASS_ONLY`]). The game
//! reads it (JassHelper's own output is full of `local integer this`), but
//! the code can't move to the project's sources as it is: there it's a
//! keyword. A weak warning (`info`) at each declaration of one.
//!
//! The fix renames it everywhere in the file: `this` → `this_a`, or
//! `this_b` ... the first the file has nowhere (no name, no word in a
//! string or a comment: a declared `this_a` stays what it was). A rename
//! to a name the file doesn't have changes nothing, and that's checked:
//! the file renamed back, token by token, must be the file it was (no
//! new name met where it wasn't put), and the renamed one must parse. A function or a
//! global whose name a string holds (`ExecuteFunc("method")`) isn't
//! renamed: the string would name another.

use std::collections::{BTreeMap, HashSet};

use parser_rs::{Diagnostic, Edit, Fix, tokenize_lossy};

use crate::ast::{Program, Stmt, TopLevel};
use crate::lexer::Dialect;
use parser_rs::rule;
use crate::token::{Token, TokenKind, VJASS_ONLY};

/// Whether `name` is one of vJASS's keywords the game's JASS hasn't.
pub fn is_keyword(name: &str) -> bool {
    VJASS_ONLY.iter().any(|k| k.as_str() == name)
}

/// The renames of `src` (strict JASS): each keyword name it has, to the
/// name it gets. In the order of the names.
pub fn renames(src: &str) -> BTreeMap<String, String> {
    let lexed = tokenize_lossy(src, Dialect::Strict.spec());
    let mut idents: HashSet<&str> = HashSet::new();
    let mut words: HashSet<String> = HashSet::new();
    for t in &lexed.tokens {
        match &t.kind {
            TokenKind::Ident(s) => {
                idents.insert(s);
            }
            TokenKind::Str(s) => words.extend(s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map(str::to_string)),
            _ => {}
        }
    }
    // Every word of the file (comments too): a new name is none of them.
    let all: HashSet<&str> = src.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).collect();
    let Ok(program) = crate::parse_with(src, Dialect::Strict) else { return BTreeMap::new() };
    let top: HashSet<&str> = top_names(&program);
    let mut out = BTreeMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    let mut names: Vec<&str> = idents.iter().copied().filter(|n| is_keyword(n)).collect();
    names.sort_unstable();
    for name in names {
        if top.contains(name) && words.contains(name) {
            continue;
        }
        let Some(new) = ('a'..='z').map(|c| format!("{name}_{c}")).find(|n| !all.contains(n.as_str()) && !taken.contains(n)) else { continue };
        taken.insert(new.clone());
        out.insert(name.to_string(), new);
    }
    out
}

/// The names `program` declares at its top: functions, globals, natives, types.
fn top_names(program: &Program) -> HashSet<&str> {
    let mut out = HashSet::new();
    for item in &program.items {
        match item {
            TopLevel::Function(f) => {
                out.insert(f.sig.name.as_str());
            }
            TopLevel::Native(s) => {
                out.insert(s.name.as_str());
            }
            TopLevel::Globals(gs) => out.extend(gs.iter().map(|g| g.name.as_str())),
            TopLevel::Global(g) => {
                out.insert(g.name.as_str());
            }
            TopLevel::TypeDef { name, .. } => {
                out.insert(name.as_str());
            }
            _ => {}
        }
    }
    out
}

/// The edits renaming every token `old` of `src` to `new`.
fn edits(tokens: &[Token], old: &str, new: &str) -> Vec<Edit> {
    tokens.iter().filter(|t| matches!(&t.kind, TokenKind::Ident(s) if s == old)).map(|t| Edit { span: t.span(), text: new.to_string() }).collect()
}

/// `src` with the renames made, when it's strict JASS; how many names.
/// Proved: renamed back, it reads as the program it was.
pub fn apply(src: &str, dialect: Dialect) -> (String, usize) {
    if dialect != Dialect::Strict {
        return (src.to_string(), 0);
    }
    let renames = renames(src);
    if renames.is_empty() {
        return (src.to_string(), 0);
    }
    let tokens = tokenize_lossy(src, dialect.spec()).tokens;
    let all: Vec<Edit> = renames.iter().flat_map(|(old, new)| edits(&tokens, old, new)).collect();
    let out = parser_rs::apply_edits(src, &all);
    let fixed = tokenize_lossy(&out, dialect.spec()).tokens;
    let back: Vec<Edit> = renames.iter().flat_map(|(old, new)| edits(&fixed, new, old)).collect();
    // Renamed back: the file it was, and both read as strict JASS.
    let back = parser_rs::apply_edits(&out, &back);
    if back != src || crate::parse_with(&out, dialect).is_err() {
        return (src.to_string(), 0);
    }
    (out, renames.len())
}

/// The declarations of keyword names in `program` (its source `src`,
/// strict JASS): an `info` at each, its fix renaming it in the whole file.
pub fn lint(program: &Program, src: &str) -> Vec<Diagnostic> {
    let renames = renames(src);
    if renames.is_empty() {
        return Vec::new();
    }
    let tokens = tokenize_lossy(src, Dialect::Strict.spec()).tokens;
    let mut out = Vec::new();
    let mut say = |name: &str, line: usize| {
        let Some(new) = renames.get(name) else { return };
        let Some(at) = tokens.iter().find(|t| t.line == line && matches!(&t.kind, TokenKind::Ident(s) if s == name)) else { return };
        let message = format!("'{name}' is a keyword in vJASS: the game reads it, the project's sources wouldn't (Fix renames it '{new}')");
        out.push(Diagnostic::info(rule::KEYWORD_NAME, message, line).at(at.span()).with_fix(Fix { title: format!("Rename '{name}' to '{new}' in the file"), edits: edits(&tokens, name, new) }));
    };
    for item in &program.items {
        match item {
            TopLevel::Function(f) => {
                say(&f.sig.name, f.sig.line);
                for p in &f.sig.params {
                    say(&p.name, f.sig.line);
                }
                // Strict JASS's locals: at the function's top.
                for st in &f.body {
                    if let Stmt::Local { name, line, .. } = st {
                        say(name, *line);
                    }
                }
            }
            TopLevel::Native(s) => {
                say(&s.name, s.line);
                for p in &s.params {
                    say(&p.name, s.line);
                }
            }
            TopLevel::Globals(gs) => gs.iter().for_each(|g| say(&g.name, g.line)),
            TopLevel::Global(g) => say(&g.name, g.line),
            TopLevel::TypeDef { name, line, .. } => say(name, *line),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "keyword_name.test.rs"]
mod tests;
