use super::*;

#[test]
fn names_told_as_the_map_is_built() {
    let src = "globals\n    constant string PREFIX = \"Trig_\"\n    constant string NAME = \"Named\"\n    string changing = \"X\"\nendglobals\nfunction F takes string p returns nothing\n    local string once = \"Local\"\n    local string twice = \"A\"\n    set twice = \"B\"\n    call ExecuteFunc(\"Trig_Duel_Round_Actions\")\n    call ExecuteFunc(NAME)\n    call ExecuteFunc(once)\n    call ExecuteFunc(PREFIX + \"Duel\")\n    call ExecuteFunc(twice)\n    call ExecuteFunc(p)\n    call ExecuteFunc(changing)\nendfunction\n";
    let p = crate::parse_with(src, crate::lexer::Dialect::JassVm).unwrap();
    let c = calls(&p);
    let names: Vec<Option<&str>> = c.iter().map(|c| c.name.as_deref()).collect();
    assert_eq!(names, [Some("Trig_Duel_Round_Actions"), Some("Named"), Some("Local"), Some("Trig_Duel"), None, None, None]);
    // The literal the name is written as: where it is, quotes aside.
    let at = |s: Span| src.lines().nth(s.start_line - 1).unwrap().chars().skip(s.start_col - 1).take(s.end_col - s.start_col).collect::<String>();
    assert_eq!(at(c[0].literal.unwrap()), "Trig_Duel_Round_Actions");
    assert_eq!(at(c[1].literal.unwrap()), "Named");
    assert_eq!(c[1].literal.unwrap().start_line, 3);
    assert_eq!(at(c[2].literal.unwrap()), "Local");
    assert_eq!(c[3].literal, None);
    let mut d = Vec::new();
    check(&p, &mut d);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), [14, 15, 16]);
}

#[test]
fn what_an_untold_name_begins_and_ends_with() {
    let p = crate::parse_with("function F takes string id returns nothing\n    call ExecuteFunc(\"Race_\" + id)\n    call ExecuteFunc(id + \"_a\" + \"b\")\n    call ExecuteFunc(id)\nendfunction\n", crate::Dialect::Strict).unwrap();
    let ends: Vec<(String, String)> = super::calls(&p).into_iter().map(|c| c.ends).collect();
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(ends, [s("Race_", ""), s("", "b"), s("", "")]);
}
