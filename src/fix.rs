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
//! `local`, `takes nothing`, `returns nothing`, `globals` ... `endglobals`
//! around its globals.

use std::collections::HashMap;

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
    FixKind {
        name: "empty-if",
        strict: true,
        rule: None,
        does: "an 'if' with nothing in it (no 'else') removed, when its condition does at most `@effect read`",
    },
    FixKind {
        name: "empty-then",
        strict: true,
        rule: None,
        does: "an 'if' with nothing before its 'else' made one of the condition turned round ('==' and '!=' of other than reals, '<' and '>=' of integers, 'not' taken off, else 'not (...)') and what was the else",
    },
    FixKind { name: "empty-else", strict: true, rule: None, does: "an empty 'else' removed" },
    FixKind {
        name: "unused-set",
        strict: true,
        rule: None,
        does: "a value set to a local (a parameter) nothing reads removed, its line with it (a comment there kept), when making it does at most `@effect read`",
    },
    FixKind {
        name: "unused-local",
        strict: true,
        rule: None,
        does: "a local nothing reads removed with what sets it, their lines with it (a comment there kept), when its values do at most `@effect read`; one that's a call changing something stays, alone (`call F()`)",
    },
    FixKind {
        name: "redundant-parentheses",
        strict: true,
        rule: None,
        does: "parentheses around a whole condition, value, index or argument, around one operand, around an operand binding tighter than its neighbours, or doubled, removed",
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
    FixKind {
        name: "boolean-compare",
        strict: true,
        rule: None,
        does: "a boolean compared with true, false or null written as itself (`x == true`, `x != false`, `x != null`) or `not` it (`x == false`, `x != true`, `x == null`); one negated twice (`not (not x)`) as itself; `boolean-compare`'s",
    },
    FixKind {
        name: "life-405",
        strict: false,
        rule: None,
        does: "a unit's life compared with 0.405 (`GetUnitState(u, UNIT_STATE_LIFE) > .405`, `0.405`, either side) written `UnitAlive(u)`, `<` `not UnitAlive(u)` (`life-405`'s; common.ai's native, the build declares it)",
    },
    FixKind {
        name: "redundant-null",
        strict: false,
        rule: None,
        does: "a local (a parameter) set to null that nothing reads after removed (`redundant-null`'s), its line with it (a comment there kept): the build nulls what the game's VM needs",
    },
    FixKind {
        name: "unused-global",
        strict: false,
        rule: None,
        does: "a global nothing in the project uses (`unused-global`'s, not suppressed) removed, its line with it, when its value does at most `@effect read`",
    },
    FixKind {
        name: "unused-function",
        strict: false,
        rule: None,
        does: "a function nothing in the project calls or names (`unused-function`'s, not suppressed) removed, its lines with it (comments above it kept)",
    },
    FixKind {
        name: "empty-function",
        strict: false,
        rule: None,
        does: "a function with nothing in it removed with its calls (each alone on its line, its arguments doing at most `@effect read`), when nothing else in the project names it",
    },
    FixKind {
        name: "wrapper-call",
        strict: true,
        rule: None,
        does: "a call of a function that only passes its parameters on (its body one `call` or `return` of one function given its parameters, literals and globals as they are, of one of them alone, or of operators of its parameters: Blizzard.j's `SetDestructableInvulnerableBJ`, `GetLastCreatedUnit`, `GetBooleanAnd`) written as what it passes on, its parameters the arguments, when that does what the call did (an argument used more than once a literal or a local; one not used or perhaps not evaluated doing at most `@effect read`; none moved past one it must keep its order with; reals kept reals); found by the body, the file's own functions and the project's and the game's (`fix_with`)",
    },
    FixKind {
        name: "condition-chain",
        strict: true,
        rule: None,
        does: "a boolean function of 'if' guards each returning true or false, then a 'return' (World Editor's conditions, `Trig_..._Func002C`), written as one 'return' of their conditions (`not E and ...` for a guard returning false, `E or ...` for one returning true, in order); `not E` written as `empty-then` turns E round",
    },
    FixKind {
        name: "duplicate-function",
        strict: false,
        rule: None,
        does: "a function the same as another of the project (the same parameters' and value's types, the same body but for spaces, comments and its parameters' names; World Editor's `ForGroup` callbacks): its uses made the first's, it removed (the project's to find: the server's Fix)",
    },
    FixKind {
        name: "shared-function",
        strict: false,
        rule: None,
        does: "a function of a trigger's file (`triggers/X.j`, as Split makes them) used by other files moved to `functions/<name>.j` as it's fixed (one there already: stays); the project's to find (the server's Fix)",
    },
    FixKind {
        name: "inline-function",
        strict: false,
        rule: None,
        does: "a function of no parameters doing one thing, called once in its file (`inline-function`'s), put in place of the call (a value in parentheses, a statement as its line) and removed; given as code (`function F`) or named in a string it stays",
    },
    FixKind {
        name: "keyword-name",
        strict: true,
        rule: None,
        does: "a name of strict JASS that's a keyword in vJASS (`this`, `struct` ...) renamed in the whole file to it with `_a` (`_b` ... the first the file has nowhere: no name, no word of a string or comment), proved by renaming it back; a function's or global's name a string holds isn't renamed (`keyword-name`'s)",
    },
    FixKind {
        name: "redundant-globals",
        strict: false,
        rule: Some(parser_rs::rule::GLOBAL_OUTSIDE_GLOBALS),
        does: "'globals' and 'endglobals' around globals removed (each on a line of its own), the globals' indentation with them",
    },
];

/// The fix named `name`.
impl FixKind {
    /// What it does in a few words: an action's title (the editor's light
    /// bulb).
    pub fn title(&self) -> &'static str {
        match self.name {
            "empty-if" => "Remove the empty 'if'",
            "empty-then" => "Turn the condition round and drop the empty 'then'",
            "empty-else" => "Remove the empty 'else'",
            "unused-set" => "Remove the value nothing reads",
            "unused-local" => "Remove the unused local",
            "redundant-parentheses" => "Remove the redundant parentheses",
            "redundant-call" => "Remove 'call'",
            "redundant-set" => "Remove 'set'",
            "redundant-local" => "Remove 'local'",
            "redundant-nothing" => "Remove 'takes nothing' and 'returns nothing'",
            "redundant-globals" => "Remove 'globals' and 'endglobals'",
            "redundant-null" => "Remove the null the build sets",
            "life-405" => "Write it with UnitAlive",
            "boolean-compare" => "Write the boolean as it is",
            "unused-global" => "Remove the unused global",
            "unused-function" => "Remove the unused function",
            "empty-function" => "Remove the empty function and its calls",
            "inline-function" => "Put the function in place of its call",
            "duplicate-function" => "Use the same function instead",
            "shared-function" => "Move the function to functions/",
            "condition-chain" => "Write the conditions as one 'return'",
            "wrapper-call" => "Write what the function passes on",
            "keyword-name" => "Rename the vJASS keyword names",
            _ => self.does,
        }
    }
}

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
    fix_with(src, dialect, on, &[])
}

/// [`fix`], knowing the wrappers (`wrapper-call`) of the project's other
/// files and the game's: [`wrappers_of`] their files.
pub fn fix_with(src: &str, dialect: Dialect, on: impl Fn(&FixKind) -> bool, outside: &[Wrapper]) -> Fixed {
    let mut out = Fixed { text: src.to_string(), counts: Vec::new() };
    let Some(mut want) = meaning(src, dialect, &[]) else { return out };
    // Every comment stays: a fix that takes one out isn't made there.
    let said = crate::lexer::Lexer::comments(src, dialect);
    // Again while something changes: a set gone may leave its local unused.
    for _ in 0..8 {
        let before = out.text.clone();
        // What says a boolean or a unit's life in more words, written
        // shorter (`boolean-compare`, `life-405`): they change the tree on
        // purpose, so what the rest must keep is what they leave.
        for (name, apply) in [("life-405", crate::alive::apply as fn(&str, Dialect) -> (String, usize)), ("boolean-compare", crate::boolean::apply), ("keyword-name", crate::keyword_name::apply)] {
            let Some(kind) = kind(name) else { continue };
            // UnitAlive is common.ai's: not in a strict file (the build declares it elsewhere).
            if !on(kind) || (name == "life-405" && dialect == Dialect::Strict) {
                continue;
            }
            let (text, n) = apply(&out.text, dialect);
            if n > 0 && crate::lexer::Lexer::comments(&text, dialect) == said && let Some(m) = meaning(&text, dialect, &[]) {
                want = m;
                out.text = text;
                match out.counts.iter_mut().find(|(k, _)| *k == name) {
                    Some((_, c)) => *c += n,
                    None => out.counts.push((name, n)),
                }
            }
        }
        for kind in FIXES {
            if (!kind.strict && dialect == Dialect::Strict) || !on(kind) {
                continue;
            }
            let text = Text::new(&out.text);
            let places = places_in(kind.name, &out.text, &text, dialect, &Read::new(&out.text, dialect, None, outside));
            if places.is_empty() {
                continue;
            }
            // What the fixed text must mean: the program, but for the lines
            // the places take out of it (an unused local's).
            let old = places.iter().any(|p| !p.gone.is_empty() || p.inv.is_some() || p.chain.is_some() || p.call.is_some() || !p.calls.is_empty()).then(|| tree(&out.text, dialect)).flatten();
            let keeps = |fixed: &str, chosen: &[&Place]| crate::lexer::Lexer::comments(fixed, dialect) == said && keeps(fixed, dialect, old.as_ref(), &want, chosen);
            let made = |chosen: &[&Place]| apply_edits(&out.text, &edits(&text, chosen));
            let every: Vec<&Place> = places.iter().collect();
            let all = made(&every);
            let (fixed, n) = if keeps(&all, &every) {
                (all, places.len())
            } else if places.len() <= ONE_BY_ONE {
                let mut kept: Vec<&Place> = Vec::new();
                for p in &places {
                    kept.push(p);
                    if !keeps(&made(&kept), &kept) {
                        kept.pop();
                    }
                }
                (made(&kept), kept.len())
            } else {
                continue;
            };
            if n > 0 {
                // What it means now: without the locals taken out.
                want = meaning(&fixed, dialect, &[]).expect("checked to parse");
                out.text = fixed;
                match out.counts.iter_mut().find(|(k, _)| *k == kind.name) {
                    Some((_, c)) => *c += n,
                    None => out.counts.push((kind.name, n)),
                }
            }
        }
        if out.text == before {
            break;
        }
    }
    out
}

/// `src` (read in `dialect`) without the globals `globals` and the
/// functions `functions` it declares at its top or in a library or a
/// scope (in a `globals` block or outside): what the project finds unused
/// (`unused-global`, `unused-function`). A global goes only alone on its
/// line and when its value does at most `@effect read`; a function, its
/// lines from `function` to `endfunction`. The text, and how many of each
/// went; code that doesn't parse is left as it is.
pub fn remove(src: &str, dialect: Dialect, globals: &std::collections::HashSet<String>, functions: &std::collections::HashSet<String>) -> (String, usize, usize) {
    use crate::ast::TopLevel;
    use crate::effect::{Code, Scope, expr_effect, game};
    let Ok(program) = crate::parse_with(src, dialect) else { return (src.to_string(), 0, 0) };
    let text = Text::new(src);
    let lexed = tokenize_lossy(src, dialect.spec());
    let toks: Vec<&Token> = lexed.tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Eof)).collect();
    let game = game();
    let world = Code::new(&program, Some(src), &*game);
    let scope = Scope::default();
    let line_chars = |from: usize, to: usize| -> Vec<usize> { (text.at(from, 1)..text.at(to + 1, 1)).collect() };
    let (mut chars, mut ng, mut nf) = (Vec::new(), 0, 0);
    // The top's items and those of its libraries and scopes.
    fn flat<'a>(items: &'a [TopLevel], out: &mut Vec<&'a TopLevel>) {
        for i in items {
            match i {
                TopLevel::Library(l) => flat(&l.items, out),
                _ => out.push(i),
            }
        }
    }
    let mut items = Vec::new();
    flat(&program.items, &mut items);
    let mut global = |g: &crate::ast::GlobalDecl, chars: &mut Vec<usize>| {
        // Not on a line of `globals` or `endglobals`.
        let alone = !toks.iter().any(|t| t.line == g.line && matches!(t.kind, TokenKind::Keyword(Kw::Globals | Kw::EndGlobals)));
        let one = items.iter().filter_map(|i| match i {
            TopLevel::Globals(gs) => Some(gs.iter().filter(|x| x.line == g.line).count()),
            TopLevel::Global(x) => Some(usize::from(x.line == g.line)),
            _ => None,
        }).sum::<usize>() == 1;
        let quiet = g.initializer.as_ref().is_none_or(|e| expr_effect(e, &scope, &world).droppable());
        if globals.contains(&g.name) && alone && one && quiet {
            chars.extend(line_chars(g.line, g.line));
            ng += 1;
        }
    };
    for item in items.iter().copied() {
        match item {
            TopLevel::Globals(gs) => gs.iter().for_each(|g| global(g, &mut chars)),
            TopLevel::Global(g) => global(g, &mut chars),
            TopLevel::Function(f) if functions.contains(&f.sig.name) => {
                let first = toks.partition_point(|t| t.line < f.sig.line);
                let Some(end) = toks[first..].iter().find(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))).map(|t| t.line) else { continue };
                // Nothing else on its first and last lines.
                let shares = |l: usize| toks.iter().any(|t| t.line == l && (t.line < f.sig.line || t.line > end));
                if shares(f.sig.line) || shares(end) || toks[..first].last().is_some_and(|t| t.line == f.sig.line) || toks.get(toks.partition_point(|t| t.line <= end)).is_some_and(|t| t.line == end) {
                    continue;
                }
                chars.extend(line_chars(f.sig.line, end));
                nf += 1;
            }
            _ => {}
        }
    }
    if chars.is_empty() {
        return (src.to_string(), 0, 0);
    }
    let out = apply_edits(src, &text.deletions(chars));
    if crate::parse_with(&out, dialect).is_err() {
        return (src.to_string(), 0, 0);
    }
    (out, ng, nf)
}

