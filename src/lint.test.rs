use super::*;
use crate::parser::Parser;

fn lint_src(src: &str) -> Vec<Diagnostic> {
    let program = Parser::parse_str(src).expect("source should parse");
    lint(&program)
}

#[test]
fn flags_duplicate_global() {
    let diags = lint_src("globals\n    integer x = 1\n    integer x = 2\nendglobals");
    assert!(diags
        .iter()
        .any(|d| d.level == Level::Error && d.message.contains("duplicate global variable 'x'")));
}

#[test]
fn flags_duplicate_function() {
    let src = "function Foo takes nothing returns nothing\nendfunction\nfunction Foo takes nothing returns nothing\nendfunction";
    let diags = lint_src(src);
    assert!(diags
        .iter()
        .any(|d| d.level == Level::Error && d.message.contains("duplicate function 'Foo'")));
}

#[test]
fn flags_duplicate_local() {
    let src = r#"
function Foo takes nothing returns nothing
local integer x = 1
local integer x = 2
endfunction
"#;
    let diags = lint_src(src);
    assert!(diags
        .iter()
        .any(|d| d.level == Level::Warning && d.message.contains("local variable 'x' declared again")));
}

#[test]
fn flags_unused_local() {
    let src = r#"
function Foo takes nothing returns nothing
local integer x = 1
endfunction
"#;
    let diags = lint_src(src);
    assert!(diags
        .iter()
        .any(|d| d.level == Level::Warning && d.message.contains("unused local variable 'x'")));
}

#[test]
fn does_not_flag_used_local() {
    let src = r#"
function Foo takes nothing returns integer
local integer x = 1
return x
endfunction
"#;
    let diags = lint_src(src);
    assert!(!diags.iter().any(|d| d.message.contains("unused local")));
}

#[test]
fn flags_loop_without_exitwhen() {
    let src = r#"
function Foo takes nothing returns nothing
loop
    call DoSomething()
endloop
endfunction
"#;
    let diags = lint_src(src);
    assert!(diags
        .iter()
        .any(|d| d.level == Level::Warning && d.message.contains("no 'exitwhen'")));
}

#[test]
fn does_not_flag_loop_with_exitwhen() {
    let src = r#"
function Foo takes nothing returns nothing
local integer i = 0
loop
    exitwhen i > 10
    set i = i + 1
endloop
endfunction
"#;
    let diags = lint_src(src);
    assert!(!diags.iter().any(|d| d.message.contains("no 'exitwhen'")));
}

#[test]
fn flags_empty_then_branch() {
    let src = r#"
function Foo takes nothing returns nothing
if true then
endif
endfunction
"#;
    let diags = lint_src(src);
    assert!(diags
        .iter()
        .any(|d| d.message.contains("empty 'then' branch")));
}

#[test]
fn flags_missing_return() {
    let src = "function Foo takes nothing returns integer\nendfunction";
    let diags = lint_src(src);
    assert!(diags
        .iter()
        .any(|d| d.level == Level::Warning && d.message.contains("doesn't on every way through it")));
}

#[test]
fn clean_function_has_no_diagnostics() {
    let src = r#"
globals
integer counter = 0
endglobals

function Increment takes nothing returns integer
local integer i = 0
loop
    exitwhen i >= counter
    set i = i + 1
endloop
return i
endfunction
"#;
    let diags = lint_src(src);
    assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
}

#[test]
fn top_level_globals_are_fine_and_checked_for_duplicates() {
    let (diags, strict): (Vec<_>, Vec<_>) = lint_src("integer x = 1\nglobals\n    integer y\nendglobals\nreal x")
        .into_iter()
        .partition(|d| d.rule != rule::GLOBAL_OUTSIDE_GLOBALS);
    // Only strict JASS (off by default) objects to them.
    assert_eq!(strict.iter().map(|d| d.line).collect::<Vec<_>>(), vec![1, 5]);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].line, 5);
    assert!(diags[0].message.contains("duplicate global variable 'x' (first declared at line 1)"));
}

