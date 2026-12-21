use crate::token::{JASS_KEYWORDS, Token, VJASS_KEYWORDS};
use parser_rs::{EmbedSpec, LexSpec, NumberSpec, ParseError, Punct};

/// jass-vm's lexical rules for the shared [`parser_rs::lexer`]: `//`
/// comments only, rawcodes, JASS's small operator set and jass-vm's
/// own (`!`, `&&`, `||`, `+=`, `-=`; see [`Dialect::JassVm`]).
pub const SPEC: LexSpec = LexSpec {
    puncts: EXTENDED_PUNCTS,
    ..STRICT_SPEC
};

/// Strict JASS's: exactly the game's tokens (see [`Dialect::Strict`]).
pub const STRICT_SPEC: LexSpec = LexSpec {
    keywords: JASS_KEYWORDS,
    // JASS reals may start or end with the dot: `.5`, `2144.`; hex may
    // be `$1F`; a leading 0 is octal: `017`.
    numbers: NumberSpec {
        leading_dot: true,
        trailing_dot: true,
        leading_zero_octal: true,
        wrapping_ints: true,
        dollar_hex: true,
        ..LexSpec::BASE.numbers
    },
    line_comment: "//",
    block_comment: None,
    rawcodes: true,
    // The game's strings and rawcodes: a line break is part of one; a
    // string's only escapes are `\\` and `\"`.
    jass_literals: true,
    comment_to_lf: true,
    puncts: JASS_PUNCTS,
    ..LexSpec::BASE
};

const JASS_PUNCTS: &[Punct] = &[
    Punct::Plus,
    Punct::Minus,
    Punct::Star,
    Punct::Slash,
    Punct::Percent,
    Punct::EqEq,
    Punct::NotEq,
    Punct::Gt,
    Punct::Lt,
    Punct::GtEq,
    Punct::LtEq,
    Punct::Assign,
    Punct::LParen,
    Punct::RParen,
    Punct::LBracket,
    Punct::RBracket,
    Punct::Comma,
];

/// jass-vm's: the game's, and `!` (`not`), `&&` (`and`), `||`
/// (`or`), `+=` and `-=` (in `set`). No program of the game's reads
/// otherwise with them.
const EXTENDED_PUNCTS: &[Punct] = &[
    Punct::Plus,
    Punct::Minus,
    Punct::Star,
    Punct::Slash,
    Punct::Percent,
    Punct::EqEq,
    Punct::NotEq,
    Punct::Gt,
    Punct::Lt,
    Punct::GtEq,
    Punct::LtEq,
    Punct::Assign,
    Punct::LParen,
    Punct::RParen,
    Punct::LBracket,
    Punct::RBracket,
    Punct::Comma,
    Punct::Bang,
    Punct::AndAnd,
    Punct::OrOr,
    Punct::PlusAssign,
    Punct::MinusAssign,
];

/// vJASS's: jass-vm's and `.` (members).
const VJASS_PUNCTS: &[Punct] = &[
    Punct::Plus,
    Punct::Minus,
    Punct::Star,
    Punct::Slash,
    Punct::Percent,
    Punct::EqEq,
    Punct::NotEq,
    Punct::Gt,
    Punct::Lt,
    Punct::GtEq,
    Punct::LtEq,
    Punct::Assign,
    Punct::LParen,
    Punct::RParen,
    Punct::LBracket,
    Punct::RBracket,
    Punct::Comma,
    Punct::Bang,
    Punct::AndAnd,
    Punct::OrOr,
    Punct::PlusAssign,
    Punct::MinusAssign,
    Punct::Dot,
    // `a:X`, JassHelper's `X[a]`.
    Punct::Colon,
];

/// A `//! zinc` ... `//! endzinc` block: Zinc embedded in vJASS. The lexer
/// turns each block into one `TokenKind::Embedded` token, and the parser
/// hands it to `zinc-rs` (see `TopLevel::Zinc`).
pub const ZINC_EMBED: EmbedSpec = EmbedSpec {
    lang: "zinc",
    open: "//! zinc",
    close: "//! endzinc",
    prefix: false,
};

/// A `//! textmacro NAME [takes a, b]` (or `textmacro_once`) ...
/// `//! endtextmacro` block: text JassHelper's preprocessor puts where a
/// `//! runtextmacro` names it (a build does: `wc3-build`'s `preprocess`),
/// not code of its own place. One token, skipped by the parser.
pub const TEXTMACRO_EMBED: EmbedSpec = EmbedSpec {
    lang: "textmacro",
    open: "//! textmacro",
    close: "//! endtextmacro",
    prefix: true,
};

/// A `//! novjass` ... `//! endnovjass` block: what JassHelper leaves out
/// (often a library's documentation). One token, skipped by the parser.
/// Text after the opening word is taken as JassHelper (and the build's
/// preprocessor) takes it, a remark: `//! novjass ( Disables the compiler
/// until the next endnovjass )`, as BPower's TextSplat2 writes it.
pub const NOVJASS_EMBED: EmbedSpec = EmbedSpec {
    lang: "novjass",
    open: "//! novjass",
    close: "//! endnovjass",
    prefix: true,
};

/// An `//! inject main` (`config`) ... `//! endinject` block: the lines
/// JassHelper puts in place of the map's `main` (`config`); the build reads
/// them as a function (`wc3-build`'s `preprocess`). One token, skipped by
/// the parser, as a statement of it isn't one outside a function.
pub const INJECT_EMBED: EmbedSpec = EmbedSpec {
    lang: "inject",
    open: "//! inject",
    close: "//! endinject",
    prefix: true,
};

