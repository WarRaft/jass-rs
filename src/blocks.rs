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

use parser_rs::blocks::{Block, Builder, Close};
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

/// The closer `kw` is.
fn closer(kw: Kw) -> Option<&'static str> {
    Some(match kw {
        Kw::EndFunction => "endfunction",
        Kw::EndGlobals => "endglobals",
        Kw::EndIf => "endif",
        Kw::EndLoop => "endloop",
        Kw::EndLibrary => "endlibrary",
        Kw::EndScope => "endscope",
        Kw::EndStruct => "endstruct",
        Kw::EndInterface => "endinterface",
        Kw::EndModule => "endmodule",
        Kw::EndMethod => "endmethod",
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

/// The blocks of `src` read as `dialect`, in the order they open
/// ([`parser_rs::blocks::Builder`]).
pub fn blocks(src: &str, dialect: Dialect) -> Vec<Block> {
    let lexed = tokenize_lossy(src, dialect.spec());
    let past = line_count(src) + 1;
    let tokens: Vec<_> = lexed.tokens.iter().filter(|t| t.kind != TokenKind::Eof).collect();
    let mut b = Builder::new();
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
            let at = (e.open.start_line, e.open.start_col);
            b.open(opener, closer, at, at);
            if let Some(c) = e.close {
                b.close(closer, (c.start_line, c.start_col));
            }
            // Past its closing directive.
            let after = e.close.map_or(past, |c| c.start_line + 1);
            while i < tokens.len() && tokens[i].line < after {
                i += 1;
            }
            continue;
        }
        // The line's own word, after its modifiers, and the one after it.
        let mut own = here
            .iter()
            .map_while(|t| match t.kind {
                TokenKind::Keyword(k) => Some((k, (t.line, t.col))),
                _ => None,
            })
            .skip_while(|(k, _)| is_modifier(*k));
        let Some((kw, at)) = own.next() else { continue };
        let after = own.next().map(|(k, _)| k);
        if let Some(c) = closer(kw) {
            b.close(c, at);
        } else if matches!(kw, Kw::Else | Kw::ElseIf) {
            b.part("if", line);
        } else if let Some((opener, closer)) = opens(kw) {
            // What has no body opens nothing.
            let body = match kw {
                Kw::Function => after != Some(Kw::Interface),
                Kw::Method => b.top().is_none_or(|t| t.opener != "interface"),
                _ => true,
            };
            if body {
                b.open(opener, closer, at, (line, here[0].col));
            }
        }
    }
    b.finish(past)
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
///
/// `blocks` are the file's ([`blocks`], worked out once a version), `text`
/// is line `line`'s own: only it is lexed.
pub fn close_after(blocks: &[Block], text: &str, dialect: Dialect, line: usize) -> Option<Close> {
    let closer = parser_rs::blocks::to_close(blocks, line).map(|b| b.closer);
    let lexed = parser_rs::lexer::tokenize_lossy_at(text, dialect.spec(), line);
    let here = parser_rs::blocks::line_tokens(&lexed.tokens, line);
    // After its modifiers (`static if`).
    let own = here.iter().position(|t| !matches!(t.kind, TokenKind::Keyword(m) if is_modifier(m))).unwrap_or(here.len());
    let insert = parser_rs::blocks::lacking(&here[own..], &[Kw::If, Kw::ElseIf], Kw::Then, " then");
    (closer.is_some() || insert.is_some()).then_some(Close { closer, insert })
}

#[cfg(test)]
#[path = "blocks.test.rs"]
mod tests;