/// Where a declaration of `src`'s top is (`code_move`, the editor's Move
/// to File): a block (a function, native, struct, interface, module,
/// library or scope, type, function interface), from its comment lines
/// right above it to its last line; a global, its line.
#[derive(Debug, Clone, PartialEq)]
pub struct Extent {
    /// Its name.
    pub name: String,
    /// Lines from 1, both in.
    pub first: usize,
    pub last: usize,
    /// A block (put at a file's end), else a global (put into a globals block).
    pub block: bool,
}

/// Every declaration of `src`'s top that moves ([`Extent`]), in order: or
/// why `src` can't say (it doesn't parse). One sharing a line with other
/// code is left out (`top_extent` says so).
pub fn tops(src: &str, dialect: Dialect) -> Result<Vec<Result<Extent, String>>, String> {
    use crate::ast::TopLevel;
    let program = crate::parse_with(src, dialect).map_err(|e| format!("the file doesn't parse ({}:{}): {}", e.line, e.col, e.message))?;
    let lexed = tokenize_lossy(src, dialect.spec());
    let toks: Vec<&Token> = lexed.tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Eof)).collect();
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    // A block's lines, its comments above it with it, when no other code shares them.
    let block = |name: &str, first: usize, last: usize| -> Result<Extent, String> {
        let at = toks.partition_point(|t| t.line < first);
        let before_on_first = toks[..at].last().is_some_and(|t| t.line == first);
        // A block of lines ends with its end keyword: anything after it on that line is other code.
        let end = toks.partition_point(|t| t.line <= last);
        let after_on_last = last > first
            && !end.checked_sub(1).and_then(|i| toks.get(i)).is_some_and(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction | Kw::EndStruct | Kw::EndInterface | Kw::EndModule | Kw::EndLibrary | Kw::EndScope)));
        if before_on_first || after_on_last {
            return Err(format!("'{name}' shares a line with other code"));
        }
        let mut top = first;
        while top > 1 && lines.get(top - 2).is_some_and(|l| l.trim_start().starts_with("//") && !l.trim_start().starts_with("//!")) {
            top -= 1;
        }
        Ok(Extent { name: name.to_string(), first: top, last, block: true })
    };
    let end_of_function = |first: usize| toks[toks.partition_point(|t| t.line < first)..].iter().find(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))).map(|t| t.line);
    let mut out = Vec::new();
    for item in &program.items {
        match item {
            TopLevel::Function(f) => match end_of_function(f.sig.line) {
                Some(end) => out.push(block(&f.sig.name, f.sig.line, end)),
                None => out.push(Err(format!("'{}' has no endfunction", f.sig.name))),
            },
            TopLevel::Native(f) | TopLevel::FunctionInterface(f) => out.push(block(&f.name, f.line, f.line)),
            TopLevel::Struct(st) => out.push(block(&st.name, st.line, st.end_line)),
            TopLevel::Interface(t) | TopLevel::Module(t) => out.push(block(&t.name, t.line, t.end_line)),
            TopLevel::Library(l) => out.push(block(&l.name, l.line, l.end_line)),
            TopLevel::TypeDef { name, line, .. } => out.push(block(name, *line, *line)),
            TopLevel::Globals(gs) => {
                for g in gs {
                    out.push(if gs.iter().filter(|x| x.line == g.line).count() > 1 {
                        Err(format!("'{}' shares its line with another global", g.name))
                    } else {
                        Ok(Extent { name: g.name.clone(), first: g.line, last: g.line, block: false })
                    });
                }
            }
            TopLevel::Global(g) => out.push(Ok(Extent { name: g.name.clone(), first: g.line, last: g.line, block: false })),
            _ => {}
        }
    }
    Ok(out)
}

/// The name an error of [`tops`] is about.
fn named(e: &str) -> Option<&str> {
    e.strip_prefix('\'')?.split('\'').next()
}

/// [`Extent`] of `name` at `src`'s top (not in a library or scope: moved
/// out, what sees it would change), alone on its lines; or why not.
pub fn top_extent(src: &str, dialect: Dialect, name: &str) -> Result<Extent, String> {
    for t in tops(src, dialect)? {
        match t {
            Ok(e) if e.name == name => return Ok(e),
            Err(e) if named(&e) == Some(name) => return Err(e),
            _ => {}
        }
    }
    match library_of(src, dialect, name) {
        Some(l) => Err(format!("'{name}' is in {l}: moved out of it, what sees it would change (its private and public names, its requires)")),
        None => Err(format!("nothing named '{name}' is declared at the file's top")),
    }
}

/// The declaration of `src`'s top whose lines hold `line` (from 1): what
/// the editor moves from where the cursor is; or why nothing moves there.
pub fn top_at(src: &str, dialect: Dialect, line: usize) -> Result<Extent, String> {
    let all = tops(src, dialect)?;
    // A library or scope holding the line: its own name's line moves it,
    // a line inside it says why what's in it doesn't.
    for t in &all {
        if let Ok(e) = t
            && (e.first..=e.last).contains(&line)
        {
            let lib = crate::parse_with(src, dialect).ok().and_then(|p| {
                p.items.iter().find_map(|i| match i {
                    crate::ast::TopLevel::Library(l) if l.name == e.name && l.line < line && line < l.end_line => Some(l.name.clone()),
                    _ => None,
                })
            });
            return match lib {
                Some(l) => Err(format!("in {l}: what's in a library or scope stays (moved out, what sees it would change); its first line moves it whole")),
                None => Ok(e.clone()),
            };
        }
    }
    Err("nothing to move here: a function, global, struct, library ... of the file's top".into())
}

/// The library (scope) whose items declare `name`, at any depth.
fn library_of(src: &str, dialect: Dialect, name: &str) -> Option<String> {
    use crate::ast::TopLevel;
    fn find(items: &[TopLevel], name: &str) -> Option<String> {
        for i in items {
            if let TopLevel::Library(l) = i {
                let here = l.items.iter().any(|x| match x {
                    TopLevel::Function(f) => f.sig.name == name,
                    TopLevel::Globals(gs) => gs.iter().any(|g| g.name == name),
                    TopLevel::Global(g) => g.name == name,
                    TopLevel::Struct(s) => s.name == name,
                    _ => false,
                });
                if here {
                    return Some(l.name.clone());
                }
                if let Some(n) = find(&l.items, name) {
                    return Some(n);
                }
            }
        }
        None
    }
    find(&crate::parse_with(src, dialect).ok()?.items, name)
}

/// A fix that can be made alone at some lines (the editor's light bulb):
/// its kind and its edits.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub kind: &'static FixKind,
    pub edits: Vec<Edit>,
}

/// The fixes `on` says are on that change lines `from..=to` of `src`
/// (from 1): one action a fix, its places there proved as `fix` proves
/// them (the file with them made means the same: all together, else one
/// by one, those that keep it). In `FIXES`' order.
pub fn actions(src: &str, dialect: Dialect, on: impl Fn(&FixKind) -> bool, from: usize, to: usize) -> Vec<Action> {
    actions_with(src, dialect, on, from, to, &[])
}

/// [`actions`], knowing the wrappers of the project and the game ([`fix_with`]).
pub fn actions_with(src: &str, dialect: Dialect, on: impl Fn(&FixKind) -> bool, from: usize, to: usize, outside: &[Wrapper]) -> Vec<Action> {
    let mut out = Vec::new();
    let text = Text::new(src);
    // Read only when some place is there: most lines have none.
    let mut want: Option<Option<String>> = None;
    let mut old = None;
    let mut said: Option<Vec<String>> = None;
    let read = Read::new(src, dialect, Some((from, to)), outside);
    for kind in FIXES {
        if (!kind.strict && dialect == Dialect::Strict) || !on(kind) {
            continue;
        }
        let all = places_in(kind.name, src, &text, dialect, &read);
        let here: Vec<&Place> = all
            .iter()
            .filter(|p| p.chars.iter().chain(p.repl.iter().map(|(a, _, _)| a)).any(|&i| (from..=to).contains(&text.pos(i).0)))
            .collect();
        if here.is_empty() {
            continue;
        }
        let Some(want) = want.get_or_insert_with(|| meaning(src, dialect, &[])).clone() else { return out };
        if here.iter().any(|p| !p.gone.is_empty() || p.inv.is_some() || p.chain.is_some() || p.call.is_some()) && old.is_none() {
            old = tree(src, dialect);
        }
        let said = said.get_or_insert_with(|| crate::lexer::Lexer::comments(src, dialect));
        let proved = |chosen: &[&Place]| {
            let fixed = apply_edits(src, &edits(&text, chosen));
            crate::lexer::Lexer::comments(&fixed, dialect) == *said && keeps(&fixed, dialect, old.as_ref(), &want, chosen)
        };
        let kept = if proved(&here) {
            here
        } else {
            let mut kept: Vec<&Place> = Vec::new();
            for p in here.into_iter().take(ONE_BY_ONE) {
                kept.push(p);
                if !proved(&kept) {
                    kept.pop();
                }
            }
            kept
        };
        if !kept.is_empty() {
            out.push(Action { kind, edits: edits(&text, &kept) });
        }
    }
    out
}

/// Whether `fixed` means what the program did (`want`, its meaning
/// before), but for what the places `chosen` take out or turn round of its
/// tree `old`.
fn keeps(fixed: &str, dialect: Dialect, old: Option<&parser_rs::Node>, want: &str, chosen: &[&Place]) -> bool {
    let gone: Vec<usize> = chosen.iter().flat_map(|p| p.gone.iter().copied()).collect();
    let inv: Vec<(usize, Inv)> = chosen.iter().filter_map(|p| p.inv).collect();
    let chains: Vec<&(usize, Vec<(bool, Inv)>)> = chosen.iter().filter_map(|p| p.chain.as_ref()).collect();
    let calls: Vec<(Site, &Wrapper)> = chosen.iter().filter_map(|p| p.call.as_ref().map(|(i, o, _)| (*i, &**o))).collect();
    let names: std::collections::HashSet<String> = chosen.iter().find_map(|p| p.call.as_ref().map(|(_, _, n)| (**n).clone())).unwrap_or_default();
    let called: Vec<usize> = chosen.iter().flat_map(|p| p.calls.iter().copied()).collect();
    let as_calls = old.filter(|_| !called.is_empty()).map(|t| called_alone(t, &called));
    let old = as_calls.as_ref().or(old);
    let want = match old {
        Some(t) if !called.is_empty() => render_inv(t, &gone, &inv),
        Some(t) if !chains.is_empty() || !calls.is_empty() => render_inv(&wrapped(&chained(t, &chains), &calls, &names), &gone, &inv),
        Some(t) if !gone.is_empty() || !inv.is_empty() => render_inv(t, &gone, &inv),
        _ => want.to_string(),
    };
    meaning(fixed, dialect, &[]).as_ref() == Some(&want)
}

/// The edits making the places `chosen`, in order.
fn edits(text: &Text, chosen: &[&Place]) -> Vec<Edit> {
    let mut edits = text.deletions(chosen.iter().flat_map(|p| p.chars.iter().copied()).collect());
    for p in chosen {
        for (from, to, t) in &p.repl {
            let (sl, sc) = text.pos(*from);
            let (el, ec) = text.pos(*to);
            edits.push(Edit { span: Span::new(sl, sc, el, ec), text: t.clone() });
        }
    }
    edits.sort_by_key(|e| (e.span.start_line, e.span.start_col, e.span.end_line, e.span.end_col));
    edits
}

