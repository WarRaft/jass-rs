use crate::lexer::Dialect;

fn program(text: &str, dialect: Dialect) -> crate::ast::Program {
    crate::parse_with(text, dialect).unwrap_or_else(|e| panic!("{e:?}"))
}

fn env() -> crate::names::Declarations {
    crate::names::Declarations::of(&program("type agent extends handle\ntype widget extends agent\ntype unit extends widget\ntype group extends agent\n", Dialect::Strict))
}

fn leaks(text: &str) -> Vec<String> {
    let e = env();
    super::check(&program(text, Dialect::Strict), &[&e]).into_iter().map(|d| format!("{}: {}", d.line, d.message)).collect()
}

#[test]
fn a_local_left_holding_a_handle() {
    let found = leaks("function F takes unit p returns nothing\n    local unit u = p\n    local integer i = 0\n    call KillUnit(u)\nendfunction\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("2: local 'u' (unit)") && found[0].contains("when its function ends"), "{found:?}");
}

#[test]
fn nulled_on_every_way_out() {
    let ok = "function F takes unit p returns nothing\n    local unit u = p\n    if p == null then\n        set u = null\n        return\n    endif\n    call KillUnit(u)\n    set u = null\n    call DoNothing()\nendfunction\n";
    assert!(leaks(ok).is_empty(), "{:?}", leaks(ok));
    let missed = "function F takes unit p returns nothing\n    local unit u = p\n    if p == null then\n        return\n    endif\n    set u = null\nendfunction\n";
    let found = leaks(missed);
    assert!(found.len() == 1 && found[0].contains("at the return on line 4"), "{found:?}");
}

#[test]
fn held_in_one_branch_or_a_loop() {
    let found = leaks("function F takes boolean b returns nothing\n    local group g\n    if b then\n        set g = CreateGroup()\n    endif\nendfunction\n");
    assert_eq!(found.len(), 1, "{found:?}");
    let found = leaks("function F takes nothing returns nothing\n    local unit u\n    loop\n        set u = null\n        exitwhen true\n        set u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    endloop\nendfunction\n");
    assert!(found.is_empty(), "{found:?}");
    let found = leaks("function F takes nothing returns nothing\n    local unit u\n    loop\n        set u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n        exitwhen true\n    endloop\nendfunction\n");
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn returned_held_and_values_not_handles() {
    let found = leaks("function F takes nothing returns group\n    local group g = CreateGroup()\n    return g\nendfunction\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(leaks("function F takes nothing returns nothing\n    local integer i = 5\n    local string s = \"a\"\nendfunction\n").is_empty());
}

#[test]
fn redundant_nulls_before_leaving() {
    let p = program("function F takes unit p returns unit\n    local unit u = p\n    local group g = null\n    if u == null then\n        set u = null\n        set g = null\n        return u\n    endif\n    call KillUnit(u)\n    set p = null\n    set u = null\n    call DoNothing()\n    set g = null\n    return null\nendfunction\n", Dialect::JassVm);
    let lines: Vec<usize> = super::redundant(&p).iter().map(|d| d.line).collect();
    // Line 5's u is returned: kept; 10 and 11: a call after reads neither.
    assert_eq!(lines, vec![6, 10, 11, 13], "{lines:?}");
    let lint = crate::lint_with(&p, &crate::lint::Options { strict: true, ..Default::default() });
    assert!(!lint.iter().any(|d| d.rule == parser_rs::rule::REDUNDANT_NULL));
}

#[test]
fn the_fix_removes_them() {
    let src = "function F takes nothing returns nothing\n    local unit u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    call KillUnit(u)\n    set u = null\nendfunction\n";
    let out = crate::fix::fix(src, Dialect::JassVm, |_| true).text;
    assert!(!out.contains("= null"), "{out}");
    let strict = crate::fix::fix(src, Dialect::Strict, |_| true).text;
    assert!(strict.contains("set u = null"), "{strict}");
}

#[test]
fn a_null_nothing_reads_after() {
    let p = program("function F takes nothing returns nothing\n    local unit u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    local location l = Location(0, 0)\n    call KillUnit(u)\n    set u = null\n    call RemoveLocation(l)\n    set l = null\n    loop\n        exitwhen u == null\n        set u = null\n    endloop\nendfunction\n", Dialect::JassVm);
    let lines: Vec<usize> = super::redundant(&p).iter().map(|d| d.line).collect();
    // Line 5's null is read by the loop's exitwhen; line 10's in a loop.
    assert_eq!(lines, vec![7], "{lines:?}");
    let p = program("function F takes nothing returns nothing\n    local unit u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    set u = null\n    call DoNothing()\n    set u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    call KillUnit(u)\n    set u = null\n    if true then\n        return\n    endif\n    call DoNothing()\nendfunction\n", Dialect::JassVm);
    let lines: Vec<usize> = super::redundant(&p).iter().map(|d| d.line).collect();
    assert_eq!(lines, vec![3, 7], "{lines:?}");
}

#[test]
fn nulls_in_loops_stay() {
    let p = program("function F takes nothing returns nothing\n    local unit u\n    local integer i = 0\n    loop\n        exitwhen i > 2\n        set u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n        call KillUnit(u)\n        if i == 1 then\n            set u = null\n        endif\n        set u = null\n        set i = i + 1\n    endloop\nendfunction\n", Dialect::JassVm);
    assert!(super::redundant(&p).is_empty());
}

/// A local a condition found null holds nothing past it.
#[test]
fn a_condition_that_found_it_null() {
    let each = |exit: &str| format!("function F takes group g returns nothing\n    local unit u\n    loop\n        set u = FirstOfGroup(g)\n        exitwhen {exit}\n        call GroupRemoveUnit(g, u)\n    endloop\nendfunction\n");
    assert!(leaks(&each("u == null")).is_empty());
    assert!(leaks(&each("null == u and true")).is_empty());
    assert!(leaks(&each("not (u != null)")).is_empty());
    // Out by the other half, it's held.
    assert_eq!(leaks(&each("u == null or IsUnitType(u, UNIT_TYPE_HERO)")).len(), 1);
    assert_eq!(leaks(&each("u != null")).len(), 1);
    let branch = |cond: &str| format!("function F takes nothing returns nothing\n    local unit u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    if {cond} then\n        return\n    endif\n    call KillUnit(u)\n    set u = null\nendfunction\n");
    assert!(leaks(&branch("u == null")).is_empty());
    assert_eq!(leaks(&branch("u != null")).len(), 1);
}
