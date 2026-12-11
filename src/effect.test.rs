use super::*;

fn effects(src: &str) -> HashMap<String, Effect> {
    let p = crate::parse_with(src, crate::Dialect::Strict).unwrap();
    Code::new(&p, Some(src), &*game()).effects
}

#[test]
fn the_games_natives_by_their_tags() {
    assert_eq!(game().effect("Sin"), Some(Effect::Pure));
    // A native its post says nothing of does anything.
    assert_eq!(game().effect("KillUnit"), Some(Effect::Write));
    // Blizzard.j's globals: set when declared with a value.
    assert_eq!(game().global_set("bj_DEGTORAD"), Some(true));
    assert_eq!(game().global_set("bj_lastCreatedUnit"), Some(true));
    // Blizzard.j's functions from their code: CosBJ only reads.
    assert!(game().effect("CosBJ").is_some_and(|e| e.droppable()), "{:?}", game().effect("CosBJ"));
}

#[test]
fn a_functions_effect_from_its_code() {
    let src = "globals\n    integer g = 0\n    integer u\nendglobals\n\
function A takes real x returns real\n    local real y = Sin(x)\n    return y * 2.\nendfunction\n\
function B takes nothing returns real\n    return A(1.) + g\nendfunction\n\
function C takes nothing returns integer\n    return u\nendfunction\n\
function D takes nothing returns nothing\n    set g = 1\nendfunction\n\
function E takes integer n returns integer\n    return E(n)\nendfunction\n\
function F takes integer n returns integer\n    local integer k\n    set k = n\n    return 10 / k\nendfunction\n\
// @effect read\nfunction G takes nothing returns nothing\n    set g = 2\nendfunction\n";
    let e = effects(src);
    let got: Vec<(&str, Effect)> = ["A", "B", "C", "D", "E", "F", "G"].iter().map(|n| (*n, e[*n])).collect();
    assert_eq!(
        got,
        vec![("A", Effect::Pure), ("B", Effect::Read), ("C", Effect::Write), ("D", Effect::Write), ("E", Effect::Write), ("F", Effect::Write), ("G", Effect::Read)]
    );
}