/// A place a fix changes: the characters it deletes, and the line of a
/// local it takes out of the program (`unused-local`'s).
#[derive(Default)]
struct Place {
    chars: Vec<usize>,
    gone: Vec<usize>,
    /// Lines of an unused local (its declaration, its sets) whose value,
    /// a call, stays as a statement.
    calls: Vec<usize>,
    /// Characters `from..to` replaced by a text (an operator turned
    /// round, `not (` and `)` put around a condition).
    repl: Vec<(usize, usize, String)>,
    /// An `if`'s line and how its condition is turned round
    /// (`empty-then`'s).
    inv: Option<(usize, Inv)>,
    /// A function's line and its guards (`condition-chain`'s): what each
    /// returns and, of one returning false, how its condition is turned
    /// round; its body one `return` of them.
    chain: Option<(usize, Vec<(bool, Inv)>)>,
    /// A [`Wrapper`]'s call: where it is, made what it passes on
    /// (`wrapper-call`'s).
    call: Option<(Site, std::sync::Arc<Wrapper>, std::sync::Arc<std::collections::HashSet<String>>)>,
}

impl From<Vec<usize>> for Place {
    fn from(chars: Vec<usize>) -> Self {
        Place { chars, ..Place::default() }
    }
}

/// `tree` with the locals and sets on `lines` as `unused-local` writes
/// them: their value, a call, alone.
fn called_alone(tree: &parser_rs::Node, lines: &[usize]) -> parser_rs::Node {
    let mut t = tree.clone();
    fn go(n: &mut parser_rs::Node, lines: &[usize]) {
        let here = line_of(&n.label).is_some_and(|l| lines.contains(&l));
        let value = match n.children.last() {
            Some(c) if here && n.label.starts_with("Local ") => Some(c.clone()),
            Some(c) if here && n.label.starts_with("Set ") => c.children.first().cloned(),
            _ => None,
        };
        match value {
            Some(v) => *n = v,
            None => n.children.iter_mut().for_each(|c| go(c, lines)),
        }
    }
    go(&mut t, lines);
    t
}

/// The line a statement's node is of.
fn line_of(l: &str) -> Option<usize> {
    l.rsplit_once(" (line ")?.1.strip_suffix(')')?.parse().ok()
}

/// How `empty-then` turns a condition round.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Inv {
    /// Its operator the other (`==` `!=`, `<` `>=`, `>` `<=`).
    Flip,
    /// Its `not` taken off.
    Unnot,
    /// `not (` and `)` put around it.
    Wrap,
}

/// What a program means: its tree, without lines (a removed line moves
/// those below it), empty `else`s and the locals and sets on lines
/// `gone`. `None` when it doesn't parse.
fn meaning(src: &str, dialect: Dialect, gone: &[usize]) -> Option<String> {
    tree(src, dialect).map(|t| render(&t, gone))
}

fn tree(src: &str, dialect: Dialect) -> Option<parser_rs::Node> {
    let program = crate::parse_with(src, dialect).ok()?;
    Some(crate::printer::build_tree(&program))
}

fn render(tree: &parser_rs::Node, gone: &[usize]) -> String {
    render_inv(tree, gone, &[])
}

/// [`render`], with the `if`s at `inv`'s lines turned round as
/// `empty-then` makes them: the condition's operator the other, its `not`
/// off or one put on, and the else its body.
fn render_inv(tree: &parser_rs::Node, gone: &[usize], inv: &[(usize, Inv)]) -> String {
    fn label(l: &str) -> &str {
        match l.find(" (line") {
            Some(at) if l.ends_with(')') => &l[..at],
            _ => l,
        }
    }
    fn write(node: &parser_rs::Node, depth: usize, gone: &[usize], inv: &[(usize, Inv)], out: &mut String) {
        out.extend(std::iter::repeat_n(' ', depth));
        *out += label(&node.label);
        out.push('\n');
        let taken = |c: &parser_rs::Node| !gone.is_empty() && (c.label.starts_with("Local ") || c.label.starts_with("Set ") || c.label.starts_with("If ")) && line_of(&c.label).is_some_and(|l| gone.contains(&l));
        let turned;
        let node = match line_of(&node.label).and_then(|l| inv.iter().find(|(x, _)| *x == l)) {
            Some((_, how)) if node.label.starts_with("If ") && node.children.len() == 3 => {
                turned = turn(node, *how);
                &turned
            }
            _ => node,
        };
        // `a or (b or c)` and `(a or b) or c` are one: a chain of `or`
        // (of `and`) as one node of its operands, left to right.
        let chain;
        let children = if node.label == "Binary Or" || node.label == "Binary And" {
            fn flat<'a>(n: &'a parser_rs::Node, op: &str, out: &mut Vec<&'a parser_rs::Node>) {
                for c in &n.children {
                    if c.label == op { flat(c, op, out) } else { out.push(c) }
                }
            }
            let mut v = Vec::new();
            flat(node, &node.label, &mut v);
            chain = v.into_iter().cloned().collect::<Vec<_>>();
            &chain
        } else {
            &node.children
        };
        // A `globals` block is its globals, one by one (jass-vm reads them
        // anywhere at the top).
        let spliced;
        let children = if children.iter().any(|c| c.label == "Globals") {
            spliced = children.iter().flat_map(|c| if c.label == "Globals" { c.children.clone() } else { vec![c.clone()] }).collect::<Vec<_>>();
            &spliced
        } else {
            children
        };
        for child in children {
            // An `else` left with nothing (all it had taken) is none.
            if taken(child) || (child.label == "Else" && child.children.iter().all(taken)) {
                continue;
            }
            write(child, depth + 1, gone, inv, out);
        }
    }
    let mut out = String::new();
    write(tree, 0, gone, inv, &mut out);
    out
}

/// An `if`'s node (`If condition`, an empty `Then`, `Else`) as
/// `empty-then` turns it: the condition turned round, the else's body
/// its `Then`.
fn turn(node: &parser_rs::Node, how: Inv) -> parser_rs::Node {
    let mut n = node.clone();
    let cond = &n.children[0].children[0];
    let new = match how {
        Inv::Unnot => cond.children[0].clone(),
        Inv::Flip => {
            let mut c = cond.clone();
            c.label = match cond.label.as_str() {
                "Binary Eq" => "Binary NotEq",
                "Binary NotEq" => "Binary Eq",
                "Binary Lt" => "Binary GtEq",
                "Binary GtEq" => "Binary Lt",
                "Binary Gt" => "Binary LtEq",
                "Binary LtEq" => "Binary Gt",
                other => other,
            }
            .to_string();
            c
        }
        Inv::Wrap => parser_rs::Node::with_children("Unary Not", vec![cond.clone()]),
    };
    n.children[0].children[0] = new;
    let body = n.children.pop().expect("an else").children;
    n.children[1].children = body;
    n
}

/// `tree` with the functions at `chains`' lines as `condition-chain`
/// writes them: one `return` of their guards' conditions.
fn chained(tree: &parser_rs::Node, chains: &[&(usize, Vec<(bool, Inv)>)]) -> parser_rs::Node {
    let mut t = tree.clone();
    fn go(n: &mut parser_rs::Node, chains: &[&(usize, Vec<(bool, Inv)>)]) {
        if n.label.starts_with("Function ")
            && let Some((_, guards)) = line_of(&n.label).and_then(|l| chains.iter().find(|(x, _)| *x == l))
            && n.children.len() == guards.len() + 1
        {
            let ret = n.children.last().expect("a return").clone();
            let mut acc = ret.children[0].clone();
            for (i, (returns, how)) in guards.iter().enumerate().rev() {
                let cond = n.children[i].children[0].children[0].clone();
                acc = if *returns {
                    if acc.label == "Bool false" { cond } else { parser_rs::Node::with_children("Binary Or", vec![cond, acc]) }
                } else {
                    let t = turn_cond(&cond, *how);
                    if acc.label == "Bool true" { t } else { parser_rs::Node::with_children("Binary And", vec![t, acc]) }
                };
            }
            n.children = vec![parser_rs::Node::with_children(&ret.label, vec![acc])];
            return;
        }
        for c in &mut n.children {
            go(c, chains);
        }
    }
    go(&mut t, chains);
    t
}

/// A function that only passes its parameters on (`wrapper-call`'s): its
/// body one `call`, or one `return`, of one function given its
/// parameters, literals and globals as they are (Blizzard.j's
/// `SetDestructableInvulnerableBJ`, `call SetDestructableInvulnerable(d,
/// flag)`; `UnitDamageTargetBJ`, its constants put in), of one of them
/// alone (`GetLastCreatedUnit`, `return bj_lastCreatedUnit`), or of
/// operators of its parameters (`GetBooleanAnd`, `return valueA and
/// valueB`). What computes more (`SinBJ`, a project's helper) is a
/// function of its own. Found by its body: [`wrapper_of`].
#[derive(Debug, Clone)]
pub struct Wrapper(std::sync::Arc<Body>);

impl std::ops::Deref for Wrapper {
    type Target = Body;
    fn deref(&self) -> &Body {
        &self.0
    }
}

/// A [`Wrapper`]'s function: shared, the project's every file given them.
#[derive(Debug)]
pub struct Body {
    pub name: String,
    sig: crate::ast::FunctionSig,
    /// Its value (a `call`'s: the call as a value).
    expr: crate::ast::Expr,
    /// Its value's text around its parameters' uses, as written:
    /// `pieces[0] u0 pieces[1] u1 … pieces[n]`.
    pieces: Vec<String>,
    /// Each use's parameter, as written (the order they're evaluated).
    order: Vec<usize>,
    /// Its value's tree, the parameters `Var <name>`.
    tree: parser_rs::Node,
}

/// What a use of a parameter is in: a call's argument, an operand next to
/// another (a `real` parameter given an integer converts it the same
/// there when the other is real), else something else.
enum Around<'a> {
    Argument,
    Beside(&'a crate::ast::Expr),
    Other,
}

