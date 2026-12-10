use crate::lexer::Dialect;

const AI: &str = "native UnitAlive takes unit id returns boolean\nnative GetUnitGoldCost takes integer unitid returns integer\nfunction Helper takes nothing returns nothing\nendfunction\n";

#[test]
fn natives_as_written() {
    let n = super::natives(AI);
    assert_eq!(n.len(), 2);
    assert_eq!(n[0].line, "native UnitAlive takes unit id returns boolean");
    assert!(super::declarations(&n).functions.contains_key("UnitAlive"));
}

fn errors(src: &str) -> Vec<parser_rs::Diagnostic> {
    let p = crate::parse_with(src, Dialect::Strict).unwrap();
    super::undeclared(src, &p, &super::natives(AI))
}

#[test]
fn strict_needs_the_declaration_before_the_first_function() {
    let used = "globals\n    integer x = 0\nendglobals\nfunction F takes unit u returns boolean\n    return UnitAlive(u)\nendfunction\nfunction G takes unit u returns boolean\n    return UnitAlive(u)\nendfunction\n";
    let e = errors(used);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].line, 5);
    let fixed = parser_rs::apply_edits(used, &e[0].fix.as_ref().unwrap().edits);
    assert!(fixed.contains("endglobals\nnative UnitAlive takes unit id returns boolean\nfunction F"), "{fixed}");
    assert!(errors(&fixed).is_empty());
    let declared = "native UnitAlive takes unit id returns boolean\nfunction F takes unit u returns boolean\n    return UnitAlive(u)\nendfunction\n";
    assert!(errors(declared).is_empty());
}
