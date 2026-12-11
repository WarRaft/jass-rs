//! JASS's and vJASS's blocks by their tokens ([`parser_rs::blocks`]): a
//! line starting with `function`, `globals`, `if`, `loop` (vJASS's
//! `library`, `scope`, `struct`, `interface`, `module`, `method`, `static
//! if`) opens one, its `end...` closes it, `else` and `elseif` split an
//! `if`. Modifiers before the word (`private`, `public`, `static`,
//! `constant`, `stub`, `debug`) don't matter. What has no body opens
//! nothing: `function interface`, a method of an interface. vJASS's
//! `//! zinc`, `//! textmacro`, `//! novjass`, `//! inject` are blocks of
//! their directives. cJass's `{ }` are blocks too ([`braces`], by
//! Zinc's tokens, the formatter's levels not theirs). The formatter's levels, the editor's folds and
//! declarations' ends, and what a line break closes all come from here.

use parser_rs::blocks::{Block, Close};
use parser_rs::format::line_count;
use parser_rs::{tokenize_lossy, Kw, TokenKind};

use crate::lexer::Dialect;

/// What `kw` opens, with its closer.
fn opens(kw: Kw) -> Option<(&'static str, &'static str)> {
    Some(match kw {
        Kw::Function => ("function", "endfunction"),
        Kw::Globals => ("globals", "endglobals"),
        Kw::If => ("if", "endif"),
        Kw::Loop => ("loop", "endloop"),
        Kw::Library | Kw::LibraryOnce => ("library", "endlibrary"),
        Kw::Scope => ("scope", "endscope"),
        Kw::Struct => ("struct", "endstruct"),
        Kw::Interface => ("interface", "endinterface"),
        Kw::Module => ("module", "endmodule"),
        Kw::Method => ("method", "endmethod"),
        _ => return None,
    })
}

/// The opener `kw` closes.
fn closes(kw: Kw) -> Option<&'static str> {
    Some(match kw {
        Kw::EndFunction => "function",
        Kw::EndGlobals => "globals",
        Kw::EndIf => "if",
        Kw::EndLoop => "loop",
        Kw::EndLibrary => "library",
        Kw::EndScope => "scope",
        Kw::EndStruct => "struct",
        Kw::EndInterface => "interface",
        Kw::EndModule => "module",
        Kw::EndMethod => "method",
        _ => return None,
    })
}

/// A word before a declaration's or statement's own keyword.
pub(crate) fn is_modifier(kw: Kw) -> bool {
    matches!(kw, Kw::Private | Kw::Public | Kw::Static | Kw::Constant | Kw::Stub | Kw::Debug)
}

/// An embedded block's directives.
fn directives(lang: &str) -> (&'static str, &'static str) {
    match lang {
        "zinc" => ("//! zinc", "//! endzinc"),
        "textmacro" => ("//! textmacro", "//! endtextmacro"),
        "novjass" => ("//! novjass", "//! endnovjass"),
        _ => ("//! inject", "//! endinject"),
    }
}