/// The vJASS dialect: JASS plus vJASS keywords, `/* */` comments and
/// embedded Zinc blocks. Same tokens, same parser; only the active
/// vocabulary differs. vJASS's own constructs (`library`, `struct`, ...)
/// aren't parsed yet.
pub const VJASS_SPEC: LexSpec = LexSpec {
    keywords: VJASS_KEYWORDS,
    block_comment: Some(("/*", "*/")),
    // JassHelper's: `/* a /* b */ c */` is one comment.
    nested_block_comments: true,
    embeds: &[ZINC_EMBED, TEXTMACRO_EMBED, NOVJASS_EMBED, INJECT_EMBED],
    puncts: VJASS_PUNCTS,
    ..SPEC
};

/// Which JASS dialect to read; it picks the [`LexSpec`].
///
/// Chosen **per file** by its settings ([`Dialect::of`]: its project's
/// language sections, its header over them), so one project can mix
/// plain JASS, vJASS (with embedded Zinc) and strict JASS. vJASS by
/// default ([`Dialect::detect`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dialect {
    /// jass-vm, our JASS and the default: the game's JASS (`//! zinc` is
    /// just a comment, `library` is a name) and what no program of the
    /// game's can mean otherwise: `!` for `not`, `&&` for `and`, `||` for
    /// `or`, `set x += e` and `set x -= e` ... No valid program of the
    /// game's can be written that jass-vm doesn't read, or reads another
    /// way. A build writes it as the game's (or as jass-vm's bytecode).
    #[default]
    JassVm,
    /// Strict JASS: exactly what the game reads, for checking compiled
    /// code (a built `war3map.j`, the game's own scripts).
    Strict,
    /// vJASS (JassHelper), including embedded `//! zinc` blocks.
    VJass,
}

impl Dialect {
    /// The dialect of a JASS file with `settings` (its project's, its
    /// header's over them: `parser_rs::settings`): strict JASS when
    /// `jass.strict=1`, else vJASS when it's on (the default), else
    /// jass-vm; `None` when JASS is off (`jass.enable=0`: the file
    /// isn't read).
    pub fn of(settings: &parser_rs::settings::Settings) -> Option<Dialect> {
        if !settings.jass {
            return None;
        }
        Some(if settings.strict {
            Dialect::Strict
        } else if settings.vjass_on() {
            Dialect::VJass
        } else {
            Dialect::JassVm
        })
    }

    /// The dialect of `src` alone: the defaults, its header over them
    /// (`// @vjass.enable=0`, `// @jass.strict=1`), vJASS without one. A
    /// file whose header turns JASS off is read as JASS all the same: who
    /// calls this has a JASS file to read.
    pub fn detect(src: &str) -> Dialect {
        let mut settings = parser_rs::settings::Settings::default();
        settings.apply(&parser_rs::settings::header(src, SPEC.line_comment));
        settings.jass = true;
        Dialect::of(&settings).expect("JASS on")
    }

    /// The dialect named `name` (case-insensitive): `jass-vm`, `strict`
    /// or `vjass`.
    pub fn from_name(name: &str) -> Option<Dialect> {
        match name.to_ascii_lowercase().as_str() {
            "jass-vm" => Some(Dialect::JassVm),
            "strict" => Some(Dialect::Strict),
            "vjass" => Some(Dialect::VJass),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dialect::JassVm => "jass-vm",
            Dialect::Strict => "strict",
            Dialect::VJass => "vjass",
        }
    }

    pub fn spec(self) -> &'static LexSpec {
        match self {
            Dialect::JassVm => &SPEC,
            Dialect::Strict => &STRICT_SPEC,
            Dialect::VJass => &VJASS_SPEC,
        }
    }
}

pub struct Lexer;

impl Lexer {
    pub fn tokenize(src: &str) -> Result<Vec<Token>, ParseError> {
        Lexer::tokenize_with(src, Dialect::JassVm)
    }

    pub fn tokenize_with(src: &str, dialect: Dialect) -> Result<Vec<Token>, ParseError> {
        parser_rs::tokenize(src, dialect.spec())
    }

    /// Every comment of `src`, its words joined by one space (so lines
    /// indented again are the same), sorted: what code that moves or
    /// fixes lines must keep, compared before and after.
    pub fn comments(src: &str, dialect: Dialect) -> Vec<String> {
        let lexed = parser_rs::lexer::tokenize_lossy(src, dialect.spec());
        // Where each line starts, in chars, broken as the cursor breaks them.
        let chars: Vec<char> = src.chars().collect();
        let mut starts = vec![0usize, 0];
        for (i, &c) in chars.iter().enumerate() {
            if c == '\n' || (c == '\r' && chars.get(i + 1) != Some(&'\n')) {
                starts.push(i + 1);
            }
        }
        let at = |line: usize, col: usize| starts.get(line).map_or(chars.len(), |s| (s + col - 1).min(chars.len()));
        let mut out: Vec<String> = lexed
            .comments
            .iter()
            .map(|s| {
                let text: String = chars[at(s.start_line, s.start_col)..at(s.end_line, s.end_col).max(at(s.start_line, s.start_col))].iter().collect();
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .collect();
        out.sort();
        out
    }
}

#[cfg(test)]
#[path = "lexer.test.rs"]
mod tests;
