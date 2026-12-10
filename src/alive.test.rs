use crate::lexer::Dialect;

fn fixed(body: &str) -> (String, usize) {
    let src = format!("function F takes unit u returns boolean\n{body}\nendfunction\n");
    let (out, n) = super::apply(&src, Dialect::JassVm);
    (out.lines().nth(1).unwrap_or_default().trim().to_string(), n)
}

#[test]
fn both_spellings_and_sides() {
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) > .405"), ("return UnitAlive(u)".into(), 1));
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) > 0.405"), ("return UnitAlive(u)".into(), 1));
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) >= 0.4050"), ("return UnitAlive(u)".into(), 1));
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) < .405"), ("return not UnitAlive(u)".into(), 1));
    assert_eq!(fixed("    return 0.405 >= GetUnitStateSwap(UNIT_STATE_LIFE, u)"), ("return not UnitAlive(u)".into(), 1));
    assert_eq!(fixed("    return .405 < GetUnitState(GetTriggerUnit(), UNIT_STATE_LIFE)"), ("return UnitAlive(GetTriggerUnit())".into(), 1));
}

#[test]
fn only_that_number() {
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) > 0").1, 0);
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) > .4").1, 0);
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_MANA) > .405").1, 0);
}

#[test]
fn not_in_parentheses_where_it_binds_looser() {
    assert_eq!(fixed("    return IsUnitType(u, UNIT_TYPE_HERO) and GetUnitState(u, UNIT_STATE_LIFE) <= .405").0, "return IsUnitType(u, UNIT_TYPE_HERO) and not UnitAlive(u)");
    assert_eq!(fixed("    return GetUnitState(u, UNIT_STATE_LIFE) < .405 == false").0, "return (not UnitAlive(u)) == false");
}

#[test]
fn warned() {
    let p = crate::parse_with("function F takes unit u returns boolean\n    return GetUnitState(u, UNIT_STATE_LIFE) > .405\nendfunction\n", Dialect::Strict).unwrap();
    let d = crate::lint(&p);
    assert!(d.iter().any(|d| d.rule == parser_rs::rule::LIFE_405 && d.line == 2), "{d:?}");
}
