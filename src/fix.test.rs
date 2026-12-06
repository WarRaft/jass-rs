use super::*;

fn all(src: &str, dialect: Dialect) -> Fixed {
    fix(src, dialect, |_| true)
}

fn text(src: &str, dialect: Dialect) -> String {
    all(src, dialect).text
}

#[test]
fn an_empty_else_goes_with_its_lines() {
    let src = "function F takes nothing returns nothing\n    if true then\n        call F()\n    else\n    endif\nendfunction\n";
    let out = all(src, Dialect::Strict);
    assert_eq!(out.text, "function F takes nothing returns nothing\n    if true then\n        call F()\n    endif\nendfunction\n");
    assert_eq!(out.counts, vec![("empty-else", 1)]);
}

#[test]
fn an_empty_else_with_a_comment_stays() {
    let src = "function F takes nothing returns nothing\n    if true then\n        call F()\n    else\n        // later\n    endif\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn parentheses_around_a_whole_condition_go() {
    let src = "function F takes integer a returns integer\n    if (a > 1) then\n        return (a)\n    elseif(a == 0)then\n        return ((a + 1) * 2)\n    endif\n    loop\n        exitwhen ( a > 3 )\n        set a = (a + 1)\n    endloop\n    return F((a - 1))\nendfunction\n";
    assert_eq!(
        text(src, Dialect::Strict),
        "function F takes integer a returns integer\n    if a > 1 then\n        return a\n    elseif a == 0 then\n        return (a + 1) * 2\n    endif\n    loop\n        exitwhen a > 3\n        set a = a + 1\n    endloop\n    return F(a - 1)\nendfunction\n"
    );
}

#[test]
fn parentheses_that_group_stay() {
    let src = "function F takes integer a returns integer\n    return (a + 1) * (a - 1) - (-a) + F(a)\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn parentheses_around_one_operand_or_doubled_go() {
    let src = "function F takes integer a returns integer\n    return (a) + (F(1)) * ((a - 1)) + (5)\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function F takes integer a returns integer\n    return a + F(1) * (a - 1) + 5\nendfunction\n");
}

#[test]
fn not_before_parentheses_keeps_a_space() {
    let src = "function F takes boolean a returns boolean\n    return not(a)\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function F takes boolean a returns boolean\n    return not a\nendfunction\n");
}

#[test]
fn strict_keeps_its_keywords() {
    let src = "function F takes nothing returns nothing\n    local integer i = 0\n    set i = 1\n    call F()\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn vjass_is_jass_vm_with_its_features_and_loses_them_too() {
    let src = "struct S\n    integer x\n    method m takes nothing returns nothing\n        local thistype t = this\n        set .x = 1\n        call t.m()\n        call F()\n    endmethod\nendstruct\nfunction F takes nothing returns nothing\nendfunction\n";
    assert_eq!(
        text(src, Dialect::VJass),
        "struct S\n    integer x\n    method m\n        thistype t = this\n        .x = 1\n        t.m()\n        F()\n    endmethod\nendstruct\nfunction F\nendfunction\n"
    );
}

#[test]
fn jass_vm_loses_call_set_local_and_nothing() {
    let src = "function F takes nothing returns nothing\n    local integer i = 0\n    set i = 1\n    call F()\n    debug call F()\nendfunction\nfunction G takes integer a returns nothing\nendfunction\n";
    let out = all(src, Dialect::JassVm);
    assert_eq!(out.text, "function F\n    integer i = 0\n    i = 1\n    F()\n    debug call F()\nendfunction\nfunction G takes integer a\nendfunction\n");
    assert_eq!(out.counts, vec![("redundant-call", 1), ("redundant-set", 1), ("redundant-local", 1), ("redundant-nothing", 3)]);
}

#[test]
fn a_fix_turned_off_is_not_made() {
    let src = "function F takes nothing returns nothing\n    call F()\nendfunction\n";
    let out = fix(src, Dialect::JassVm, |k| k.name != "redundant-call");
    assert_eq!(out.text, "function F\n    call F()\nendfunction\n");
}

#[test]
fn code_that_does_not_parse_stays() {
    let src = "function F takes nothing returns nothing\n    if (true) then\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn a_change_of_meaning_is_seen() {
    let a = meaning("function F takes integer a returns integer\n    return (a + 1) * 2\nendfunction\n", Dialect::Strict, &[]);
    let b = meaning("function F takes integer a returns integer\n    return a + 1 * 2\nendfunction\n", Dialect::Strict, &[]);
    assert!(a.is_some() && a != b);
    let c = meaning("\nfunction F takes integer a returns integer\n    return (a + 1) * 2\nendfunction\n", Dialect::Strict, &[]);
    assert_eq!(a, c, "lines aside");
}

#[test]
fn an_unused_local_goes_with_its_line() {
    let src = "function F takes nothing returns integer\r\n    local integer a = 1\r\n    local unit array u\r\n    local integer used = 2 + 3\r\n    local string s = \"x\"\r\n    return used\r\nendfunction\r\n";
    let out = all(src, Dialect::Strict);
    assert_eq!(out.text, "function F takes nothing returns integer\r\n    local integer used = 2 + 3\r\n    return used\r\nendfunction\r\n");
    assert_eq!(out.counts, vec![("unused-local", 3)]);
}

#[test]
fn an_unused_local_whose_value_could_do_something_stays() {
    // A call, a variable (maybe unset), a division (maybe by zero): the
    // thread could stop, or the call do something.
    let src = "function G takes nothing returns integer\n    return 1\nendfunction\nfunction F takes integer d returns nothing\n    local integer a = G()\n    local integer b = d\n    local integer c = 1 / 0\n    local integer e // why\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn a_locals_name_named_anywhere_in_its_function_keeps_it() {
    let src = "struct S\n    integer x\n    method m takes nothing returns nothing\n        local integer x = 0\n        set this.x = 1\n    endmethod\nendstruct\n";
    assert!(text(src, Dialect::VJass).contains("integer x = 0"));
    // Not named, in a method: gone.
    let src = "struct S\n    method m takes nothing returns nothing\n        local integer y\n    endmethod\nendstruct\n";
    assert_eq!(text(src, Dialect::VJass), "struct S\n    method m\n    endmethod\nendstruct\n");
}