#[test]
fn asks_to_move_top_level_statements_into_a_function() {
    let diags = lint_src("if true then\nendif\ncall F()\nlocal integer i\nloop\n    exitwhen true\nendloop");
    let errors: Vec<(usize, &str)> = diags
        .iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| (d.line, d.message.as_str()))
        .collect();
    assert_eq!(
        errors,
        [
            (1, "'if' statement outside a function: move it into a function"),
            (3, "'call' statement outside a function: move it into a function"),
            (4, "'local' outside a function: drop 'local' to declare a global, or move it into a function"),
            (5, "'loop' statement outside a function: move it into a function"),
        ]
    );
}

#[test]
fn a_variable_read_only_in_debug_code_is_used() {
    let src = "function F takes nothing returns nothing\n    local integer x = 1\n    debug call Print(x)\nendfunction";
    assert!(lint_src(src).iter().all(|d| !d.message.contains("unused")));
}

#[test]
fn debug_code_doesnt_end_a_loop() {
    // Outside debug mode the exitwhen isn't there.
    let src = "function F takes nothing returns nothing\n    loop\n        debug if true then\n            exitwhen true\n        endif\n    endloop\nendfunction";
    assert!(lint_src(src).iter().any(|d| d.message.contains("no 'exitwhen'")));
}

#[test]
fn statements_inside_debug_are_linted() {
    let src = "function F takes nothing returns nothing\n    debug if true then\n    endif\nendfunction";
    assert!(lint_src(src).iter().any(|d| d.message.contains("empty 'then' branch")));
}

#[test]
fn a_debug_statement_at_the_top_level_is_reported_like_its_statement() {
    let program = Parser::parse_str("debug call F()").expect("parses");
    let diags = lint(&program);
    assert!(diags.iter().any(|d| d.message == "'call' statement outside a function: move it into a function"), "{diags:?}");
}

#[test]
fn implicit_signature_names_what_is_left_out() {
    let src = "\
native N
native M takes integer i
function A
endfunction
function B takes integer x
endfunction
constant function C returns integer
    return 1
endfunction
function D takes nothing returns nothing
endfunction
";
    let found: Vec<(usize, String)> = lint_src(src)
        .into_iter()
        .filter(|d| d.rule == rule::IMPLICIT_SIGNATURE)
        .map(|d| {
            assert_eq!(d.level, Level::Error);
            (d.line, d.message)
        })
        .collect();
    assert_eq!(
        found,
        vec![
            (1, "native 'N' leaves out 'takes nothing returns nothing', which the game requires".to_string()),
            (2, "native 'M' leaves out 'returns nothing', which the game requires".to_string()),
            (3, "function 'A' leaves out 'takes nothing returns nothing', which the game requires".to_string()),
            (5, "function 'B' leaves out 'returns nothing', which the game requires".to_string()),
            (7, "function 'C' leaves out 'takes nothing', which the game requires".to_string()),
        ]
    );
}