impl Body {
    /// The uses of its parameters, as written: each one's parameter,
    /// what it's in, and whether it's perhaps not evaluated (`and`/`or`'s
    /// right).
    fn uses(&self) -> Vec<(usize, Around<'_>, bool)> {
        use crate::ast::{BinOp, Expr, ExprKind};
        fn go<'a>(e: &'a Expr, around: Around<'a>, maybe: bool, params: &[crate::ast::Param], out: &mut Vec<(usize, Around<'a>, bool)>) {
            match &e.kind {
                ExprKind::Var(v) => {
                    if let Some(i) = params.iter().position(|p| &p.name == v) {
                        out.push((i, around, maybe));
                    }
                }
                ExprKind::ArrayAccess(_, i) => go(i, Around::Other, maybe, params, out),
                ExprKind::Call(_, args) => args.iter().for_each(|a| go(a, Around::Argument, maybe, params, out)),
                ExprKind::Unary(_, x) => go(x, Around::Other, maybe, params, out),
                ExprKind::Binary(a, BinOp::And | BinOp::Or, b) => {
                    go(a, Around::Other, maybe, params, out);
                    go(b, Around::Other, true, params, out);
                }
                ExprKind::Binary(a, _, b) => {
                    go(a, Around::Beside(b), maybe, params, out);
                    go(b, Around::Beside(a), maybe, params, out);
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        go(&self.expr, Around::Other, false, &self.sig.params, &mut out);
        out
    }

    /// The names its value reads or calls but its parameters'.
    fn names(&self) -> (Vec<&str>, Vec<&str>) {
        use crate::ast::ExprKind;
        let (mut vars, mut calls) = (Vec::new(), Vec::new());
        crate::walk::exprs(&self.expr, false, &mut |e, _| {
            match &e.kind {
                ExprKind::Var(v) | ExprKind::ArrayAccess(v, _) if !self.sig.params.iter().any(|p| &p.name == v) => vars.push(v.as_str()),
                ExprKind::Call(n, _) | ExprKind::FuncRef(n) => calls.push(n.as_str()),
                _ => {}
            }
            true
        });
        (vars, calls)
    }

    /// Whether it or its value names one of `names` (what another fix
    /// takes away: its text, put where it's called, would name it).
    pub fn mentions(&self, names: &std::collections::HashSet<String>) -> bool {
        let (vars, calls) = self.names();
        names.contains(&self.name) || vars.iter().chain(&calls).any(|n| names.contains(*n))
    }

    /// Whether its value is a call (it can stand as a `call`).
    fn calls(&self) -> bool {
        matches!(self.expr.kind, crate::ast::ExprKind::Call(..))
    }
}

/// `f` (of a file whose text is `src`) as a [`Wrapper`], if it's one.
pub fn wrapper_of(f: &crate::ast::FunctionDecl, src: &str) -> Option<Wrapper> {
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    wrapper_in(f, &lines)
}

/// `span`'s text of a file's `lines`.
fn span_text(lines: &[&str], s: Span) -> String {
    let mut out = String::new();
    for l in s.start_line..=s.end_line {
        let line: Vec<char> = lines.get(l - 1).map(|x| x.chars().collect()).unwrap_or_default();
        let from = if l == s.start_line { s.start_col - 1 } else { 0 };
        let to = if l == s.end_line { (s.end_col - 1).min(line.len()) } else { line.len() };
        out.extend(&line[from.min(to)..to]);
        if l != s.end_line {
            out.push('\n');
        }
    }
    out
}

/// [`wrapper_of`], the file's text as its lines.
fn wrapper_in(f: &crate::ast::FunctionDecl, lines: &[&str]) -> Option<Wrapper> {
    use crate::ast::{Expr, ExprKind, Stmt};
    let expr = match (f.body.as_slice(), &f.sig.returns) {
        ([Stmt::Return { value: Some(e), .. }], Some(_)) => e.clone(),
        ([Stmt::Call { name, args, line, .. }], None) => {
            // The call's text on its line: its name to its `)`.
            let text: String = lines.get(line - 1)?.to_string();
            let lexed = tokenize_lossy(&text, Dialect::JassVm.spec());
            let toks: Vec<&Token> = lexed.tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Eof)).collect();
            let at = toks.iter().position(|t| matches!(&t.kind, TokenKind::Ident(x) if x == name))?;
            let close = closing(&toks, at + 1)?;
            Expr { kind: ExprKind::Call(name.clone(), args.clone()), span: Span::new(*line, toks[at].col, *line, toks[close].end_col) }
        }
        _ => return None,
    };
    // Passed on as it is: one call of parameters, literals and globals
    // (not of itself), one of them alone, or operators of parameters.
    let params: Vec<&str> = f.sig.params.iter().map(|p| p.name.as_str()).collect();
    let leaf = |e: &Expr| match &e.kind {
        ExprKind::IntLiteral(_) | ExprKind::RealLiteral(_) | ExprKind::StringLiteral(_) | ExprKind::BoolLiteral(_) | ExprKind::Null | ExprKind::Var(_) | ExprKind::FuncRef(_) => true,
        ExprKind::Unary(_, x) => matches!(x.kind, ExprKind::IntLiteral(_) | ExprKind::RealLiteral(_)),
        _ => false,
    };
    fn operators(e: &Expr, params: &[&str]) -> bool {
        match &e.kind {
            ExprKind::Var(v) => params.contains(&v.as_str()),
            ExprKind::Unary(_, x) => operators(x, params),
            ExprKind::Binary(a, _, b) => operators(a, params) && operators(b, params),
            _ => false,
        }
    }
    let on = match &expr.kind {
        ExprKind::Call(n, args) => n != &f.sig.name && args.iter().all(leaf),
        _ => leaf(&expr) || operators(&expr, &params),
    };
    if !on || f.sig.params.iter().any(|p| f.sig.params.iter().filter(|q| q.name == p.name).count() > 1) {
        return None;
    }
    let mut w = Body { name: f.sig.name.clone(), sig: f.sig.clone(), expr, pieces: Vec::new(), order: Vec::new(), tree: parser_rs::Node::leaf("") };
    // The text around its parameters' uses (lines of the definition's file).
    let mut spans = Vec::new();
    crate::walk::exprs(&w.expr, false, &mut |e, _| {
        if let ExprKind::Var(v) = &e.kind
            && let Some(i) = w.sig.params.iter().position(|p| &p.name == v)
        {
            spans.push((i, e.span));
        }
        true
    });
    spans.sort_by_key(|(_, s)| (s.start_line, s.start_col));
    let e = w.expr.span;
    let mut from = (e.start_line, e.start_col);
    for (i, s) in &spans {
        w.pieces.push(span_text(lines, Span::new(from.0, from.1, s.start_line, s.start_col)));
        w.order.push(*i);
        from = (s.end_line, s.end_col);
    }
    w.pieces.push(span_text(lines, Span::new(from.0, from.1, e.end_line, e.end_col)));
    // Its tree: of a function returning it alone.
    let whole = span_text(lines, e);
    let probe = format!("function F takes nothing returns nothing\nreturn {}\nendfunction\n", whole.replace('\n', " "));
    let program = crate::parse_with(&probe, Dialect::JassVm).ok()?;
    w.tree = crate::printer::build_tree(&program).children.first()?.children.first()?.children.first()?.clone();
    Some(Wrapper(std::sync::Arc::new(w)))
}

/// The [`Wrapper`]s of a file's functions others can call by their names:
/// its own, and its libraries' but those private or reading what's private
/// there.
pub fn wrappers_of(items: &[crate::ast::TopLevel], src: &str) -> Vec<Wrapper> {
    use crate::ast::{Access, TopLevel};
    fn go(items: &[TopLevel], src: &[&str], hidden: &std::collections::HashSet<String>, out: &mut Vec<Wrapper>) {
        for item in items {
            match item {
                TopLevel::Function(f) if f.sig.modifiers.access != Access::Private => {
                    if let Some(w) = wrapper_in(f, src) {
                        let (vars, calls) = w.names();
                        if !vars.iter().chain(&calls).any(|n| hidden.contains(*n)) {
                            out.push(w);
                        }
                    }
                }
                TopLevel::Library(l) => {
                    let mut hidden = hidden.clone();
                    for i in &l.items {
                        match i {
                            TopLevel::Function(f) if f.sig.modifiers.access != Access::Default => {
                                hidden.insert(f.sig.name.clone());
                            }
                            TopLevel::Globals(gs) => hidden.extend(gs.iter().filter(|g| g.modifiers.access != Access::Default).map(|g| g.name.clone())),
                            TopLevel::Global(g) if g.modifiers.access != Access::Default => {
                                hidden.insert(g.name.clone());
                            }
                            _ => {}
                        }
                    }
                    go(&l.items, src, &hidden, out);
                }
                _ => {}
            }
        }
    }
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    let mut out = Vec::new();
    go(items, &lines, &std::collections::HashSet::new(), &mut out);
    out
}

