//! Fixes: what can be written shorter with one meaning only, rewritten
//! (`fix`). Each fix has a name (`FIXES`), which a project turns off in
//! its `wc3.bni`'s `[fix]`; all are on by default.
//!
//! A fix is found by tokens and **proved by reading the result again**:
//! the file fixed must parse in its dialect to the same program (its
//! tree, `render_tree`, lines aside). One that doesn't is not made: of a
//! fix's edits, those that keep the program are kept (when they're few
//! enough to try one by one), else none of them.
//!
//! Strict JASS (a map's `war3map.j`) gets only the fixes that keep it the
//! game's JASS. Any other file is jass-vm's, whatever preprocessors'
//! features are on over it (vJASS ...: they're features, not another
//! language), and also loses what jass-vm doesn't need: `call`, `set`,
//! `local`, `takes nothing`, `returns nothing`.

use parser_rs::{apply_edits, tokenize_lossy, Edit, Span};

use crate::lexer::Dialect;
use crate::token::{Kw, Punct, Token, TokenKind};

/// A fix: its name (`[fix]`'s key), whether strict JASS gets it too, the
/// lint rule that would report what it writes (on for a file, the fix
/// isn't made there), and what it does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixKind {
    pub name: &'static str,
    pub strict: bool,
    pub rule: Option<&'static str>,
    pub does: &'static str,
}

/// Every fix, in the order they're made.
pub const FIXES: &[FixKind] = &[
    FixKind { name: "empty-else", strict: true, rule: None, does: "an empty 'else' removed" },
    FixKind {
        name: "redundant-parentheses",
        strict: true,
        rule: None,
        does: "parentheses around a whole condition, value, index or argument, around one operand, or doubled, removed",
    },
    FixKind { name: "redundant-call", strict: false, rule: Some(parser_rs::rule::IMPLICIT_KEYWORD), does: "'call' before a call removed" },
    FixKind { name: "redundant-set", strict: false, rule: Some(parser_rs::rule::IMPLICIT_KEYWORD), does: "'set' before an assignment removed" },
    FixKind { name: "redundant-local", strict: false, rule: Some(parser_rs::rule::IMPLICIT_KEYWORD), does: "'local' before a local removed" },
    FixKind {
        name: "redundant-nothing",
        strict: false,
        rule: Some(parser_rs::rule::IMPLICIT_SIGNATURE),
        does: "'takes nothing' and 'returns nothing' removed",
    },
];

/// The fix named `name`.
pub fn kind(name: &str) -> Option<&'static FixKind> {
    FIXES.iter().find(|f| f.name == name)
}

/// A file fixed: its text, and how many places each fix changed (those
/// that changed some, in `FIXES`' order).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fixed {
    pub text: String,
    pub counts: Vec<(&'static str, usize)>,
}

/// How many places of one fix are tried one by one when together they
/// don't keep the program.
const ONE_BY_ONE: usize = 64;

/// `src` (read in `dialect`) with every fix `on` says is on made. Code
/// that doesn't parse is left as it is.
pub fn fix(src: &str, dialect: Dialect, on: impl Fn(&FixKind) -> bool) -> Fixed {
    let mut out = Fixed { text: src.to_string(), counts: Vec::new() };
    let Some(want) = meaning(src, dialect) else { return out };
    let keeps = |text: &str| meaning(text, dialect).as_deref() == Some(want.as_str());
    for kind in FIXES {
        if (!kind.strict && dialect == Dialect::Strict) || !on(kind) {
            continue;
        }
        let text = Text::new(&out.text);
        let places = places(kind.name, &out.text, &text, dialect);
        if places.is_empty() {
            continue;
        }
        let made = |chosen: &[&Vec<usize>]| apply_edits(&out.text, &text.deletions(chosen.iter().flat_map(|p| p.iter().copied()).collect()));
        let every: Vec<&Vec<usize>> = places.iter().collect();
        let all = made(&every);
        let (fixed, n) = if keeps(&all) {
            (all, places.len())
        } else if places.len() <= ONE_BY_ONE {
            let mut kept: Vec<&Vec<usize>> = Vec::new();
            for p in &places {
                kept.push(p);
                if !keeps(&made(&kept)) {
                    kept.pop();
                }
            }
            (made(&kept), kept.len())
        } else {
            continue;
        };
        if n > 0 {
            out.text = fixed;
            out.counts.push((kind.name, n));
        }
    }
    out
}

/// What a program means: its tree, without lines (a removed line moves
/// those below it) and empty `else`s. `None` when it doesn't parse.
fn meaning(src: &str, dialect: Dialect) -> Option<String> {
    fn label(l: &str) -> &str {
        match l.find(" (line") {
            Some(at) if l.ends_with(')') => &l[..at],
            _ => l,
        }
    }
    fn write(node: &parser_rs::Node, depth: usize, out: &mut String) {
        out.extend(std::iter::repeat_n(' ', depth));
        *out += label(&node.label);
        out.push('\n');
        for child in &node.children {
            if child.label == "Else" && child.children.is_empty() {
                continue;
            }
            write(child, depth + 1, out);
        }
    }
    let program = crate::parse_with(src, dialect).ok()?;
    let mut out = String::new();
    write(&crate::printer::build_tree(&program), 0, &mut out);
    Some(out)
}