#[test]
fn an_implicit_signature_is_still_checked_like_a_written_one() {
    // `returns integer` without `takes`: still needs a return.
    let diags = lint_src("function F returns integer
endfunction
");
    assert!(diags.iter().any(|d| d.rule == rule::MISSING_RETURN), "{diags:?}");
    // Parameters without `returns` are still parameters.
    let diags = lint_src("function G takes integer x
    local integer x
endfunction
");
    assert!(diags.iter().any(|d| d.message.contains("declared again")), "{diags:?}");
}

#[test]
fn strict_jass_declaration_order() {
    let src = "\
type mytype extends handle
integer early = 1
globals
    integer g
endglobals
function F takes nothing returns nothing
endfunction
integer late
globals
    real r
endglobals
globals
endglobals
native N takes nothing returns nothing
type other extends handle
function G takes nothing returns nothing
endfunction
";
    let found: Vec<(&str, usize, String)> = lint_src(src)
        .into_iter()
        .filter(|d| d.rule == rule::DECLARATION_AFTER_FUNCTION || d.rule == rule::GLOBAL_OUTSIDE_GLOBALS)
        .map(|d| {
            assert_eq!(d.level, Level::Error);
            (d.rule, d.line, d.message)
        })
        .collect();
    let after = |what: &str| format!("{what} comes after a function (line 6): the game reads declarations only before the first function");
    let outside = |name: &str| format!("global '{name}' is declared outside 'globals ... endglobals', where the game doesn't read it");
    assert_eq!(
        found,
        vec![
            (rule::GLOBAL_OUTSIDE_GLOBALS, 2, outside("early")),
            (rule::GLOBAL_OUTSIDE_GLOBALS, 8, outside("late")),
            (rule::DECLARATION_AFTER_FUNCTION, 8, after("global 'late'")),
            (rule::DECLARATION_AFTER_FUNCTION, 10, after("'globals' block")),
            (rule::DECLARATION_AFTER_FUNCTION, 14, after("native 'N'")),
            (rule::DECLARATION_AFTER_FUNCTION, 15, after("type 'other'")),
        ]
    );
}

#[test]
fn an_empty_else_is_marked_on_else_and_its_fix_deletes_it() {
    let src = "function F takes nothing returns nothing\n    if true then\n        call F()\n    else\n        // nothing\n    endif\nendfunction";
    let d = lint_src(src).into_iter().find(|d| d.message == "empty 'else' branch").expect("reported");
    assert_eq!(d.line, 4);
    assert_eq!(d.span, Some(Span::new(4, 5, 4, 9)));
    let fix = d.fix.expect("a fix");
    assert_eq!(fix.edits.len(), 1);
    // From the start of the `else` line up to the `endif` line.
    assert_eq!(fix.edits[0].span, Span::new(4, 1, 6, 1));
    assert_eq!(fix.edits[0].text, "");
}

#[test]
fn implicit_keyword_names_what_is_left_out() {
    let src = "\
function F
    x = 1
    if x == 1 then
        Foo()
    endif
    set y = 2
    call Bar()
    loop
        debug a[1] = 2
    endloop
endfunction
";
    let found: Vec<(usize, String)> = lint_src(src)
        .into_iter()
        .filter(|d| d.rule == rule::IMPLICIT_KEYWORD)
        .map(|d| (d.line, d.message))
        .collect();
    assert_eq!(
        found,
        vec![
            (2, "the assignment to 'x' leaves out 'set', which the game requires".to_string()),
            (4, "the call of 'Foo' leaves out 'call', which the game requires".to_string()),
            (9, "the assignment to 'a' leaves out 'set', which the game requires".to_string()),
        ]
    );
}

#[test]
fn main_and_config_may_be_declared_again() {
    let src = "\
function main
endfunction
function config
endfunction
function main
    Foo()
endfunction
function main takes integer x
endfunction
function Other
endfunction
function Other
endfunction
";
    let diags = lint_src(src);
    let of = |r: &str| diags.iter().filter(|d| d.rule == r).map(|d| d.line).collect::<Vec<_>>();
    // Another main merges with the first; one that takes something is a duplicate.
    assert_eq!(of(rule::MERGED_FUNCTION), [5]);
    assert_eq!(of(rule::DUPLICATE_DECLARATION), [8, 12]);
}

#[test]
fn implicit_keyword_names_a_local_too() {
    let diags = lint_src("function F\n    integer i = 0\n    local integer j = i\n    j = j + 1\nendfunction\n");
    let found: Vec<(usize, String)> = diags.iter().filter(|d| d.rule == rule::IMPLICIT_KEYWORD).map(|d| (d.line, d.message.clone())).collect();
    assert_eq!(
        found,
        vec![
            (2, "the local 'i' leaves out 'local', which the game requires".to_string()),
            (4, "the assignment to 'j' leaves out 'set', which the game requires".to_string()),
        ]
    );
    // A local all the same: unused, it's reported as one.
    let diags = lint_src("function F\n    integer k = 0\nendfunction\n");
    assert!(diags.iter().any(|d| d.rule == rule::UNUSED_LOCAL), "{diags:?}");
}

/// `call-before-declaration` (group `strict`): the game knows a function
/// only from its declaration down; calling itself is fine; a name declared
/// nowhere here (a native of common.j) isn't this rule's.
#[test]
fn strict_jass_calls_only_up() {
    let src = "\
globals
    integer g = Later()
endglobals
function Early takes nothing returns nothing
    local code c = function Later
    call Early()
    call Later()
    if Later() > 0 then
        call KillUnit(null)
    endif
endfunction
function Later takes nothing returns integer
    call Early()
    return Later()
endfunction
";
    let found: Vec<(usize, String)> = lint_src(src).into_iter().filter(|d| d.rule == rule::CALL_BEFORE_DECLARATION).map(|d| (d.line, d.message)).collect();
    assert_eq!(found.iter().map(|f| f.0).collect::<Vec<_>>(), [2, 5, 7, 8], "{found:?}");
    assert!(found[1].1.contains("named by 'function'") && found[2].1.contains("'Later' is called above its declaration (line 12)"), "{found:?}");
    assert!(!parser_rs::find_rule(rule::CALL_BEFORE_DECLARATION).unwrap().enabled);
}

/// `unsafe-rawcode`: a rawcode is bytes, up to its closing quote; one an
/// editor can't keep (a control character, a line break) is written as
/// `0x...`, the same number. Bytes the text lost are found in the file.
#[test]
fn unsafe_rawcodes_written_as_hex() {
    let src = "globals\n    integer a = 'ab\nc'\n    integer b = '\u{1}'\n    integer c = 'hfoo'\n    integer d = '😀'\nendglobals\n";
    let p = crate::parse(src).unwrap();
    let options = Options { source: Some(src), ..Default::default() };
    let found: Vec<_> = lint_with(&p, &options).into_iter().filter(|d| d.rule == rule::UNSAFE_RAWCODE).collect();
    assert_eq!(found.len(), 2, "{found:?}");
    let fixed = parser_rs::apply_edits(src, &found.iter().flat_map(|d| d.fix.clone().unwrap().edits).collect::<Vec<_>>());
    assert!(fixed.contains("integer a = 0x61620A63") && fixed.contains("integer b = 0x01") && fixed.contains("'hfoo'") && fixed.contains("'😀'"), "{fixed}");
    assert_eq!(crate::parse(&fixed).map(|_| ()), Ok(()));
    // Bytes that aren't UTF-8: lost in the text (one U+FFFD each), found
    // in the file's bytes by where the rawcode is.
    let file: &[u8] = b"\xEF\xBB\xBFglobals\n    integer x = 'a\x95b\x95'\nendglobals\n";
    let text = String::from_utf8_lossy(&file[3..]).into_owned();
    let p = crate::parse(&text).unwrap();
    let d = lint_with(&p, &Options { source: Some(&text), ..Default::default() }).into_iter().find(|d| d.rule == rule::UNSAFE_RAWCODE).unwrap();
    assert!(d.fix.is_none());
    let s = d.span.unwrap();
    let bytes = rawcode_bytes_at(file, s.start_line, s.start_col).unwrap();
    assert_eq!(hex_rawcode(&bytes), "0x61956295");
}

/// `number-overflow` leaves World Editor's "default" of a sound's real
/// (2^32) alone, as it writes it.
#[test]
fn world_editors_default_real_isnt_an_overflow() {
    let src = "function F takes nothing returns nothing\n    call SetSoundPitch(null, 4294967296.0)\n    call SetSoundPitch(null, 4294967297.0)\nendfunction\n";
    let p = crate::parse(src).unwrap();
    let lines: Vec<usize> = lint_with(&p, &Options { source: Some(src), ..Default::default() }).into_iter().filter(|d| d.rule == rule::NUMBER_OVERFLOW).map(|d| d.line).collect();
    assert_eq!(lines, [3]);
}

#[test]
fn an_overload_is_the_game_s_problem_alone() {
    // Other parameters: an overload (`function-overload`, off but in
    // strict JASS); the same: a duplicate.
    let src = "function F takes integer i returns nothing\nendfunction\nfunction F takes real r returns nothing\nendfunction\nfunction F takes integer j returns nothing\nendfunction\n";
    let diags = lint_src(src);
    let of = |r: &str| diags.iter().filter(|d| d.rule == r).map(|d| d.line).collect::<Vec<_>>();
    assert_eq!(of(rule::FUNCTION_OVERLOAD), [3]);
    assert_eq!(of(rule::DUPLICATE_DECLARATION), [5]);
}

#[test]
fn a_constant_key_needs_no_value() {
    // JassHelper gives a `key` its value; any other constant needs one.
    let p = crate::parse("globals\n    constant key K\n    constant integer N\nendglobals\n").unwrap();
    let found: Vec<(usize, &str)> = crate::lint(&p).iter().filter(|d| d.rule == parser_rs::rule::CONSTANT_WITHOUT_VALUE).map(|d| (d.line, d.rule)).collect();
    assert_eq!(found, [(3, parser_rs::rule::CONSTANT_WITHOUT_VALUE)]);
}

/// `number-overflow`: an integer wraps in the game (32 bits, wc3-run's
/// tests/maps/literals): the message says to what; `-2147483648` is what
/// it means (2147483648 reads as -2147483648, negated the same).
#[test]
fn integer_overflow_says_what_the_game_reads() {
    let src = "function F takes nothing returns nothing\n    local integer a = 2147483648\n    local integer b = -2147483648\n    local integer c = 99999999999\n    local integer d = 0x100000000\nendfunction\n";
    let p = crate::parse(src).unwrap();
    let d: Vec<(usize, String)> = lint_with(&p, &Options { source: Some(src), ..Default::default() }).into_iter().filter(|d| d.rule == rule::NUMBER_OVERFLOW).map(|d| (d.line, d.message)).collect();
    assert_eq!(d.iter().map(|x| x.0).collect::<Vec<_>>(), [2, 4, 5], "{d:?}");
    assert!(d[0].1.contains("reads it as -2147483648"), "{d:?}");
    assert!(d[1].1.contains("reads it as 1215752191"), "{d:?}");
    assert!(d[2].1.contains("reads it as 0"), "{d:?}");
}

#[test]
fn a_value_nothing_reads_is_marked() {
    let src = "function F takes integer d returns integer\n    local integer a = 0\n    local unit u = null\n    set a = d\n    set a = a + 1\n    set d = 2\n    set u = null\n    return d\nendfunction\n";
    let diags = lint_src(src);
    let lines: Vec<usize> = diags.iter().filter(|d| d.rule == rule::UNUSED_ASSIGNMENT).map(|d| d.line).collect();
    assert_eq!(lines, vec![4, 5]);
}

/// A static method's local `this` is read by the keyword, and by a member
/// named bare (it's whose member it is).
#[test]
fn a_local_this_read_by_its_keyword_or_a_bare_member_is_used() {
    let lint_src = |src: &str| lint(&Parser::parse_str_with(src, crate::Dialect::VJass).expect("source should parse"));
    let unused = |body: &str| -> Vec<String> {
        let src = format!("struct S\n integer x\n static integer n = 0\n method go takes nothing returns nothing\n endmethod\n static method create takes nothing returns thistype\n local thistype this = allocate()\n{body}\n return 0\n endmethod\nendstruct\n");
        lint_src(&src).into_iter().filter(|d| d.rule == rule::UNUSED_LOCAL || d.rule == rule::UNUSED_ASSIGNMENT).map(|d| d.message).collect()
    };
    for body in ["return this", "set this.x = 1", "set .x = 1", "set x = 1", "call go()", "call this.go()", "if x == 1 then\n endif", "set this = allocate()\n set x = 1", "set this = 1\n return this"] {
        assert_eq!(unused(body), Vec::<String>::new(), "{body}");
    }
    // Neither is it named nor a member of its: unused.
    for body in ["", "set n = 1", "call S.create()"] {
        assert_eq!(unused(body), vec!["unused local variable 'this'".to_string()], "{body}");
    }
    // A parent's member may be the name.
    let diags = lint_src("struct B extends A\n static method f takes nothing returns nothing\n local thistype this = 1\n set y = 2\n endmethod\nendstruct\n");
    assert!(diags.iter().all(|d| d.rule != rule::UNUSED_LOCAL), "{diags:?}");
}