/// The `)` closing the `(` at `toks[open]`.
fn closing(toks: &[&Token], open: usize) -> Option<usize> {
    if !matches!(toks.get(open)?.kind, TokenKind::Punct(Punct::LParen)) {
        return None;
    }
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match t.kind {
            TokenKind::Punct(Punct::LParen) => depth += 1,
            TokenKind::Punct(Punct::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The calls `wrapper-call` writes as what their functions pass on in
/// `src` (`outside` the project's and the game's wrappers): each one's
/// span and the function called (its lint warnings: the fix's places, not
/// yet proved).
pub fn wrapper_calls(src: &str, dialect: Dialect, outside: &[Wrapper]) -> Vec<(Span, String)> {
    let text = Text::new(src);
    let read = Read::new(src, dialect, None, outside);
    places_in("wrapper-call", src, &text, dialect, &read)
        .into_iter()
        .filter_map(|p| {
            let (from, to) = (p.repl.first()?.0, p.repl.last()?.1);
            let ((sl, sc), (el, ec)) = (text.pos(from), text.pos(to));
            Some((Span::new(sl, sc, el, ec), p.call?.1.name.clone()))
        })
        .collect()
}

/// A number that's the same for the same `wrappers` in any order: what
/// [`wrapper_calls`] finds with them is the same too.
pub fn wrappers_key(wrappers: &[Wrapper]) -> u64 {
    use std::hash::{Hash, Hasher};
    wrappers.iter().fold(0u64, |sum, w| {
        let mut h = std::hash::DefaultHasher::new();
        let params: Vec<(&str, &str)> = w.sig.params.iter().map(|p| (p.name.as_str(), p.type_name.as_str())).collect();
        (&w.name, params, &w.sig.returns, &w.pieces, &w.order).hash(&mut h);
        sum.wrapping_add(h.finish())
    })
}

/// Where a call `wrapper-call` makes is: an expression's call, by its
/// place among the calls of the wrappers' names (as written: the tree's
/// order), or a `call`, by its line.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Site {
    Expr(usize),
    Stmt(usize),
}

/// `tree` with the calls at `calls` made what their wrapper passes on,
/// its parameters the arguments.
fn wrapped(tree: &parser_rs::Node, calls: &[(Site, &Wrapper)], names: &std::collections::HashSet<String>) -> parser_rs::Node {
    fn put(n: &parser_rs::Node, params: &[crate::ast::Param], args: &[parser_rs::Node]) -> parser_rs::Node {
        if let Some(name) = n.label.strip_prefix("Var ")
            && let Some(i) = params.iter().position(|p| p.name == name)
        {
            return args[i].clone();
        }
        let mut m = n.clone();
        m.children = n.children.iter().map(|c| put(c, params, args)).collect();
        m
    }
    fn go(n: &mut parser_rs::Node, calls: &[(Site, &Wrapper)], names: &std::collections::HashSet<String>, at: &mut usize) {
        let call = n.label.strip_prefix("Call ").map(|x| match x.rsplit_once(" (line ") {
            Some((name, line)) => (name.to_string(), line.strip_suffix(')').and_then(|l| l.parse::<usize>().ok())),
            None => (x.to_string(), None),
        });
        // Its arguments first: a call in one is a later place.
        let site = match &call {
            Some((name, None)) if names.contains(name) => {
                *at += 1;
                Some(Site::Expr(*at - 1))
            }
            Some((_, Some(line))) => Some(Site::Stmt(*line)),
            _ => None,
        };
        for c in &mut n.children {
            go(c, calls, names, at);
        }
        if let Some(site) = site
            && let Some((_, w)) = calls.iter().find(|(s, _)| *s == site)
            && n.children.len() == w.sig.params.len()
        {
            let mut m = put(&w.tree, &w.sig.params, &n.children);
            if let Site::Stmt(line) = site {
                m.label = format!("{} (line {line})", m.label);
                m.kind = n.kind;
                m.span = n.span;
            }
            *n = m;
        }
    }
    let mut t = tree.clone();
    go(&mut t, calls, names, &mut 0);
    t
}

/// What a wrapper's value does, in the order it's done: its parameters'
/// uses (each its parameter's argument's effect where the call is) and
/// the rest's own (a call's, a global's read, a division's).
fn steps(e: &crate::ast::Expr, w: &Wrapper, scope: &crate::effect::Scope, world: &dyn crate::effect::World, out: &mut Vec<(Option<usize>, crate::effect::Effect)>) {
    use crate::ast::{BinOp, ExprKind};
    use crate::effect::{Effect, expr_effect};
    match &e.kind {
        ExprKind::Var(v) => match w.sig.params.iter().position(|p| &p.name == v) {
            Some(i) => out.push((Some(i), Effect::Pure)),
            None => out.push((None, expr_effect(e, scope, world))),
        },
        ExprKind::ArrayAccess(_, i) => {
            steps(i, w, scope, world, out);
            out.push((None, expr_effect(e, scope, world)));
        }
        ExprKind::Call(n, args) => {
            args.iter().for_each(|a| steps(a, w, scope, world, out));
            out.push((None, world.effect(n).unwrap_or(Effect::Write)));
        }
        ExprKind::Unary(_, x) => steps(x, w, scope, world, out),
        ExprKind::Binary(a, op, b) => {
            steps(a, w, scope, world, out);
            steps(b, w, scope, world, out);
            if matches!(op, BinOp::Div | BinOp::Mod) && !crate::effect::nonzero(b) {
                out.push((None, Effect::Stop));
            }
        }
        _ => {}
    }
}

/// `wrapper-call`'s places: each call of a [`Wrapper`] (the file's own,
/// else one of `outside`: what the project and the game declare) written
/// as what it passes on, its parameters the arguments, when that does what
/// the call did: an argument it uses no more than once unless it's a
/// literal or a local; one it doesn't use, or may not evaluate
/// (`and`/`or`), doing at most `@effect read`; none moved past what it
/// must keep its order with (one changing the game and another reading or
/// changing it, the wrapper's own calls and reads too, which the call made
/// after them all); a `real` parameter given what's known to be real, or
/// used only where an integer converts the same (a call's argument, an
/// operand next to a real); a `real` value known to be real; at a `call`,
/// a call; none of its names a local there; in strict JASS, no function of
/// the file below the caller called. Written `(t0 (a0) t1 (a1) … tn)` when
/// each argument is used once, in order (the name, its brackets and its
/// commas replaced: a call in an argument another place), else as a whole
/// (one in it made next time); the parentheses are
/// `redundant-parentheses`'.
fn wrapper_places(src: &str, toks: &[&Token], text: &Text, program: &crate::ast::Program, read: &Read, dialect: Dialect) -> Vec<Place> {
    use crate::ast::{Expr, ExprKind, Stmt, TopLevel};
    use crate::effect::{Code, Effect, expr_effect, game};
    let mut fs = Vec::new();
    collect_functions(&program.items, &mut fs);
    // The file's own first: a name declared in it is its.
    let mut known: HashMap<String, std::sync::Arc<Wrapper>> = HashMap::new();
    let own: std::collections::HashSet<&str> = fs.iter().map(|f| f.sig.name.as_str()).collect();
    for w in read.outside.iter().filter(|w| !own.contains(w.name.as_str())) {
        known.insert(w.name.clone(), std::sync::Arc::new(w.clone()));
    }
    for w in wrappers_of(&program.items, src) {
        known.insert(w.name.clone(), std::sync::Arc::new(w));
    }
    if known.is_empty() {
        return Vec::new();
    }
    let lines: HashMap<&str, usize> = fs.iter().map(|f| (f.sig.name.as_str(), f.sig.line)).collect();
    let game = game();
    let world = Code::new(program, Some(src), &*game);
    let (types, returns) = file_types(program);
    // Every call of their names in expressions, as written, and whether
    // it's one to make; and the `call`s to make.
    let mut found: Vec<(&Expr, bool)> = Vec::new();
    let mut stmts_found: Vec<&Stmt> = Vec::new();
    fn calls<'a>(e: &'a Expr, known: &HashMap<String, std::sync::Arc<Wrapper>>, out: &mut Vec<&'a Expr>) {
        crate::walk::exprs(e, false, &mut |x, _| {
            if let ExprKind::Call(n, _) = &x.kind
                && known.contains_key(n)
            {
                out.push(x);
            }
            true
        });
    }
    // Globals' values: places to count, not to make.
    fn globals<'a>(items: &'a [TopLevel], known: &HashMap<String, std::sync::Arc<Wrapper>>, out: &mut Vec<&'a Expr>) {
        for item in items {
            match item {
                TopLevel::Globals(g) => g.iter().filter_map(|d| d.initializer.as_ref()).for_each(|e| calls(e, known, out)),
                TopLevel::Global(d) => d.initializer.iter().for_each(|e| calls(e, known, out)),
                TopLevel::Library(l) => globals(&l.items, known, out),
                _ => {}
            }
        }
    }
    let mut counted = Vec::new();
    globals(&program.items, &known, &mut counted);
    found.extend(counted.into_iter().map(|e| (e, false)));
    fn locals(body: &[Stmt], scope: &mut crate::effect::Scope) {
        for st in body {
            match st {
                Stmt::Local { name, initializer, is_array, .. } => {
                    scope.own.insert(name.clone());
                    if initializer.is_some() || *is_array {
                        scope.set.insert(name.clone());
                    }
                }
                Stmt::If { branches, else_branch, .. } => {
                    branches.iter().for_each(|(_, b)| locals(b, scope));
                    else_branch.iter().for_each(|b| locals(b, scope));
                }
                Stmt::Loop { body, .. } => locals(body, scope),
                _ => {}
            }
        }
    }
    fn call_stmts<'a>(body: &'a [Stmt], known: &HashMap<String, std::sync::Arc<Wrapper>>, out: &mut Vec<&'a Stmt>) {
        for st in body {
            match st {
                Stmt::Call { name, .. } if known.contains_key(name) => out.push(st),
                Stmt::If { branches, else_branch, .. } => {
                    branches.iter().for_each(|(_, b)| call_stmts(b, known, out));
                    else_branch.iter().for_each(|b| call_stmts(b, known, out));
                }
                Stmt::Loop { body, .. } => call_stmts(body, known, out),
                Stmt::Debug { stmt, .. } => call_stmts(std::slice::from_ref(stmt), known, out),
                _ => {}
            }
        }
    }
    let class = |e: Effect| match e {
        Effect::Pure => 0,
        Effect::Read => 1,
        _ => 2,
    };
    let clash = |a: u8, b: u8| a > 0 && b > 0 && (a == 2 || b == 2);
    for f in &fs {
        let wanted = read.wanted(f, toks);
        let mut scope = crate::effect::Scope::of(f);
        locals(&f.body, &mut scope);
        let mut stmts: Vec<(&Stmt, crate::effect::Scope)> = Vec::new();
        walk(&f.body, &mut crate::effect::Scope::of(f), &mut stmts);
        // Whether a call of `w` with `args` here is one to make.
        let ok = |w: &Wrapper, args: &[Expr], stmt: bool| -> bool {
            if !wanted || args.len() != w.sig.params.len() || (stmt && !w.calls()) || (!stmt && w.sig.returns.is_none()) {
                return false;
            }
            let (vars, called) = w.names();
            if vars.iter().any(|v| scope.own.contains(*v)) {
                return false;
            }
            if dialect == Dialect::Strict && called.iter().any(|n| lines.get(n).is_some_and(|l| *l >= f.sig.line)) {
                return false;
            }
            let effects: Vec<Effect> = args.iter().map(|a| expr_effect(a, &scope, &world)).collect();
            let uses = w.uses();
            for (i, a) in args.iter().enumerate() {
                let n = uses.iter().filter(|(p, _, _)| *p == i).count();
                let leaf = matches!(&a.kind, ExprKind::IntLiteral(_) | ExprKind::RealLiteral(_) | ExprKind::StringLiteral(_) | ExprKind::BoolLiteral(_) | ExprKind::Null | ExprKind::FuncRef(_))
                    || matches!(&a.kind, ExprKind::Var(v) if scope.own.contains(v) && scope.set.contains(v));
                if (n > 1 && !leaf) || (n == 0 && !effects[i].droppable()) {
                    return false;
                }
                if uses.iter().any(|(p, _, maybe)| *p == i && *maybe) && !effects[i].droppable() {
                    return false;
                }
            }
            // Its value's types where the call is.
            let me = crate::ast::FunctionDecl { sig: w.sig.clone(), body: Vec::new() };
            let real = |e: &Expr| expr_type(e, &me, &[], &types, &returns).as_deref() == Some("real");
            for (i, a) in args.iter().enumerate() {
                if w.sig.params[i].type_name == "real" && expr_type(a, f, &stmts, &types, &returns).as_deref() != Some("real") {
                    let converts = uses.iter().filter(|(p, _, _)| *p == i).all(|(_, around, _)| match around {
                        Around::Argument => true,
                        Around::Beside(other) => real(other),
                        Around::Other => false,
                    });
                    if !converts {
                        return false;
                    }
                }
            }
            if w.sig.returns.as_deref() == Some("real") && !real(&w.expr) {
                return false;
            }
            // In the order done: none past what it must keep its order with.
            let mut ws = crate::effect::Scope::default();
            for p in &w.sig.params {
                ws.own.insert(p.name.clone());
                ws.set.insert(p.name.clone());
            }
            let mut done = Vec::new();
            steps(&w.expr, w, &ws, &world, &mut done);
            for (k, (p, e)) in done.iter().enumerate() {
                for (q, _) in &done[k + 1..] {
                    let Some(j) = *q else { continue };
                    let later = class(effects[j]);
                    let moved = match p {
                        // The call's own after every argument: now before this one.
                        None => clash(class(*e), later),
                        // Argument `i` before `j`: the call had them the other way round.
                        Some(i) => *i > j && clash(class(effects[*i]), later),
                    };
                    if moved {
                        return false;
                    }
                }
            }
            true
        };
        let mut roots = Vec::new();
        crate::walk::function(&f.sig.params, &f.body, &mut |e, _| roots.push(e));
        let mut here = Vec::new();
        for root in roots {
            calls(root, &known, &mut here);
        }
        for e in here {
            let ExprKind::Call(n, args) = &e.kind else { continue };
            found.push((e, ok(&known[n], args, false)));
        }
        let mut cs = Vec::new();
        call_stmts(&f.body, &known, &mut cs);
        for st in cs {
            let Stmt::Call { name, args, .. } = st else { continue };
            if ok(&known[name], args, true) {
                stmts_found.push(st);
            }
        }
    }
    found.sort_by_key(|(e, _)| (e.span.start_line, e.span.start_col));
    let names = std::sync::Arc::new(known.keys().cloned().collect::<std::collections::HashSet<String>>());
    let at = |l: usize, c: usize| text.at(l, c);
    // A call's edits: its name to its `)` (`start..end`), its arguments.
    let edits = |w: &Wrapper, start: usize, end: usize, spans: &[(usize, usize)], stmt: bool| -> (Vec<(usize, usize, String)>, bool) {
        let (open, close) = if stmt { ("", "") } else { ("(", ")") };
        let in_order = w.order.iter().copied().eq(0..spans.len());
        if spans.is_empty() {
            return (vec![(start, end, format!("{open}{}{close}", w.pieces[0]))], false);
        }
        if in_order {
            let mut repl = vec![(start, spans[0].0, format!("{open}{}(", w.pieces[0]))];
            for k in 1..spans.len() {
                repl.push((spans[k - 1].1, spans[k].0, format!("){}(", w.pieces[k])));
            }
            repl.push((spans[spans.len() - 1].1, end, format!("){}{close}", w.pieces[spans.len()])));
            return (repl, false);
        }
        let arg = |i: usize| -> String { text.chars[spans[i].0..spans[i].1].iter().collect() };
        let mut s = format!("{open}{}", w.pieces[0]);
        for (k, i) in w.order.iter().enumerate() {
            s += &format!("({}){}", arg(*i), w.pieces[k + 1]);
        }
        s += close;
        (vec![(start, end, s)], true)
    };
    let mut out: Vec<(Place, bool, (usize, usize))> = Vec::new();
    for (i, (e, ok)) in found.iter().enumerate() {
        let ExprKind::Call(n, args) = &e.kind else { continue };
        if !ok {
            continue;
        }
        let w = &known[n];
        let (start, end) = (at(e.span.start_line, e.span.start_col), at(e.span.end_line, e.span.end_col));
        if end == 0 || text.chars.get(end - 1) != Some(&')') {
            continue;
        }
        let spans: Vec<(usize, usize)> = args.iter().map(|a| (at(a.span.start_line, a.span.start_col), at(a.span.end_line, a.span.end_col))).collect();
        let (repl, whole) = edits(w, start, end, &spans, false);
        out.push((Place { repl, call: Some((Site::Expr(i), w.clone(), names.clone())), ..Place::default() }, whole, (start, end)));
    }
    for st in &stmts_found {
        let Stmt::Call { name, args, line, .. } = st else { continue };
        let w = &known[name];
        let first = toks.partition_point(|t| t.line < *line);
        let Some(k) = toks[first..].iter().take_while(|t| t.line == *line).position(|t| matches!(&t.kind, TokenKind::Ident(x) if x == name)) else { continue };
        let Some(close) = closing(toks, first + k + 1) else { continue };
        let (start, end) = (at(*line, toks[first + k].col), at(toks[close].end_line, toks[close].end_col));
        let spans: Vec<(usize, usize)> = args.iter().map(|a| (at(a.span.start_line, a.span.start_col), at(a.span.end_line, a.span.end_col))).collect();
        let (repl, whole) = edits(w, start, end, &spans, true);
        out.push((Place { repl, call: Some((Site::Stmt(*line), w.clone(), names.clone())), ..Place::default() }, whole, (start, end)));
    }
    // One in a call written as a whole: next time.
    let wholes: Vec<(usize, usize)> = out.iter().filter(|(_, w, _)| *w).map(|(_, _, s)| *s).collect();
    out.into_iter()
        .filter(|(_, _, (s, e))| !wholes.iter().any(|(ws, we)| ws <= s && e <= we && (ws, we) != (s, e)))
        .map(|(p, _, _)| p)
        .collect()
}

/// A condition's node turned round as `how` says.
fn turn_cond(cond: &parser_rs::Node, how: Inv) -> parser_rs::Node {
    match how {
        Inv::Unnot => cond.children[0].clone(),
        Inv::Flip => {
            let mut c = cond.clone();
            c.label = match cond.label.as_str() {
                "Binary Eq" => "Binary NotEq",
                "Binary NotEq" => "Binary Eq",
                "Binary Lt" => "Binary GtEq",
                "Binary GtEq" => "Binary Lt",
                "Binary Gt" => "Binary LtEq",
                "Binary LtEq" => "Binary Gt",
                other => other,
            }
            .to_string();
            c
        }
        Inv::Wrap => parser_rs::Node::with_children("Unary Not", vec![cond.clone()]),
    }
}

