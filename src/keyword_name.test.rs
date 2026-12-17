use super::*;

const SRC: &str = "\
globals
    integer this_a = 1
endglobals
function method takes integer this returns integer
    local integer struct = this + this_a
    call ExecuteFunc(\"library\")
    return struct
endfunction
function library takes nothing returns nothing
    local integer this
    set this = method(2)
endfunction
";

#[test]
fn renamed_past_the_names_the_file_has() {
    let r = renames(SRC);
    // `this_a` is the file's: `this_b`. `library` a string holds: kept.
    assert_eq!(r.get("this").map(String::as_str), Some("this_b"));
    assert_eq!(r.get("method").map(String::as_str), Some("method_a"));
    assert_eq!(r.get("struct").map(String::as_str), Some("struct_a"));
    assert!(!r.contains_key("library"));
}

#[test]
fn the_fix_renames_and_keeps_the_program() {
    let (out, n) = apply(SRC, Dialect::Strict);
    assert_eq!(n, 3);
    assert!(out.contains("function method_a takes integer this_b returns integer"));
    assert!(out.contains("local integer struct_a = this_b + this_a"));
    assert!(out.contains("set this_b = method_a(2)"));
    assert!(out.contains("function library takes"));
    // Only strict JASS: elsewhere they're keywords already.
    assert_eq!(apply(SRC, Dialect::JassVm).1, 0);
}

#[test]
fn a_weak_warning_at_each_declaration() {
    let p = crate::parse_with(SRC, Dialect::Strict).unwrap();
    let d = crate::lint::lint_with(&p, &crate::lint::Options { source: Some(SRC), strict: true, ..Default::default() });
    let mine: Vec<(usize, parser_rs::Level, usize)> =
        d.iter().filter(|d| d.rule == rule::KEYWORD_NAME).map(|d| (d.line, d.level, d.fix.as_ref().map_or(0, |f| f.edits.len()))).collect();
    // `method` (2 places), `this` (4), `struct` (2), the second `this` local; `library` kept.
    assert_eq!(mine, [(4, parser_rs::Level::Info, 2), (4, parser_rs::Level::Info, 4), (5, parser_rs::Level::Info, 2), (10, parser_rs::Level::Info, 4)]);
    // Not in a file that isn't strict.
    let d = crate::lint::lint_with(&p, &crate::lint::Options { source: Some(SRC), ..Default::default() });
    assert!(d.iter().all(|d| d.rule != rule::KEYWORD_NAME));
}
