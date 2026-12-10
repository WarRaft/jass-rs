use super::*;

fn set(v: &[&str]) -> HashSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

const SRC: &str = "function Trig_A_Func001C takes nothing returns boolean
    return CountPlayersInForceBJ(udg_IGRAET) >= 1
endfunction
function Shout takes nothing returns nothing
    call BJDebugMsg(\"hi\")
endfunction
function Nothing takes integer i returns nothing
endfunction
function Trig_A_Actions takes nothing returns nothing
    local integer udg_x = 0
    if not Trig_A_Func001C() then
        call Shout()
    endif
    call Nothing(GetRandomInt(0, 1))
    call Nothing(udg_x)
endfunction
";

#[test]
fn candidates_and_mentions() {
    let p = crate::parse_with(SRC, Dialect::JassVm).unwrap();
    assert_eq!(inlinable(&p), ["Trig_A_Func001C", "Shout"]);
    // Nothing takes a parameter: not said empty (a stub), though dropped when asked.
    assert!(empty(&p).is_empty());
    assert!(called(&p).contains("Shout") && called(&p).contains("Trig_A_Func001C"));
    let m = mentions(SRC, Dialect::JassVm, &set(&["Shout", "Nothing"]));
    assert_eq!((m["Shout"], m["Nothing"]), (2, 3));
    // GetRandomInt changes the game's random state: that call can't go.
    assert_eq!(removable_calls(&p, SRC, Dialect::JassVm, &set(&["Nothing"]))["Nothing"], 1);
}

#[test]
fn inlined_and_dropped() {
    let (out, i, d) = apply(SRC, Dialect::JassVm, &set(&["Trig_A_Func001C", "Shout"]), &set(&[]));
    assert_eq!(
        out,
        "function Nothing takes integer i returns nothing
endfunction
function Trig_A_Actions takes nothing returns nothing
    local integer udg_x = 0
    if not (CountPlayersInForceBJ(udg_IGRAET) >= 1) then
        call BJDebugMsg(\"hi\")
    endif
    call Nothing(GetRandomInt(0, 1))
    call Nothing(udg_x)
endfunction
"
    );
    assert_eq!((i, d), (2, 0));
    // What reads a name a local of the caller has: not inlined.
    let shadow = "function G takes nothing returns integer\n    return x\nendfunction\nfunction H takes nothing returns integer\n    local integer x = 1\n    return G()\nendfunction\n";
    assert_eq!(apply(shadow, Dialect::JassVm, &set(&["G"]), &set(&[])).0, shadow);
    // An empty one: it and its calls that can go.
    let empty = "function E takes integer i returns nothing\nendfunction\nfunction H takes nothing returns nothing\n    call E(1)\n    call E(2) // two\nendfunction\n";
    let (out, _, d) = apply(empty, Dialect::JassVm, &set(&[]), &set(&["E"]));
    assert_eq!((out.as_str(), d), ("function E takes integer i returns nothing\nendfunction\nfunction H takes nothing returns nothing\n    call E(2) // two\nendfunction\n", 0));
    // Given as code (`function Shout`): only a call is put in, so it stays.
    let code = "function Shout takes nothing returns nothing\n    call BJDebugMsg(\"hi\")\nendfunction\nfunction H takes nothing returns nothing\n    call TriggerAddAction(CreateTrigger(), function Shout)\nendfunction\n";
    assert_eq!(apply(code, Dialect::JassVm, &set(&["Shout"]), &set(&[])).0, code);
    let both = format!("{code}function I takes nothing returns nothing\n    call Shout()\nendfunction\n");
    assert_eq!(apply(&both, Dialect::JassVm, &set(&["Shout"]), &set(&[])).0, both);
}