/// A file read once for every fix's places: its tokens, its program (when
/// a fix needs it), and the lines asked for (`actions`'): only the
/// functions on them are looked into by the fixes that read the program.
struct Read {
    /// The project's and the game's wrappers (`wrapper-call`).
    outside: Vec<Wrapper>,
    lexed: parser_rs::Lexed,
    program: std::cell::OnceCell<Option<crate::ast::Program>>,
    within: Option<(usize, usize)>,
}

impl Read {
    fn new(src: &str, dialect: Dialect, within: Option<(usize, usize)>, outside: &[Wrapper]) -> Self {
        Read { outside: outside.to_vec(), lexed: tokenize_lossy(src, dialect.spec()), program: std::cell::OnceCell::new(), within }
    }

    fn program(&self, src: &str, dialect: Dialect) -> Option<&crate::ast::Program> {
        self.program.get_or_init(|| crate::parse_with(src, dialect).ok()).as_ref()
    }

    /// Whether function `f` (its tokens `toks`) is on the lines asked for.
    fn wanted(&self, f: &crate::ast::FunctionDecl, toks: &[&Token]) -> bool {
        let Some((from, to)) = self.within else { return true };
        let first = toks.partition_point(|t| t.line < f.sig.line);
        let end = toks[first..].iter().find(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))).map_or(usize::MAX, |t| t.line);
        f.sig.line <= to && end >= from
    }
}

/// The places fix `name` changes in `src` (the tests').
#[cfg(test)]
fn places(name: &str, src: &str, text: &Text, dialect: Dialect) -> Vec<Place> {
    places_in(name, src, text, dialect, &Read::new(src, dialect, None, &[]))
}

fn places_in(name: &str, src: &str, text: &Text, dialect: Dialect, read: &Read) -> Vec<Place> {
    let lexed = &read.lexed;
    let toks: Vec<&Token> = lexed.tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Eof)).collect();
    if name == "unused-local" || name == "unused-set" {
        let Some(program) = read.program(src, dialect) else { return Vec::new() };
        return dead(name, src, &toks, &lexed.comments, text, program, read, matches!(dialect, Dialect::Strict | Dialect::JassVm));
    }
    if name == "redundant-null" {
        let Some(program) = read.program(src, dialect) else { return Vec::new() };
        return nulls(&toks, &lexed.comments, text, program, read);
    }
    if name == "empty-if" || name == "empty-then" {
        let Some(program) = read.program(src, dialect) else { return Vec::new() };
        return ifs(name, src, &toks, &lexed.comments, text, program, read);
    }
    if name == "wrapper-call" {
        let Some(program) = read.program(src, dialect) else { return Vec::new() };
        return wrapper_places(src, &toks, text, program, read, dialect);
    }
    if name == "condition-chain" {
        let Some(program) = read.program(src, dialect) else { return Vec::new() };
        return chains(src, &toks, &lexed.comments, text, program, read);
    }
    let found = match name {
        "empty-else" => empty_else(&toks, &lexed.comments, text),
        "redundant-parentheses" => return parentheses(&toks, text),
        "redundant-call" => keywords(&toks, text, Kw::Call),
        "redundant-set" => keywords(&toks, text, Kw::Set),
        "redundant-local" => keywords(&toks, text, Kw::Local),
        "redundant-nothing" => nothing(&toks, text),
        "redundant-globals" => globals_blocks(&toks, &lexed.comments, text),
        _ => Vec::new(),
    };
    found.into_iter().map(Place::from).collect()
}

/// What code nothing reads leaves: `unused-local`'s locals and
/// `unused-set`'s values set to a local (a parameter) nothing reads, as
/// the lint has it ([`crate::lint::Reads`]); each whose value does at
/// most [`Effect::Read`], or, a local's, is a call: the call stays.
/// `plain`: JASS with no structs (else `this` may be meant unnamed). Each is a statement alone on its line (a comment
/// there kept, the line with it), in a function of the file (a method's
/// isn't worked out).
fn dead(name: &str, src: &str, toks: &[&Token], comments: &[Span], text: &Text, program: &crate::ast::Program, read: &Read, plain: bool) -> Vec<Place> {
    use crate::ast::Stmt;
    use crate::effect::{Code, Scope, expr_effect, game};
    let mut found = Vec::new();
    collect_functions(&program.items, &mut found);
    found.retain(|f| read.wanted(f, toks));
    if found.is_empty() {
        return Vec::new();
    }
    let game = game();
    let world = Code::new(program, Some(src), &*game);
    let mut out = Vec::new();
    for f in &found {
        // The function's tokens: from its line to its end.
        let first = toks.partition_point(|t| t.line < f.sig.line);
        let Some(last) = toks[first..].iter().position(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction | Kw::EndMethod))).map(|k| first + k) else { continue };
        let own = &toks[first..=last];
        // The statements, each with its line and the scope before it.
        let mut stmts: Vec<(&Stmt, Scope)> = Vec::new();
        let mut scope = Scope::of(f);
        walk(&f.body, &mut scope, &mut stmts);
        let mut lines: HashMap<usize, usize> = HashMap::new();
        for (st, _) in &stmts {
            *lines.entry(stmt_line(st)).or_default() += 1;
        }
        // Who reads a local: the lint's answer (`unused-local`,
        // `unused-assignment`), no other.
        let reads = crate::lint::Reads::of(f);
        let last_local = stmts.iter().filter(|(s, _)| matches!(s, Stmt::Local { .. })).map(|(s, _)| stmt_line(s)).max();
        // Each variable's sets, with the scope before each.
        let mut sets_of: HashMap<&str, Vec<(&Stmt, &Scope)>> = HashMap::new();
        for (st, at) in &stmts {
            if let Stmt::Set { name: n, .. } = st {
                sets_of.entry(n.as_str()).or_default().push((*st, at));
            }
        }
        for (st, scope) in &stmts {
            let line = stmt_line(st);
            if lines[&line] > 1 {
                continue;
            }
            let ok = |e: &crate::ast::Expr| expr_effect(e, scope, &world).droppable();
            // A local only set (never read) goes with its sets. A value
            // that does something is kept as a call, the local not.
            let mut with_sets: Vec<usize> = Vec::new();
            let mut calls: Vec<usize> = Vec::new();
            let go = match (name, st) {
                ("unused-local", Stmt::Local { name: v, initializer, .. }) if reads.only_its_sets(v) && (plain || v != "this") => {
                    let with: &[(&Stmt, &Scope)] = sets_of.get(v.as_str()).map_or(&[], |l| l.as_slice());
                    let mut keep = |e: &crate::ast::Expr, at: &Scope, line: usize| {
                        let effect = expr_effect(e, at, &world);
                        let call = effect >= crate::effect::Effect::Write && matches!(e.kind, crate::ast::ExprKind::Call(..)) && mentions(e, v) == 0;
                        if call {
                            calls.push(line);
                        }
                        call || effect.droppable()
                    };
                    // A call can't stand before another local (the game's JASS).
                    let mut all = initializer.as_ref().is_none_or(|e| keep(e, scope, line) && (expr_effect(e, scope, &world).droppable() || last_local == Some(line)));
                    for (s, at) in with {
                        let Stmt::Set { index, op, value, .. } = s else { continue };
                        let l = stmt_line(s);
                        all &= index.as_ref().is_none_or(|i| expr_effect(i, at, &world).droppable()) && lines[&l] == 1;
                        all &= keep(value, at, l) && (op.is_none() || expr_effect(value, at, &world).droppable());
                        with_sets.push(l);
                    }
                    all
                }
                ("unused-set", Stmt::Set { name: v, index, value, .. }) if scope.own.contains(v) => {
                    let with: &[(&Stmt, &Scope)] = sets_of.get(v.as_str()).map_or(&[], |l| l.as_slice());
                    let sets: Vec<&Stmt> = with.iter().map(|(s, _)| *s).collect();
                    let read_only_by_sets = reads.only_its_sets(v);
                    // A set reading it that stays would read what this one
                    // sets: then all go or none.
                    let droppable = |s: &Stmt| {
                        let Some((_, at)) = with.iter().find(|(x, _)| std::ptr::eq(*x, s)) else { return false };
                        let ok = |e: &crate::ast::Expr| expr_effect(e, at, &world).droppable();
                        matches!(s, Stmt::Set { index, value, .. } if ok(value) && index.as_ref().is_none_or(ok))
                    };
                    let reads_itself = sets.iter().any(|s| matches!(s, Stmt::Set { index, value, .. } if index.as_ref().map_or(0, |i| mentions(i, v)) + mentions(value, v) > 0));
                    let this = ok(value) && index.as_ref().is_none_or(ok);
                    // A handle's local set to null lets its object's id go (a
                    // local left holding one keeps it, the game's leak): it
                    // goes only with the local, all its sets and its value
                    // going too.
                    let nulling = matches!(value.kind, crate::ast::ExprKind::Null) && is_handle(local_type(f, &stmts, v));
                    let whole = || {
                        sets.iter().all(|s| droppable(s))
                            && stmts.iter().any(|(s, at)| matches!(s, Stmt::Local { name: n, initializer, .. } if n == v && initializer.as_ref().is_none_or(|e| expr_effect(e, at, &world).droppable())))
                    };
                    read_only_by_sets && this && (!reads_itself || sets.iter().all(|s| droppable(s))) && (!nulling || whole())
                }
                _ => false,
            };
            if !go {
                continue;
            }
            let with_sets_len = with_sets.len();
            let mut chars = Vec::new();
            let mut gone = Vec::new();
            let mut repl = Vec::new();
            for l in std::iter::once(line).chain(with_sets) {
                if calls.contains(&l) {
                    // `set u = F()`, `local unit u = F()`: `call F()`.
                    let here: Vec<&&Token> = own.iter().filter(|t| t.line == l).collect();
                    let Some(eq) = here.iter().position(|t| is_punct(Some(t), Punct::Assign)) else { break };
                    let Some(value) = here.get(eq + 1) else { break };
                    if matches!(here[0].kind, TokenKind::Keyword(Kw::Debug)) {
                        break;
                    }
                    repl.push((text.at(l, here[0].col), text.at(l, value.col), "call ".to_string()));
                } else {
                    let Some(c) = statement_chars(own, comments, text, l) else { break };
                    chars.extend(c);
                }
                gone.push(l);
            }
            if gone.len() == 1 + with_sets_len {
                gone.retain(|l| !calls.contains(l));
                out.push(Place { chars, gone, repl, calls, ..Place::default() });
            }
        }
    }
    out
}

/// `redundant-null`'s places: each such set alone on its line.
fn nulls(toks: &[&Token], comments: &[Span], text: &Text, program: &crate::ast::Program, read: &Read) -> Vec<Place> {
    let mut found = Vec::new();
    collect_functions(&program.items, &mut found);
    found.retain(|f| read.wanted(f, toks));
    let mut out = Vec::new();
    for f in &found {
        let first = toks.partition_point(|t| t.line < f.sig.line);
        let Some(last) = toks[first..].iter().position(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction | Kw::EndMethod))).map(|k| first + k) else { continue };
        let own = &toks[first..=last];
        for (line, _) in crate::leak::redundant_nulls(f) {
            if let Some(chars) = statement_chars(own, comments, text, line) {
                out.push(Place { chars, gone: vec![line], ..Place::default() });
            }
        }
    }
    out
}

/// Functions and methods (a method as a function: `this` and members
/// aren't worked out, so what reads them stays).
fn collect_functions(items: &[crate::ast::TopLevel], out: &mut Vec<crate::ast::FunctionDecl>) {
    use crate::ast::TopLevel;
    for item in items {
        match item {
            TopLevel::Function(f) => out.push(f.clone()),
            TopLevel::Library(l) => collect_functions(&l.items, out),
            TopLevel::Struct(st) => {
                for m in &st.members {
                    if let crate::ast::StructMember::Method(md) = m
                        && let Some(body) = &md.body
                    {
                        out.push(crate::ast::FunctionDecl { sig: md.sig.clone(), body: body.clone() });
                    }
                }
            }
            _ => {}
        }
    }
}