/// The places fix `name` changes in `src`, each the characters it
/// deletes, found by tokens: what the result means is checked by `fix`.
fn places(name: &str, src: &str, text: &Text, dialect: Dialect) -> Vec<Vec<usize>> {
    let lexed = tokenize_lossy(src, dialect.spec());
    let toks: Vec<&Token> = lexed.tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Eof)).collect();
    match name {
        "empty-else" => empty_else(&toks, &lexed.comments, text),
        "redundant-parentheses" => parentheses(&toks, text),
        "redundant-call" => keywords(&toks, text, Kw::Call),
        "redundant-set" => keywords(&toks, text, Kw::Set),
        "redundant-local" => keywords(&toks, text, Kw::Local),
        "redundant-nothing" => nothing(&toks, text),
        _ => Vec::new(),
    }
}

fn is_kw(t: Option<&&Token>, kw: Kw) -> bool {
    t.is_some_and(|t| t.kind == TokenKind::Keyword(kw))
}

fn is_punct(t: Option<&&Token>, p: Punct) -> bool {
    t.is_some_and(|t| t.kind == TokenKind::Punct(p))
}

/// `else` right before `endif`, no comment between. On a line of its
/// own (the lines up to `endif` empty), its lines go; else `else` and
/// what's up to `endif`.
fn empty_else(toks: &[&Token], comments: &[Span], text: &Text) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for i in 0..toks.len() {
        let (e, Some(end)) = (toks[i], toks.get(i + 1)) else { continue };
        if e.kind != TokenKind::Keyword(Kw::Else) || end.kind != TokenKind::Keyword(Kw::EndIf) {
            continue;
        }
        let between = |s: &Span| (s.start_line, s.start_col) >= (e.line, e.end_col) && (s.start_line, s.start_col) < (end.line, end.col);
        if comments.iter().any(between) {
            continue;
        }
        let own_line = i == 0 || toks[i - 1].end_line < e.line;
        let (from, to) = if own_line && end.line > e.line { (text.at(e.line, 1), text.at(end.line, 1)) } else { (text.at(e.line, e.col), text.at(end.line, end.col)) };
        out.push((from..to).collect());
    }
    out
}

/// `call`, `set` or `local` starting a statement (never after `debug`),
/// with the spaces after it on its line.
fn keywords(toks: &[&Token], text: &Text, kw: Kw) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.kind != TokenKind::Keyword(kw) || (i > 0 && is_kw(toks.get(i - 1), Kw::Debug)) {
            continue;
        }
        let start = text.at(t.line, t.col);
        let end = text.blank_after(text.at(t.line, t.end_col));
        out.push((start..end).collect());
    }
    out
}

/// `takes nothing` and `returns nothing`, with the spaces before them.
fn nothing(toks: &[&Token], text: &Text) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for i in 0..toks.len().saturating_sub(1) {
        let (a, b) = (toks[i], toks[i + 1]);
        let pair = matches!(a.kind, TokenKind::Keyword(Kw::Takes | Kw::Returns)) && b.kind == TokenKind::Keyword(Kw::Nothing);
        if !pair || a.line != b.line {
            continue;
        }
        let start = text.blank_before(text.at(a.line, a.col));
        out.push((start..text.at(b.line, b.end_col)).collect());
    }
    out
}

/// Parentheses that group nothing: around a whole condition (`if`,
/// `elseif`, `exitwhen`), value (`return`, `=`), index or argument;
/// around one operand (a name, a literal, a call, an element); doubled.
/// The spaces inside them go with them.
fn parentheses(toks: &[&Token], text: &Text) -> Vec<Vec<usize>> {
    // Each `(`'s matching `)`.
    let mut close = vec![None; toks.len()];
    let mut open = Vec::new();
    let mut bracket = vec![None; toks.len()];
    let mut open_bracket = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            TokenKind::Punct(Punct::LParen) => open.push(i),
            TokenKind::Punct(Punct::RParen) => {
                if let Some(o) = open.pop() {
                    close[o] = Some(i);
                }
            }
            TokenKind::Punct(Punct::LBracket) => open_bracket.push(i),
            TokenKind::Punct(Punct::RBracket) => {
                if let Some(o) = open_bracket.pop() {
                    bracket[o] = Some(i);
                }
            }
            _ => {}
        }
    }
    // A call's or a cast's `(` (after a name): not a group.
    let group = |o: usize| o.checked_sub(1).is_none_or(|p| !matches!(toks[p].kind, TokenKind::Ident(_) | TokenKind::Keyword(Kw::ThisType | Kw::This | Kw::Super)));
    let mut out = Vec::new();
    for o in 0..toks.len() {
        let Some(c) = close[o] else { continue };
        if !group(o) {
            continue;
        }
        let prev = o.checked_sub(1).map(|p| toks[p]);
        let next = toks.get(c + 1);
        // `(a).b`, `(a)[i]`: what follows reads the group.
        if is_punct(next, Punct::Dot) || is_punct(next, Punct::LBracket) {
            continue;
        }
        let ends = next.is_none_or(|n| n.line > toks[c].end_line)
            || next.is_some_and(|n| matches!(n.kind, TokenKind::Keyword(Kw::Then) | TokenKind::Punct(Punct::Comma | Punct::RParen | Punct::RBracket)));
        // After a group's `(` it's the group's operand, not a whole.
        let starts = prev.is_some_and(|p| {
            matches!(
                p.kind,
                TokenKind::Keyword(Kw::If | Kw::ElseIf | Kw::ExitWhen | Kw::Return)
                    | TokenKind::Punct(Punct::Assign | Punct::PlusAssign | Punct::MinusAssign | Punct::Comma | Punct::LBracket)
            ) || (p.kind == TokenKind::Punct(Punct::LParen) && !group(o - 1))
        });
        let whole = starts && ends && !c.eq(&(o + 1));
        if !(whole || one_operand(toks, o + 1, c, &close, &bracket)) {
            continue;
        }
        let (a, b) = (toks[o], toks[c]);
        let mut chars: Vec<usize> = (text.at(a.line, a.col)..text.blank_after(text.at(a.line, a.end_col))).collect();
        chars.extend(text.blank_before(text.at(b.line, b.col))..text.at(b.line, b.end_col));
        out.push(chars);
    }
    out
}

