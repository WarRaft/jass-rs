use crate::lexer::Dialect;

fn fixed(body: &str) -> (String, usize) {
    let src = format!("globals\n    boolean g = false\n    unit gu = null\nendglobals\nfunction B takes nothing returns boolean\n    return true\nendfunction\nfunction F takes unit u, boolean b returns boolean\n    local boolean l = b\n{body}\nendfunction\n");
    let (out, n) = super::apply(&src, Dialect::JassVm);
    (out.lines().nth(9).unwrap_or_default().trim().to_string(), n)
}

#[test]
fn true_false_and_null() {
    assert_eq!(fixed("    return b == true"), ("return b".into(), 1));
    assert_eq!(fixed("    return b != false"), ("return b".into(), 1));
    assert_eq!(fixed("    return b == false"), ("return not b".into(), 1));
    assert_eq!(fixed("    return b != true"), ("return not b".into(), 1));
    assert_eq!(fixed("    return true == l"), ("return l".into(), 1));
    assert_eq!(fixed("    return l != null"), ("return l".into(), 1));
    assert_eq!(fixed("    return g == null"), ("return not g".into(), 1));
    assert_eq!(fixed("    return B() != null"), ("return B()".into(), 1));
    assert_eq!(fixed("    return IsUnitType(u, UNIT_TYPE_HERO) == true"), ("return IsUnitType(u, UNIT_TYPE_HERO)".into(), 1));
}

#[test]
fn handles_against_null_kept() {
    assert_eq!(fixed("    return u != null").1, 0);
    assert_eq!(fixed("    return gu == null").1, 0);
    assert_eq!(fixed("    return GetTriggerUnit() == null").1, 0);
}

#[test]
fn the_editors_conditions() {
    // Last Guards' Trig__PortalCheckBot_Conditions, as the World Editor wrote it.
    assert_eq!(
        fixed("    return (IsUnitType(GetEnteringUnit(), UNIT_TYPE_HERO) and IsUnitIllusion(GetTriggerUnit()) == false) != null").0,
        "return (IsUnitType(GetEnteringUnit(), UNIT_TYPE_HERO) and not IsUnitIllusion(GetTriggerUnit()))"
    );
    assert_eq!(fixed("    if b == true and (l == false) then\n        return true\n    endif\n    return false").0, "if b and not l then");
}

#[test]
fn parentheses_where_needed() {
    assert_eq!(fixed("    return (b == l) == false").0, "return not (b == l)");
    assert_eq!(fixed("    return b == l == false").0, "return not (b == l)");
    assert_eq!(fixed("    return (b == false) == l").0, "return (not b) == l");
    assert_eq!(fixed("    return not (b == l == true)").0, "return not (b == l)");
    assert_eq!(fixed("    return (b and l) == true").0, "return (b and l)");
    assert_eq!(fixed("    return (b == true) != false").0, "return b");
}

#[test]
fn warned() {
    let p = crate::parse_with("function F takes boolean b returns boolean\n    return b == true\nendfunction\n", Dialect::Strict).unwrap();
    let d = crate::lint(&p);
    assert!(d.iter().any(|d| d.rule == parser_rs::rule::BOOLEAN_COMPARE && d.line == 2), "{d:?}");
}