/// `empty-if`'s and `empty-then`'s places: each `if` of a function's (a
/// method's) with nothing in it, its conditions doing at most `@effect
/// read`, its lines going (it alone on them, no comment in it); each
/// with nothing before its `else` (no `elseif`, no comment between
/// `then` and `else`), what's from `then`'s end to `else`'s going and
/// its condition turned round.
fn ifs(name: &str, src: &str, toks: &[&Token], comments: &[Span], text: &Text, program: &crate::ast::Program, read: &Read) -> Vec<Place> {
    use crate::ast::{ExprKind, Stmt};
    use crate::effect::{Code, Scope, expr_effect, game};
    let mut found = Vec::new();
    collect_functions(&program.items, &mut found);
    found.retain(|f| read.wanted(f, toks));
    if found.is_empty() {
        return Vec::new();
    }
    let game = game();
    let world = Code::new(program, Some(src), &*game);
    let (types, returns) = file_types(program);
    let comment_in = |from: (usize, usize), to: (usize, usize)| comments.iter().any(|c| (c.start_line, c.start_col) >= from && (c.start_line, c.start_col) < to);
    let mut out = Vec::new();
    for f in &found {
        let mut stmts: Vec<(&Stmt, Scope)> = Vec::new();
        walk(&f.body, &mut Scope::of(f), &mut stmts);
        let ty = |e: &crate::ast::Expr| expr_type(e, f, &stmts, &types, &returns);
        for (st, scope) in &stmts {
            let Stmt::If { branches, else_branch, line, else_span, end_line } = st else { continue };
            let ok = |e: &crate::ast::Expr| expr_effect(e, scope, &world).droppable();
            match name {
                "empty-if" => {
                    if else_branch.is_some() || !branches.iter().all(|(c, b)| b.is_empty() && ok(c)) {
                        continue;
                    }
                    let first = toks.iter().position(|t| t.line == *line && t.kind == TokenKind::Keyword(Kw::If));
                    let last = toks.iter().position(|t| t.line == *end_line && t.kind == TokenKind::Keyword(Kw::EndIf));
                    let (Some(a), Some(z)) = (first, last) else { continue };
                    let alone = (a == 0 || toks[a - 1].end_line < *line) && toks.get(z + 1).is_none_or(|t| t.line > *end_line);
                    if !alone || comment_in((*line, 1), (*end_line + 1, 1)) {
                        continue;
                    }
                    out.push(Place { chars: (text.at(*line, 1)..text.at(*end_line + 1, 1)).collect(), gone: vec![*line], ..Place::default() });
                }
                "empty-then" => {
                    let (Some(body), Some(es), [(cond, then)]) = (else_branch, else_span, branches.as_slice()) else { continue };
                    if !then.is_empty() || body.is_empty() {
                        continue;
                    }
                    let end = (cond.span.end_line, cond.span.end_col);
                    let Some(th) = toks.iter().find(|t| (t.line, t.col) >= end && t.kind == TokenKind::Keyword(Kw::Then)) else { continue };
                    if (th.line, th.col) > (es.start_line, es.start_col) || comment_in((th.line, th.end_col), (es.end_line, es.end_col)) {
                        continue;
                    }
                    let (s, e) = (text.at(cond.span.start_line, cond.span.start_col), text.at(cond.span.end_line, cond.span.end_col));
                    let mut chars: Vec<usize> = (text.at(th.line, th.end_col)..text.at(es.end_line, es.end_col)).collect();
                    let mut repl = Vec::new();
                    let flip = |op: crate::ast::BinOp, a: &crate::ast::Expr, b: &crate::ast::Expr| -> Option<&'static str> {
                        use crate::ast::BinOp::*;
                        let (ta, tb) = (ty(a)?, ty(b)?);
                        let ints = ta == "integer" && tb == "integer";
                        match op {
                            Eq | NotEq if ta != "real" && tb != "real" => Some(if op == Eq { "!=" } else { "==" }),
                            Lt if ints => Some(">="),
                            GtEq if ints => Some("<"),
                            Gt if ints => Some("<="),
                            LtEq if ints => Some(">"),
                            _ => None,
                        }
                    };
                    let how = match &cond.kind {
                        _ if let Some((_, (l, c))) = negated(cond, toks) => {
                            let at = text.at(l, c);
                            chars.extend(at..text.blank_after(at + 3));
                            Inv::Unnot
                        }
                        ExprKind::Binary(a, op, b) if flip(*op, a, b).is_some() => {
                            let new = flip(*op, a, b).expect("just checked");
                            let from = (a.span.end_line, a.span.end_col);
                            let to = (b.span.start_line, b.span.start_col);
                            let Some(t) = toks.iter().find(|t| (t.line, t.col) >= from && (t.line, t.col) < to && matches!(t.kind, TokenKind::Punct(_))) else { continue };
                            repl.push((text.at(t.line, t.col), text.at(t.end_line, t.end_col), new.to_string()));
                            Inv::Flip
                        }
                        _ => {
                            // `if(` : a space, or `if` and `not` would join.
                            let joined = s > 0 && !text.chars[s - 1].is_whitespace();
                            repl.push((s, s, if joined { " not (" } else { "not (" }.to_string()));
                            let joined = text.chars.get(e).is_some_and(|c| !c.is_whitespace());
                            repl.push((e, e, if joined { ") " } else { ")" }.to_string()));
                            Inv::Wrap
                        }
                    };
                    out.push(Place { chars, repl, inv: Some((*line, how)), ..Place::default() });
                }
                _ => {}
            }
        }
    }
    out
}

/// The file's globals' and functions' types (the game's after:
/// [`expr_type`]).
#[allow(clippy::type_complexity)]
fn file_types(program: &crate::ast::Program) -> (HashMap<String, String>, HashMap<String, Option<String>>) {
    use crate::ast::TopLevel;
    let mut types: HashMap<String, String> = HashMap::new();
    let mut returns: HashMap<String, Option<String>> = HashMap::new();
    fn go(items: &[TopLevel], types: &mut HashMap<String, String>, returns: &mut HashMap<String, Option<String>>) {
        for item in items {
            match item {
                TopLevel::Globals(g) => {
                    for d in g {
                        types.insert(d.name.clone(), d.type_name.clone());
                    }
                }
                TopLevel::Function(f) => {
                    returns.insert(f.sig.name.clone(), f.sig.returns.clone());
                }
                TopLevel::Native(sig) => {
                    returns.insert(sig.name.clone(), sig.returns.clone());
                }
                TopLevel::Library(l) => go(&l.items, types, returns),
                _ => {}
            }
        }
    }
    go(&program.items, &mut types, &mut returns);
    (types, returns)
}

/// `condition-chain`'s places: each function [`crate::chain::of`] finds
/// (its header and `endfunction` on lines of their own, no comment in its
/// body), its body made one `return` of its guards' conditions: a guard
/// returning false `not E and ...` (`E` turned round as `empty-then`
/// turns it), one returning true `E or ...`; `and true`, `or false` left
/// out. `or` binds tighter than `and`: only an `and` in an `or` is put in
/// A condition that is a `not`: its operand and where its `not` is,
/// through parentheses of its own around it (World Editor's
/// `( not ( X ) )` too). What `empty-then` and `condition-chain` take
/// off a `not` by, one reading for both.
fn negated<'a>(e: &'a crate::ast::Expr, toks: &[&Token]) -> Option<(&'a crate::ast::Expr, (usize, usize))> {
    let crate::ast::ExprKind::Unary(crate::ast::UnaryOp::Not, x) = &e.kind else { return None };
    let (from, to) = ((e.span.start_line, e.span.start_col), (x.span.start_line, x.span.start_col));
    let t = toks.iter().filter(|t| (t.line, t.col) >= from && (t.line, t.col) < to && t.kind == TokenKind::Keyword(Kw::Not)).last()?;
    Some((x, (t.line, t.col)))
}

/// parentheses.
fn chains(src: &str, toks: &[&Token], comments: &[Span], text: &Text, program: &crate::ast::Program, read: &Read) -> Vec<Place> {
    use crate::ast::{BinOp, Expr, ExprKind, Stmt};
    #[derive(Clone, Copy, PartialEq)]
    enum Top {
        Atom,
        And,
        Or,
    }
    let (types, returns) = file_types(program);
    let src_of = |e: &Expr| crate::walk::text(src, e.span);
    // Whether `e` is written in parentheses of its own (`(a and b)`).
    let own = |e: &Expr| src_of(e).starts_with('(') && e.children().first().is_some_and(|c| (c.span.start_line, c.span.start_col) != (e.span.start_line, e.span.start_col));
    let top = |e: &Expr| match &e.kind {
        _ if own(e) => Top::Atom,
        ExprKind::Binary(_, BinOp::And, _) => Top::And,
        ExprKind::Binary(_, BinOp::Or, _) => Top::Or,
        _ => Top::Atom,
    };
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = Vec::new();
    for f in crate::chain::found(program) {
        if !read.wanted(f, toks) {
            continue;
        }
        let Some((guards, last)) = crate::chain::of(f) else { continue };
        let first = guards[0].line;
        // `endfunction`'s line: the first after the header.
        let Some(end) = toks.iter().find(|t| t.line > f.sig.line && matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))) else { continue };
        let end_line = end.line;
        let alone = first > f.sig.line && toks.iter().filter(|t| t.line == end_line).all(|t| matches!(t.kind, TokenKind::Keyword(Kw::EndFunction))) && !toks.iter().any(|t| t.line > f.sig.line && t.line < first);
        let commented = comments.iter().any(|c| c.start_line > f.sig.line && c.start_line <= end_line);
        if !alone || commented {
            continue;
        }
        let mut stmts: Vec<(&Stmt, crate::effect::Scope)> = Vec::new();
        walk(&f.body, &mut crate::effect::Scope::of(f), &mut stmts);
        let ty = |e: &Expr| expr_type(e, f, &stmts, &types, &returns);
        let flip = |op: BinOp, a: &Expr, b: &Expr| -> Option<&'static str> {
            use BinOp::*;
            let (ta, tb) = (ty(a)?, ty(b)?);
            let ints = ta == "integer" && tb == "integer";
            match op {
                Eq | NotEq if ta != "real" && tb != "real" => Some(if op == Eq { "!=" } else { "==" }),
                Lt if ints => Some(">="),
                GtEq if ints => Some("<"),
                Gt if ints => Some("<="),
                LtEq if ints => Some(">"),
                _ => None,
            }
        };
        let mut hows = Vec::new();
        // What it returns, built from the last: its text, its loosest
        // operator, and whether it's a literal true or false.
        let lit = |e: &Expr| if let ExprKind::BoolLiteral(b) = e.kind { Some(b) } else { None };
        let mut acc = (src_of(last), top(last), lit(last));
        let mut terms = Vec::new();
        for g in &guards {
            let c = g.cond;
            if g.returns {
                terms.push((src_of(c), top(c)));
                hows.push((true, Inv::Wrap));
                continue;
            }
            let (t, how) = match &c.kind {
                _ if let Some((x, _)) = negated(c, toks) => ((src_of(x), top(x)), Inv::Unnot),
                ExprKind::Binary(a, op, b) if !own(c) && flip(*op, a, b).is_some() => ((format!("{} {} {}", src_of(a), flip(*op, a, b).expect("just checked"), src_of(b)), Top::Atom), Inv::Flip),
                ExprKind::Var(_) | ExprKind::Call(..) | ExprKind::ArrayAccess(..) => ((format!("not {}", src_of(c)), Top::Atom), Inv::Wrap),
                _ if own(c) => ((format!("not {}", src_of(c)), Top::Atom), Inv::Wrap),
                _ => ((format!("not ({})", src_of(c)), Top::Atom), Inv::Wrap),
            };
            terms.push(t);
            hows.push((false, how));
        }
        for (g, t) in guards.iter().zip(terms).rev() {
            acc = if g.returns {
                if acc.2 == Some(false) {
                    (t.0, t.1, None)
                } else {
                    let w = |(s, tp): (String, Top)| if tp == Top::And { format!("({s})") } else { s };
                    (format!("{} or {}", w(t), w((acc.0, acc.1))), Top::Or, None)
                }
            } else if acc.2 == Some(true) {
                (t.0, t.1, None)
            } else {
                (format!("{} and {}", t.0, acc.0), Top::And, None)
            };
        }
        let indent: String = text.chars[text.at(first, 1)..].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
        let repl = vec![(text.at(first, 1), text.at(end_line, 1), format!("{indent}return {}{nl}", acc.0))];
        out.push(Place { repl, chain: Some((f.sig.line, hows)), ..Place::default() });
    }
    out
}

