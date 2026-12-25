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
    // `twice` holds "A" or "B": one of those, no error; `changing`, a
    // global, is the project's to say.
    assert_eq!(c[4].either, ["A", "B"]);
    assert_eq!((c[5].global.as_deref(), c[6].global.as_deref()), (None, Some("changing")));
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), [15]);
    let a = assignments(&p);
    assert_eq!(a, [("changing".to_string(), Some("X".to_string()))]);
}

#[test]
fn what_globals_are_given() {
    let src = "globals\n    string On = \"A\"\n    string Off\n    string array Many\nendglobals\nfunction F takes string Off returns nothing\n    local string On\n    set On = I2S(1)\n    set Off = I2S(2)\nendfunction\nfunction G takes nothing returns nothing\n    set On = \"B\" + \"C\"\n    set Off = I2S(3)\n    set Many[1] = I2S(4)\nendfunction\n";
    let p = crate::parse_with(src, crate::lexer::Dialect::VJass).unwrap();
    let a = assignments(&p);
    let s = |n: &str, v: Option<&str>| (n.to_string(), v.map(String::from));
    assert_eq!(a, [s("On", Some("A")), s("On", Some("BC")), s("Off", None), s("Many", None)]);
}

#[test]
fn names_of_functions_and_methods_and_locals_set_in_branches() {
    let src = "struct S
    static method m takes nothing returns nothing
    endmethod
endstruct
function G takes nothing returns nothing
endfunction
function F takes boolean b returns nothing
    local string s
    local string t = \"X\"
    if b then
        set s = \"A\"
    else
        set s = G.name
    endif
    set t = I2S(1)
    call ExecuteFunc(S.m.name)
    call ExecuteFunc(G.name)
    call ExecuteFunc(s)
    call ExecuteFunc(t)
    call ExecuteFunc(\"s__S_m\")
endfunction
";
    let p = crate::parse_with(src, crate::lexer::Dialect::VJass).unwrap();
    let c = calls(&p);
    let names: Vec<Option<&str>> = c.iter().map(|c| c.name.as_deref()).collect();
    assert_eq!(names, [Some("s__S_m"), Some("G"), None, None, Some("s__S_m")]);
    assert_eq!(c[2].either, ["A", "G"]);
    // `t` is set to what's told only as the game runs.
    assert!(c[3].either.is_empty());
    let mut d = Vec::new();
    check(&p, &mut d);
    assert_eq!(d.iter().map(|d| d.line).collect::<Vec<_>>(), [19]);
}

#[test]
fn what_an_untold_name_begins_and_ends_with() {
    let p = crate::parse_with("function F takes string id returns nothing\n    call ExecuteFunc(\"Race_\" + id)\n    call ExecuteFunc(id + \"_a\" + \"b\")\n    call ExecuteFunc(id)\nendfunction\n", crate::Dialect::Strict).unwrap();
    let ends: Vec<(String, String)> = super::calls(&p).into_iter().map(|c| c.ends).collect();
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(ends, [s("Race_", ""), s("", "b"), s("", "")]);
}

/// A field's values (any struct's of the name, its elements' too), and what
/// calls by it; `null` calls nothing.
#[test]
fn what_fields_are_given() {
    let src = "struct Spell\n    string onEnd = null\n    string onLoop\n    string array on[4]\n    method end takes nothing returns nothing\n        call ExecuteFunc(this.onEnd)\n        call ExecuteFunc(onLoop)\n        call ExecuteFunc(this.on[1])\n        set onLoop = I2S(1)\n    endmethod\nendstruct\nfunction F takes Spell s returns nothing\n    set s.onEnd = \"Ended\"\n    set s.on[2] = \"Two\"\nendfunction\n";
    let p = crate::parse_with(src, crate::lexer::Dialect::VJass).unwrap();
    let c = calls(&p);
    assert_eq!(c.iter().map(|c| c.global.as_deref()).collect::<Vec<_>>(), [Some(".onEnd"), Some(".onLoop"), Some(".on")]);
    let a = assignments(&p);
    let of = |n: &str| a.iter().filter(|(k, _)| k == n).map(|(_, v)| v.as_deref()).collect::<Vec<_>>();
    assert_eq!(of(".onEnd"), [Some(""), Some("Ended")]);
    assert_eq!(of(".onLoop"), [None]);
    assert_eq!(of(".on"), [Some("Two")]);
    let mut d = Vec::new();
    check(&p, &mut d);
    assert!(d.is_empty());
}