/// Are tokens `from..to` one operand: a name, a literal, `function F`,
/// a call or an element (its brackets closing at the end), a group?
fn one_operand(toks: &[&Token], from: usize, to: usize, close: &[Option<usize>], bracket: &[Option<usize>]) -> bool {
    let Some(first) = toks.get(from) else { return false };
    if from + 1 == to {
        return matches!(
            first.kind,
            TokenKind::Ident(_)
                | TokenKind::Int(_)
                | TokenKind::Real(_)
                | TokenKind::Str(_)
                | TokenKind::Keyword(Kw::True | Kw::False | Kw::Null | Kw::This)
        );
    }
    match first.kind {
        TokenKind::Keyword(Kw::Function) => from + 2 == to && matches!(toks[from + 1].kind, TokenKind::Ident(_)),
        TokenKind::Punct(Punct::LParen) => close[from] == Some(to - 1),
        TokenKind::Ident(_) => match toks.get(from + 1).map(|t| &t.kind) {
            Some(TokenKind::Punct(Punct::LParen)) => close[from + 1] == Some(to - 1),
            Some(TokenKind::Punct(Punct::LBracket)) => bracket[from + 1] == Some(to - 1),
            _ => false,
        },
        _ => false,
    }
}

/// A file's characters, to find a token's and turn deleted characters
/// into edits.
struct Text {
    chars: Vec<char>,
    /// Each line's first character.
    starts: Vec<usize>,
}

impl Text {
    fn new(src: &str) -> Self {
        let chars: Vec<char> = src.chars().collect();
        let mut starts = vec![0];
        for (i, &c) in chars.iter().enumerate() {
            // Every line break: `\r\n`, `\n`, a lone `\r` (`parser_rs::lines`).
            if c == '\n' || (c == '\r' && chars.get(i + 1) != Some(&'\n')) {
                starts.push(i + 1);
            }
        }
        Text { chars, starts }
    }

    /// The character at line `line`, column `col` (both from 1).
    fn at(&self, line: usize, col: usize) -> usize {
        self.starts.get(line - 1).map_or(self.chars.len(), |s| (s + col - 1).min(self.chars.len()))
    }

    /// Line and column (from 1) of character `i`.
    fn pos(&self, i: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|&s| s <= i);
        (line, i - self.starts[line - 1] + 1)
    }

    /// Past the spaces and tabs from `i` on.
    fn blank_after(&self, mut i: usize) -> usize {
        while matches!(self.chars.get(i), Some(' ' | '\t')) {
            i += 1;
        }
        i
    }

    /// Back over the spaces and tabs before `i`.
    fn blank_before(&self, mut i: usize) -> usize {
        while i > 0 && matches!(self.chars[i - 1], ' ' | '\t') {
            i -= 1;
        }
        i
    }

    /// Edits deleting `chars`: one per run, a space left where the
    /// characters on its two sides would run into one word.
    fn deletions(&self, mut chars: Vec<usize>) -> Vec<Edit> {
        chars.sort_unstable();
        chars.dedup();
        let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '"' | '\'' | '$' | '.'));
        let mut out = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let start = chars[i];
            let mut end = start + 1;
            while i + 1 < chars.len() && chars[i + 1] == end {
                i += 1;
                end += 1;
            }
            i += 1;
            let before = start.checked_sub(1).and_then(|b| self.chars.get(b));
            let text = if word(before) && word(self.chars.get(end)) { " " } else { "" };
            let (sl, sc) = self.pos(start);
            let (el, ec) = self.pos(end);
            out.push(Edit { span: Span::new(sl, sc, el, ec), text: text.into() });
        }
        out
    }
}

#[cfg(test)]
#[path = "fix.test.rs"]
mod tests;