/// `e`'s type where it's known: a literal's, a local's, a parameter's, a
/// global's or a function's of the file or the game's; arithmetic's
/// (real if either side is). `None` when not known.
fn expr_type(e: &crate::ast::Expr, f: &crate::ast::FunctionDecl, stmts: &[(&crate::ast::Stmt, crate::effect::Scope)], types: &HashMap<String, String>, returns: &HashMap<String, Option<String>>) -> Option<String> {
    use crate::ast::{BinOp, ExprKind, UnaryOp};
    let named = |v: &str| local_type(f, stmts, v).map(str::to_string).or_else(|| types.get(v).cloned()).or_else(|| game_type(v));
    match &e.kind {
        ExprKind::IntLiteral(_) => Some("integer".into()),
        ExprKind::RealLiteral(_) => Some("real".into()),
        ExprKind::StringLiteral(_) => Some("string".into()),
        ExprKind::BoolLiteral(_) => Some("boolean".into()),
        ExprKind::Var(v) | ExprKind::ArrayAccess(v, _) => named(v),
        ExprKind::Call(n, _) => match returns.get(n) {
            Some(r) => r.clone(),
            None => game_return(n),
        },
        ExprKind::Unary(UnaryOp::Neg | UnaryOp::Plus, x) => expr_type(x, f, stmts, types, returns),
        ExprKind::Binary(a, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div, b) => {
            let (ta, tb) = (expr_type(a, f, stmts, types, returns)?, expr_type(b, f, stmts, types, returns)?);
            match (ta.as_str(), tb.as_str()) {
                ("integer", "integer") => Some("integer".into()),
                ("real", "integer" | "real") | ("integer", "real") => Some("real".into()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A global's type, the game's (a name not in the base wanted:
/// [`crate::declarations::missed`]).
pub(crate) fn game_type(name: &str) -> Option<String> {
    let t = game_types().get(name).cloned();
    if t.is_none() {
        crate::declarations::missed(name);
    }
    t
}

/// A native's or function's return type, the game's (none: `nothing`).
pub(crate) fn game_return(name: &str) -> Option<String> {
    let t = game_returns().get(name).cloned();
    if t.is_none() {
        crate::declarations::missed(name);
    }
    t
}

/// The game's globals' types, from the declarations given
/// ([`crate::declarations`]).
pub(crate) fn game_types() -> std::sync::Arc<HashMap<String, String>> {
    static T: crate::declarations::Made<HashMap<String, String>> = crate::declarations::Made::new();
    T.get(|base| {
        let mut m = HashMap::new();
        for (name, d) in &base.by_name {
            let decl = &d.declaration;
            let w: Vec<&str> = decl.split_whitespace().collect();
            if w.iter().any(|x| matches!(*x, "native" | "function" | "type")) {
                continue;
            }
            let w: Vec<&&str> = w.iter().filter(|x| **x != "constant").collect();
            if let Some(t) = w.first() {
                m.insert(name.to_string(), t.to_string());
            }
        }
        m
    })
}

/// The game's natives' and functions' return types (none: `nothing`).
pub(crate) fn game_returns() -> std::sync::Arc<HashMap<String, String>> {
    static R: crate::declarations::Made<HashMap<String, String>> = crate::declarations::Made::new();
    R.get(|base| {
        let mut m = HashMap::new();
        for (name, d) in &base.by_name {
            let decl = &d.declaration;
            let w: Vec<&str> = decl.split_whitespace().collect();
            if let Some(i) = w.iter().position(|x| *x == "returns")
                && let Some(t) = w.get(i + 1)
                && *t != "nothing"
            {
                m.insert(name.clone(), t.to_string());
            }
        }
        m
    })
}

/// A body's statements in order (an `if`'s, a loop's inside it), each
/// with what's set for sure before it.
fn walk<'a>(body: &'a [crate::ast::Stmt], scope: &mut crate::effect::Scope, out: &mut Vec<(&'a crate::ast::Stmt, crate::effect::Scope)>) {
    use crate::ast::Stmt;
    for st in body {
        out.push((st, scope.clone()));
        match st {
            Stmt::Local { name, initializer, is_array, .. } => {
                scope.own.insert(name.clone());
                if initializer.is_some() || *is_array {
                    scope.set.insert(name.clone());
                }
            }
            Stmt::Set { name, index: None, .. } if scope.own.contains(name) => {
                scope.set.insert(name.clone());
            }
            Stmt::If { branches, else_branch, .. } => {
                // Set after it: what every way through sets (a way that
                // returns goes on nowhere); with no else, one way sets nothing.
                let mut after: Option<std::collections::HashSet<String>> = else_branch.is_none().then(|| scope.set.clone());
                for b in branches.iter().map(|(_, b)| b).chain(else_branch.iter()) {
                    let mut inner = scope.clone();
                    walk(b, &mut inner, out);
                    if matches!(b.last(), Some(Stmt::Return { .. })) {
                        continue;
                    }
                    after = Some(match after {
                        None => inner.set,
                        Some(a) => a.intersection(&inner.set).cloned().collect(),
                    });
                }
                if let Some(a) = after {
                    scope.set = a;
                }
            }
            Stmt::Loop { body, .. } => walk(body, &mut scope.clone(), out),
            _ => {}
        }
    }
}

/// The type of `v`, a local or parameter of `f`.
fn local_type<'a>(f: &'a crate::ast::FunctionDecl, stmts: &[(&'a crate::ast::Stmt, crate::effect::Scope)], v: &str) -> Option<&'a str> {
    use crate::ast::Stmt;
    stmts
        .iter()
        .find_map(|(s, _)| match s {
            Stmt::Local { name, type_name, .. } if name == v => Some(type_name.as_str()),
            _ => None,
        })
        .or_else(|| f.sig.params.iter().find(|p| p.name == v).map(|p| p.type_name.as_str()))
}

/// A handle's type: none of JASS's values (unknown: one).
fn is_handle(t: Option<&str>) -> bool {
    !matches!(t, Some("integer" | "real" | "boolean" | "string" | "code"))
}

/// How many times `e` reads `v`.
fn mentions(e: &crate::ast::Expr, v: &str) -> usize {
    use crate::ast::ExprKind;
    let here = match &e.kind {
        ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) => usize::from(n == v),
        _ => 0,
    };
    here + e.children().into_iter().map(|c| mentions(c, v)).sum::<usize>()
}

/// The characters taking the statement on `line` out: the whole line, or,
/// with a comment on it, the statement and the blanks after it (before
/// it, when the comment is first). `None` when the statement isn't all
/// on the line.
fn statement_chars(toks: &[&Token], comments: &[Span], text: &Text, line: usize) -> Option<Vec<usize>> {
    let on: Vec<&&Token> = toks.iter().filter(|t| t.line <= line && t.end_line >= line).collect();
    if on.is_empty() || on.iter().any(|t| t.line != line || t.end_line != line) || matches!(on[0].kind, TokenKind::Keyword(Kw::Debug)) {
        return None;
    }
    let here: Vec<&Span> = comments.iter().filter(|c| c.start_line <= line && c.end_line >= line).collect();
    if here.is_empty() {
        return Some((text.at(line, 1)..text.at(line + 1, 1)).collect());
    }
    if here.iter().any(|c| c.start_line != line) {
        return None;
    }
    let (start, end) = (text.at(line, on[0].col), text.at(line, on[on.len() - 1].end_col));
    let after = text.blank_after(end);
    let (from, to) = if text.chars.get(after).is_some_and(|c| !matches!(c, '\r' | '\n')) { (start, after) } else { (text.blank_before(start).max(text.at(line, 1)), end) };
    // The indentation kept when the comment follows.
    Some((from..to).collect())
}

/// The line a statement starts on.
fn stmt_line(st: &crate::ast::Stmt) -> usize {
    use crate::ast::Stmt;
    match st {
        Stmt::Local { line, .. }
        | Stmt::Set { line, .. }
        | Stmt::Call { line, .. }
        | Stmt::If { line, .. }
        | Stmt::Loop { line, .. }
        | Stmt::ExitWhen { line, .. }
        | Stmt::Return { line, .. }
        | Stmt::Debug { line, .. }
        | Stmt::SetMember { line, .. }
        | Stmt::CallMethod { line, .. }
        | Stmt::StaticIf { line, .. } => *line,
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

/// `globals` ... `endglobals`: both lines (each the keyword alone, a
/// comment on it keeping the block) and the indentation of every line
/// between.
fn globals_blocks(toks: &[&Token], comments: &[Span], text: &Text) -> Vec<Vec<usize>> {
    let alone = |i: usize| {
        let line = toks[i].line;
        !toks.iter().any(|t| t.line == line && !std::ptr::eq(*t, toks[i]))
            && !comments.iter().any(|c| c.start_line <= line && c.end_line >= line)
    };
    let mut out = Vec::new();
    let mut open = None;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            TokenKind::Keyword(Kw::Globals) => open = Some(i),
            TokenKind::Keyword(Kw::EndGlobals) => {
                let Some(o) = open.take() else { continue };
                if !alone(o) || !alone(i) {
                    continue;
                }
                let (from, to) = (toks[o].line, t.line);
                let mut chars: Vec<usize> = Vec::new();
                for line in [from, to] {
                    let start = text.at(line, 1);
                    let end = text.at(line + 1, 1);
                    chars.extend(start..end);
                }
                for line in from + 1..to {
                    let start = text.at(line, 1);
                    chars.extend(start..text.blank_after(start));
                }
                chars.sort_unstable();
                out.push(chars);
            }
            _ => {}
        }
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
fn parentheses(toks: &[&Token], text: &Text) -> Vec<Place> {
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
        // `((a and b))`: the outer pair goes (a group is one operand), the
        // inner one in the next round, judged where it then is (`not ((a
        // and b))` without both would be `not a and b`).
        if o > 0 && group(o - 1) && close[o - 1] == Some(c + 1) {
            continue;
        }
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
        // An operand whose loosest operator binds tighter than those at
        // either side: `((a - b) * c) + d`, `(a <= x) and (x <= b)`. JASS:
        // `and` loosest, then `or`, `==` `!=`, `<` `>` `<=` `>=`, `+` `-`,
        // `*` `/`. All are read left to right, so a right neighbour of the
        // same level is no matter (`(a - b) - c`); a left one is only for
        // a chain of `or` or of `and` (the proof reads one however grouped),
        // never `a - (b - c)`.
        let value = |t: &Token| match &t.kind {
            TokenKind::Ident(_) | TokenKind::Int(_) | TokenKind::Real(_) | TokenKind::Str(_) => true,
            TokenKind::Punct(p) => matches!(p, Punct::RParen | Punct::RBracket),
            TokenKind::Keyword(k) => matches!(k, Kw::True | Kw::False | Kw::Null),
            _ => false,
        };
        // The level of toks[i] as a binary operator (a `+` `-` after no
        // value is a sign).
        let level = |i: usize| -> Option<u8> {
            Some(match toks[i].kind {
                TokenKind::Keyword(Kw::And) | TokenKind::Punct(Punct::AndAnd) => 1,
                TokenKind::Keyword(Kw::Or) | TokenKind::Punct(Punct::OrOr) => 2,
                TokenKind::Punct(Punct::EqEq | Punct::NotEq) => 3,
                TokenKind::Punct(Punct::Lt | Punct::Gt | Punct::LtEq | Punct::GtEq) => 4,
                TokenKind::Punct(Punct::Plus | Punct::Minus) if i > 0 && value(toks[i - 1]) => 5,
                TokenKind::Punct(Punct::Star | Punct::Slash | Punct::Percent) => 6,
                _ => return None,
            })
        };
        let (mut inner, mut depth) = (7u8, 0i32);
        for i in o + 1..c {
            match toks[i].kind {
                TokenKind::Punct(Punct::LParen | Punct::LBracket) => depth += 1,
                TokenKind::Punct(Punct::RParen | Punct::RBracket) => depth -= 1,
                _ if depth > 0 => {}
                _ => inner = inner.min(level(i).unwrap_or(7)),
            }
        }
        let first = starts || is_punct(prev.as_ref(), Punct::LParen);
        let left = if first { Some(0) } else { o.checked_sub(1).and_then(level) };
        let right = if ends { Some(0) } else { level(c + 1).filter(|_| c + 1 < toks.len()) };
        // `a - (-b)` keeps them: `a - -b`, `--b` read badly.
        let signed = matches!(toks[o + 1].kind, TokenKind::Punct(Punct::Plus | Punct::Minus));
        let operand = c > o + 1
            && !(signed && left.is_some_and(|l| l > 0))
            && left.is_some_and(|l| inner > l || (inner == l && inner <= 2))
            && right.is_some_and(|r| inner >= r);
        if !(whole || operand || one_operand(toks, o + 1, c, &close, &bracket)) {
            continue;
        }
        let (a, b) = (toks[o], toks[c]);
        // A word right before `(` or right after `)` would join the one
        // inside (`if(x)then`, `x)and(y`): a space in the bracket's place.
        let word = |t: &Token| !matches!(t.kind, TokenKind::Punct(_));
        let mut place = Place::from(Vec::new());
        let (from, to) = (text.at(a.line, a.col), text.blank_after(text.at(a.line, a.end_col)));
        if prev.is_some_and(|p| word(p) && p.end_line == a.line && p.end_col == a.col) {
            place.repl.push((from, to, " ".to_string()));
        } else {
            place.chars.extend(from..to);
        }
        let (from, to) = (text.blank_before(text.at(b.line, b.col)), text.at(b.line, b.end_col));
        if next.is_some_and(|n| word(n) && n.line == b.end_line && n.col == b.end_col) {
            place.repl.push((from, to, " ".to_string()));
        } else {
            place.chars.extend(from..to);
        }
        out.push(place);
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