/// The blocks of `src` read as `dialect`, in the order they open.
pub fn blocks(src: &str, dialect: Dialect) -> Vec<Block> {
    let lexed = tokenize_lossy(src, dialect.spec());
    let past = line_count(src) + 1;
    let tokens: Vec<_> = lexed.tokens.iter().filter(|t| t.kind != TokenKind::Eof).collect();
    let mut out: Vec<Block> = Vec::new();
    // The open blocks, innermost last: their indexes in `out`.
    let mut stack: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let line = tokens[i].line;
        let start = i;
        while i < tokens.len() && tokens[i].line == line {
            i += 1;
        }
        let here = &tokens[start..i];
        if let Some(TokenKind::Embedded(e)) = here.first().map(|t| &t.kind) {
            let (opener, closer) = directives(e.lang);
            let end = e.close.map(|c| c.start_line);
            let at = (e.open.start_line, e.open.start_col);
            out.push(Block { opener, closer, line: at.0, col: at.1, head: at, parts: Vec::new(), end, until: end.unwrap_or(past), stop: e.close.map_or((past, 0), |c| (c.start_line, c.start_col)) });
            // Past its closing directive.
            let after = end.map_or(past, |e| e + 1);
            while i < tokens.len() && tokens[i].line < after {
                i += 1;
            }
            continue;
        }
        let words: Vec<Kw> = here
            .iter()
            .map_while(|t| match t.kind {
                TokenKind::Keyword(k) => Some(k),
                _ => None,
            })
            .collect();
        let mut own = words.iter().copied().skip_while(|k| is_modifier(*k));
        let kw = own.next();
        let after = own.next();
        let Some(kw) = kw else { continue };
        // The word's own token: its position.
        let at = here.iter().find(|t| t.kind == TokenKind::Keyword(kw)).map_or((line, 1), |t| (t.line, t.col));
        if let Some(opener) = closes(kw) {
            // The innermost of it; those inside it, open, stop here.
            if let Some(k) = stack.iter().rposition(|&b| out[b].opener == opener) {
                for &b in &stack[k..] {
                    out[b].until = line;
                    out[b].stop = at;
                }
                out[stack[k]].end = Some(line);
                stack.truncate(k);
            }
            continue;
        }
        if matches!(kw, Kw::Else | Kw::ElseIf) {
            if let Some(&top) = stack.last().filter(|&&b| out[b].opener == "if") {
                out[top].parts.push(line);
            }
            continue;
        }
        let body = match kw {
            Kw::Function => after != Some(Kw::Interface),
            Kw::Method => stack.last().is_none_or(|&b| out[b].opener != "interface"),
            _ => true,
        };
        if let Some((opener, closer)) = opens(kw).filter(|_| body) {
            stack.push(out.len());
            out.push(Block { opener, closer, line, col: at.1, head: (line, here[0].col), parts: Vec::new(), end: None, until: past, stop: (past, 0) });
        }
    }
    out
}

/// cJass's `{ }` blocks of `src` ([`parser_rs::blocks::brackets`]): by
/// Zinc's tokens (strings, rawcodes, comments as JASS's); none without a `{`.
pub fn braces(src: &str) -> Vec<Block> {
    if !src.contains('{') {
        return Vec::new();
    }
    let mut all = parser_rs::blocks::brackets(&tokenize_lossy(src, &zinc_rs::lexer::SPEC).tokens);
    all.retain(|b| b.opener == "{");
    all
}

/// What a line broken after line `line` of `src` closes
/// ([`parser_rs::blocks::to_close`]): its left-open opener's closer, and
/// the `then` an `if` / `elseif` lacks, after its last token. `elseif x`
/// closes nothing, but gets its `then`.
pub fn close_after(src: &str, dialect: Dialect, line: usize) -> Option<Close> {
    let all = blocks(src, dialect);
    let closer = parser_rs::blocks::to_close(&all, line).map(|b| b.closer);
    let lexed = tokenize_lossy(src, dialect.spec());
    let here: Vec<_> = lexed.tokens.iter().filter(|t| t.line == line && t.kind != TokenKind::Eof).collect();
    let first = here.iter().map(|t| &t.kind).find(|k| !matches!(k, TokenKind::Keyword(m) if is_modifier(*m)));
    let wants_then = matches!(first, Some(TokenKind::Keyword(Kw::If | Kw::ElseIf))) && here.len() > 1 && !here.iter().any(|t| t.kind == TokenKind::Keyword(Kw::Then));
    let insert = wants_then.then(|| here.last().map(|t| (t.end_col, " then"))).flatten();
    (closer.is_some() || insert.is_some()).then_some(Close { closer, insert })
}

#[cfg(test)]
#[path = "blocks.test.rs"]
mod tests;
