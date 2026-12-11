//! Formatting JASS and vJASS: each line moved left or right to its level,
//! never a line added, removed or joined (see [`parser_rs::format`]).
//!
//! A line's level is the blocks it's in ([`crate::blocks`]: a JASS
//! block is its keywords, `function` to `endfunction` ...; `else` and
//! `elseif` stand at their `if`).
//!
//! A `//! zinc` block is formatted as Zinc at its directives' level. A
//! textmacro's, novjass's or inject's lines, text and not code of their
//! place, move with their opening directive and keep their own layout.
//! The lines a string goes on into stay as they are.
//!
//! Within a line only spaces are added: one where a binary operator or
//! the word after a comma touches its neighbour (`a+b` → `a + b`,
//! `f(a,b)` → `f(a, b)`); a unary `-` or `+` keeps its operand
//! (`-1`, `(-x)`, `return -1`), and spaces already there (an
//! alignment) stay.

use parser_rs::format::{edits, line_count, literal_lines, Indent};
use parser_rs::{tokenize_lossy, Edit, Kw, Punct, Span, Token, TokenKind};

use crate::lexer::Dialect;

/// The level of each line of `src`, read as `dialect`: the blocks it's in
/// ([`crate::blocks`], the editor's folds' and line breaks' too).
pub fn indents(src: &str, dialect: Dialect) -> Vec<Indent> {
    let lexed = tokenize_lossy(src, dialect.spec());
    let mut indents = vec![Indent::Level(0); line_count(src)];
    literal_lines(&lexed, 1, &mut indents);
    let levels = parser_rs::blocks::levels(&crate::blocks::blocks(src, dialect), indents.len());
    for (indent, level) in indents.iter_mut().zip(levels.iter()) {
        if matches!(indent, Indent::Level(_)) {
            *indent = Indent::Level(*level);
        }
    }
    // An embedded block: its directives at the level here, its lines
    // Zinc's or its own.
    for t in &lexed.tokens {
        let TokenKind::Embedded(block) = &t.kind else { continue };
        let open = block.open.start_line;
        let depth = levels.get(open - 1).copied().unwrap_or(0);
        // The closing directive's line, or past the end.
        let end = block.close.map_or(indents.len() + 1, |c| c.start_line);
        indents[open - 1] = Indent::Level(depth);
        if let Some(c) = block.close {
            indents[c.start_line - 1] = Indent::Level(depth);
        }
        let inner: Vec<Indent> = if block.lang == "zinc" {
            zinc_rs::format::indents_at(&block.source, block.first_line, depth)
        } else {
            vec![Indent::Follow(open); line_count(&block.source)]
        };
        for (i, indent) in inner.into_iter().enumerate() {
            let l = block.first_line + i;
            if l < end && l <= indents.len() {
                indents[l - 1] = indent;
            }
        }
    }
    indents
}

/// The edits that indent `src`'s lines `lines` (1-based, inclusive), read
/// as `dialect`, each level `unit`, and space their operators and commas
/// ([`spacing`]).
pub fn format(src: &str, dialect: Dialect, unit: &str, lines: std::ops::RangeInclusive<usize>) -> Vec<Edit> {
    let mut out = edits(src, &indents(src, dialect), unit, lines.clone());
    out.extend(spacing(src, dialect, lines));
    out.sort_by_key(|e| (e.span.start_line, e.span.start_col));
    out
}

/// A binary operator of JASS (and jass-vm's `&&`, `||`, `+=`, `-=`).
fn is_binary(p: Punct) -> bool {
    matches!(
        p,
        Punct::Plus
            | Punct::Minus
            | Punct::Star
            | Punct::Slash
            | Punct::Assign
            | Punct::EqEq
            | Punct::NotEq
            | Punct::Lt
            | Punct::Gt
            | Punct::LtEq
            | Punct::GtEq
            | Punct::AndAnd
            | Punct::OrOr
            | Punct::PlusAssign
            | Punct::MinusAssign
    )
}

/// Does a value end with `t` (so a `-` after it is binary)?
fn ends_value(t: &Token<TokenKind>) -> bool {
    match &t.kind {
        TokenKind::Ident(_) | TokenKind::Int(_) | TokenKind::Real(_) | TokenKind::Str(_) => true,
        TokenKind::Punct(p) => matches!(p, Punct::RParen | Punct::RBracket),
        TokenKind::Keyword(k) => matches!(k, Kw::True | Kw::False | Kw::Null),
        _ => false,
    }
}

/// The spaces `src`'s lines `lines` lack: one inserted between a binary
/// operator and what touches it, and after a comma. A `+` or `-` with no
/// value before it on its line is unary: its operand stays at it.
pub fn spacing(src: &str, dialect: Dialect, lines: std::ops::RangeInclusive<usize>) -> Vec<Edit> {
    let lexed = tokenize_lossy(src, dialect.spec());
    let tokens: Vec<&Token<TokenKind>> = lexed.tokens.iter().filter(|t| t.kind != TokenKind::Eof).collect();
    let binary = |i: usize| match tokens[i].kind {
        TokenKind::Punct(p) if is_binary(p) => {
            if matches!(p, Punct::Plus | Punct::Minus) {
                i > 0 && tokens[i - 1].end_line == tokens[i].line && ends_value(tokens[i - 1])
            } else {
                true
            }
        }
        _ => false,
    };
    let mut out = Vec::new();
    for i in 1..tokens.len() {
        let (a, b) = (tokens[i - 1], tokens[i]);
        if a.end_line != b.line || a.end_col != b.col || !lines.contains(&b.line) {
            continue;
        }
        if matches!(a.kind, TokenKind::Embedded(_)) || matches!(b.kind, TokenKind::Embedded(_)) {
            continue;
        }
        let comma = matches!(a.kind, TokenKind::Punct(Punct::Comma));
        // A word against a bracket: `if(`, `and(`, `not(`, `)and`, `)then`.
        let opens = matches!(a.kind, TokenKind::Keyword(Kw::If | Kw::ElseIf | Kw::ExitWhen | Kw::Return | Kw::And | Kw::Or | Kw::Not)) && matches!(b.kind, TokenKind::Punct(Punct::LParen));
        let closes = matches!(a.kind, TokenKind::Punct(Punct::RParen | Punct::RBracket)) && matches!(b.kind, TokenKind::Keyword(Kw::And | Kw::Or | Kw::Then));
        if comma || opens || closes || binary(i - 1) || binary(i) {
            out.push(Edit { span: Span::new(b.line, b.col, b.line, b.col), text: " ".into() });
        }
    }
    out
}

#[cfg(test)]
#[path = "format.test.rs"]
mod tests;
