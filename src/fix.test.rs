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
    let src = "function F takes nothing returns nothing\n    local integer i = 0\n    set i = 1\n    call G(i)\nendfunction\n";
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
    let src = "function F takes nothing returns nothing\n    local integer i = 0\n    set i = 1\n    call G(i)\n    debug call F()\nendfunction\nfunction G takes integer a returns nothing\nendfunction\n";
    let out = all(src, Dialect::JassVm);
    assert_eq!(out.text, "function F\n    integer i = 0\n    i = 1\n    G(i)\n    debug call F()\nendfunction\nfunction G takes integer a\nendfunction\n");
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
    // A call that changes something (a native no post says is read), a
    // local perhaps unset, a division by what may be zero, a global read
    // that may be unset.
    let src = "globals\n    integer u\nendglobals\nfunction F takes integer d returns nothing\n    local integer k\n    local unit a = CreateUnit(Player(0), 'hfoo', 0., 0., 0.)\n    local integer b = k\n    local integer c = 1 / d\n    local integer e = u\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn an_unused_local_whose_value_reads_goes() {
    // What it calls worked out from its code; a parameter is always set;
    // its comment stays where it was.
    let src = "function G takes integer x returns integer\n    return x * 2\nendfunction\nfunction F takes integer d returns nothing\n    local integer a = G(d)\n    local real s = Sin(I2R(d)) // why\n    // above\n    local integer b = d / 2\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function G takes integer x returns integer\n    return x * 2\nendfunction\nfunction F takes integer d returns nothing\n    // why\n    // above\nendfunction\n");
}

#[test]
fn a_value_nothing_reads_goes_then_its_local() {
    let src = "function F takes integer d returns integer\n    local integer a = 0\n    local integer used = 1\n    set a = d + 1\n    if d > 0 then\n        set a = a + 1\n        set d = 5\n    endif\n    set used = used + d\n    return used\nendfunction\n";
    let out = all(src, Dialect::Strict);
    assert_eq!(out.text, "function F takes integer d returns integer\n    local integer used = 1\n    if d > 0 then\n        set d = 5\n    endif\n    set used = used + d\n    return used\nendfunction\n");
}

#[test]
fn a_value_set_by_a_call_that_does_something_leaves_the_call() {
    let src = "function F takes nothing returns nothing\n    local unit u\n    set u = CreateUnit(Player(0), 'hfoo', 0., 0., 0.)\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function F takes nothing returns nothing\n    call CreateUnit(Player(0), 'hfoo', 0., 0., 0.)\nendfunction\n");
}

#[test]
fn a_members_name_isnt_the_local() {
    let src = "struct S\n    integer x\n    method m takes nothing returns nothing\n        local integer x = 0\n        set this.x = 1\n    endmethod\nendstruct\n";
    assert!(!text(src, Dialect::VJass).contains("integer x = 0"));
    // `this` may be meant by a bare member: stays.
    let src = "struct S\n    integer x\n    static method m takes nothing returns nothing\n        local S this = 1\n        set x = 1\n    endmethod\nendstruct\n";
    assert!(text(src, Dialect::VJass).contains("S this = 1"));
    // Not named, in a method: gone.
    let src = "struct S\n    method m takes nothing returns nothing\n        local integer y\n    endmethod\nendstruct\n";
    assert_eq!(text(src, Dialect::VJass), "struct S\n    method m\n    endmethod\nendstruct\n");
}

#[test]
fn a_handles_nulling_goes_only_with_its_local() {
    // Kept: the unit is read, the null lets its id go.
    let src = "function F takes unit a returns nothing\n    local unit u = a\n    call KillUnit(u)\n    set u = null\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
    // Read by nothing: the local, its value and its nulling go.
    let src = "function F takes unit a returns nothing\n    local unit u = a\n    set u = null\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function F takes unit a returns nothing\nendfunction\n");
}

#[test]
fn an_empty_then_turns_its_condition_round() {
    // The user's: the inner empty if goes, then the outer's != turns ==.
    let src = "function F takes unit order returns integer\n    local integer orderId = GetUnitTypeId(order)\n    if orderId != 0 then\n    else\n        set orderId = GetUnitPointValue(order)\n        if orderId != 0 then\n        endif\n    endif\n    return orderId\nendfunction\n";
    let out = all(src, Dialect::Strict);
    assert_eq!(out.text, "function F takes unit order returns integer\n    local integer orderId = GetUnitTypeId(order)\n    if orderId == 0 then\n        set orderId = GetUnitPointValue(order)\n    endif\n    return orderId\nendfunction\n");
    assert_eq!(out.counts, vec![("empty-if", 1), ("empty-then", 1)]);
}

#[test]
fn an_empty_then_of_reals_or_and_or_gets_not() {
    // `==` of reals isn't `!=`'s opposite (an epsilon); `and` binds looser
    // than `or`, so the whole condition goes in parentheses.
    let src = "function F takes real r, boolean a, boolean b, boolean c returns nothing\n    if r == 0.0 then\n    else\n        call F(r, a, b, c)\n    endif\n    if a and b or c then\n    else\n        call F(r, a, b, c)\n    endif\n    if not a then\n    else\n        call F(r, a, b, c)\n    endif\nendfunction\n";
    assert_eq!(
        text(src, Dialect::Strict),
        "function F takes real r, boolean a, boolean b, boolean c returns nothing\n    if not (r == 0.0) then\n        call F(r, a, b, c)\n    endif\n    if not (a and b or c) then\n        call F(r, a, b, c)\n    endif\n    if a then\n        call F(r, a, b, c)\n    endif\nendfunction\n"
    );
}

#[test]
fn integers_compared_turn_their_operator() {
    let src = "function F takes integer i returns nothing\n    if i < 3 then\n    else\n        call F(i)\n    endif\n    if i >= GetPlayers() then\n    else\n        call F(i)\n    endif\nendfunction\n";
    assert_eq!(
        text(src, Dialect::Strict),
        "function F takes integer i returns nothing\n    if i >= 3 then\n        call F(i)\n    endif\n    if i < GetPlayers() then\n        call F(i)\n    endif\nendfunction\n"
    );
}

#[test]
fn an_empty_if_that_does_something_stays() {
    // Its condition calls what changes the game, or a comment's in it.
    let src = "function F takes unit u returns nothing\n    if UnitAddAbility(u, 'A000') then\n    endif\n    if u != null then\n        // later\n    endif\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn an_empty_if_reading_an_array_by_a_counter_goes() {
    // `lop` only counts up from 0: never negative, so `u[lop]` only reads
    // (a negative index reads outside the array: the game crashes).
    let src = "function F takes nothing returns nothing\n    local unit array u\n    local integer lop = 0\n    loop\n        exitwhen lop > 4\n        set lop = lop + 1\n        if GetUnitState(u[lop], UNIT_STATE_LIFE) < .405 then\n        endif\n    endloop\nendfunction\n";
    // Then `u`, named nowhere else, goes too.
    assert_eq!(text(src, Dialect::Strict), "function F takes nothing returns nothing\n    local integer lop = 0\n    loop\n        exitwhen lop > 4\n        set lop = lop + 1\n    endloop\nendfunction\n");
}

#[test]
fn an_empty_if_reading_an_array_by_what_may_be_negative_stays() {
    // A parameter, a local once set to -1, one counting down.
    let src = "function F takes integer i returns nothing\n    local unit array u\n    local integer a = 0\n    local integer b = 5\n    set a = -1\n    set b = b - 1\n    if GetUnitState(u[i], UNIT_STATE_LIFE) < .405 then\n    endif\n    if GetUnitState(u[a], UNIT_STATE_LIFE) < .405 then\n    endif\n    if GetUnitState(u[b], UNIT_STATE_LIFE) < .405 then\n    endif\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn parentheses_round_operands_of_and_go_without_joining_words() {
    let src = "globals\n    rect r = null\nendglobals\nfunction F takes real x, real y returns boolean\n    if(GetRectMinX(r) <= x)and(x <= GetRectMaxX(r))and(GetRectMinY(r) <= y)and(y <= GetRectMaxY(r))then\n        return true\n    endif\n    return (x < y) or (y < x and x > 0)\nendfunction\n";
    assert_eq!(
        fix(src, Dialect::Strict, |k| k.name != "condition-chain").text,
        "globals\n    rect r = null\nendglobals\nfunction F takes real x, real y returns boolean\n    if GetRectMinX(r) <= x and x <= GetRectMaxX(r) and GetRectMinY(r) <= y and y <= GetRectMaxY(r) then\n        return true\n    endif\n    return x < y or (y < x and x > 0)\nendfunction\n"
    );
}

#[test]
fn parentheses_that_change_the_meaning_stay() {
    // `and` binds looser than `or`; `not` tighter than a comparison.
    let src = "function F takes boolean a, boolean b, boolean c returns boolean\n    if (a and b) or c then\n        return not (a == b)\n    endif\n    return a\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn an_empty_then_after_if_with_no_space() {
    let src = "function F takes real x, real y returns nothing\n    if(0 <= x)and(x <= 1)then\n    else\n        call KillUnit(null)\n    endif\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function F takes real x, real y returns nothing\n    if not (0 <= x and x <= 1) then\n        call KillUnit(null)\n    endif\nendfunction\n");
}

#[test]
fn parentheses_round_a_chain_of_or_in_or_go() {
    let src = "function F takes integer id, boolean a, boolean b, boolean c returns boolean\n    if ((a or b) or (id == 1 or id == 2)) and id != 3 then\n        return a and (b and c)\n    endif\n    return a or (b and c) or (a or c) and b\nendfunction\n";
    assert_eq!(
        text(src, Dialect::Strict),
        "function F takes integer id, boolean a, boolean b, boolean c returns boolean\n    if a or b or id == 1 or id == 2 and id != 3 then\n        return a and b and c\n    endif\n    return a or (b and c) or a or c and b\nendfunction\n"
    );
}

#[test]
fn parentheses_round_what_binds_tighter_go() {
    let src = "function F takes real x, real y, real xt, real yt returns real\n    local real a = ((xt - x) * (xt - x)) + ((yt - y) * (yt - y))\n    local real b = x - (y - xt)\n    local real c = (x - y) - xt\n    local real d = x * (y + xt)\n    local real e = -(x * y)\n    local real f = x / (y * xt)\n    return SquareRoot(((xt - x) * (xt - x)) + ((yt - y) * (yt - y))) + a + b + c + d + e + f\nendfunction\n";
    assert_eq!(
        text(src, Dialect::Strict),
        "function F takes real x, real y, real xt, real yt returns real\n    local real a = (xt - x) * (xt - x) + (yt - y) * (yt - y)\n    local real b = x - (y - xt)\n    local real c = x - y - xt\n    local real d = x * (y + xt)\n    local real e = -(x * y)\n    local real f = x / (y * xt)\n    return SquareRoot((xt - x) * (xt - x) + (yt - y) * (yt - y)) + a + b + c + d + e + f\nendfunction\n"
    );
}

#[test]
fn actions_at_lines() {
    let src = "function F takes nothing returns nothing\n    if (1 < 2) then\n        call F()\n    else\n    endif\n    if (2 < 3) then\n        call F()\n    endif\nendfunction\n";
    let names = |from, to| actions(src, Dialect::Strict, |_| true, from, to).iter().map(|a| a.kind.name).collect::<Vec<_>>();
    // Line 2: its parentheses; line 4: the empty else; line 6 the second if's.
    assert_eq!(names(2, 2), vec!["redundant-parentheses"]);
    assert_eq!(names(4, 4), vec!["empty-else"]);
    // Over lines: one action a fix, all its places there.
    assert_eq!(names(1, 9), vec!["empty-else", "redundant-parentheses"]);
    let both = actions(src, Dialect::Strict, |_| true, 1, 9).into_iter().find(|a| a.kind.name == "redundant-parentheses").unwrap();
    assert_eq!(apply_edits(src, &both.edits), src.replace("(1 < 2)", "1 < 2").replace("(2 < 3)", "2 < 3"));
    let a = &actions(src, Dialect::Strict, |_| true, 6, 6)[0];
    assert_eq!(apply_edits(src, &a.edits), src.replace("if (2 < 3) then", "if 2 < 3 then"));
    // Off: none.
    assert!(actions(src, Dialect::Strict, |k| k.name != "redundant-parentheses", 2, 2).is_empty());
}

#[test]
fn every_fix_has_a_title() {
    assert!(FIXES.iter().all(|k| k.title() != k.does), "{:?}", FIXES.iter().filter(|k| k.title() == k.does).map(|k| k.name).collect::<Vec<_>>());
}

/// A local set where both ways of an if set it is set after: what reads
/// it can go; a local only set goes with its sets, one place.
#[test]
fn set_on_every_way_and_only_set() {
    let src = "function F takes boolean b returns nothing\n    local real x\n    local real d\n    if b then\n        set x = 1.\n    else\n        set x = 2.\n    endif\n    set d = SquareRoot(x * x)\n    call BJDebugMsg(R2S(x))\nendfunction\n";
    let text = Text::new(src);
    assert_eq!(places("unused-set", src, &text, Dialect::JassVm).len(), 1);
    let local = places("unused-local", src, &text, Dialect::JassVm);
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].gone, vec![3, 9]);
    let out = fix(src, Dialect::JassVm, |_| true);
    assert!(!out.text.contains(" d"), "{}", out.text);
    // No else: x perhaps unset, its read may stop the thread.
    let src = "function F takes boolean b returns nothing\n    local real x\n    local real d\n    if b then\n        set x = 1.\n    endif\n    set d = SquareRoot(x * x)\nendfunction\n";
    assert!(places("unused-set", src, &Text::new(src), Dialect::JassVm).is_empty());
    assert!(places("unused-local", src, &Text::new(src), Dialect::JassVm).is_empty());
}

#[test]
fn jass_vm_loses_globals_and_endglobals() {
    let src = "globals\n    force udg_IGRAET = null\n    // the waves\n    constant integer WAVES = 3\n    integer array udg_PreD_Dop\nendglobals\nfunction F\n    udg_IGRAET = null\nendfunction\n";
    let out = all(src, Dialect::JassVm);
    assert_eq!(out.text, "force udg_IGRAET = null\n// the waves\nconstant integer WAVES = 3\ninteger array udg_PreD_Dop\nfunction F\n    udg_IGRAET = null\nendfunction\n");
    assert_eq!(out.counts, vec![("redundant-globals", 1)]);
    // Strict JASS needs them; a comment on their line keeps them.
    assert_eq!(text(src, Dialect::Strict), src);
    let noted = "globals // the map's\n    integer a = 0\nendglobals\n";
    assert_eq!(text(noted, Dialect::JassVm), noted);
}

#[test]
fn what_the_project_finds_unused_is_removed() {
    let src = "globals\n    integer used = 0\n    integer lonely = 0\n    group made = CreateGroup()\n    real calm = 1.5\nendglobals\n// says hi\nfunction Gone takes nothing returns nothing\n    call BJDebugMsg(\"hi\")\nendfunction\nfunction Kept\n    used = 1\nendfunction\n";
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<std::collections::HashSet<_>>();
    let (out, g, f) = remove(src, Dialect::JassVm, &names(&["lonely", "made", "calm"]), &names(&["Gone"]));
    // CreateGroup makes something: its global stays.
    assert_eq!(out, "globals\n    integer used = 0\n    group made = CreateGroup()\nendglobals\n// says hi\nfunction Kept\n    used = 1\nendfunction\n");
    assert_eq!((g, f), (2, 1));
}

/// Only `condition-chain` made.
fn chain(src: &str, dialect: Dialect) -> String {
    fix(src, dialect, |k| k.name == "condition-chain").text
}

#[test]
fn world_editors_and_condition_is_one_return() {
    // `if not (C) then return false`: C holds (`not (not x)` is `not x`); `return true` last dropped.
    let src = "function C takes nothing returns boolean\n    if not (not udg_Override) then\n        return false\n    endif\n    if not (GetUnitTypeId(u) != 0x68666F6F) then\n        return false\n    endif\n    if not (IsUnitAlly(u, p)) then\n        return false\n    endif\n    return true\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), "function C takes nothing returns boolean\n    return (not udg_Override) and (GetUnitTypeId(u) != 0x68666F6F) and (IsUnitAlly(u, p))\nendfunction\n");
    assert_eq!(text(src, Dialect::Strict), "function C takes nothing returns boolean\n    return not udg_Override and GetUnitTypeId(u) != 0x68666F6F and IsUnitAlly(u, p)\nendfunction\n");
    // A guard returning false whose condition isn't `not`: turned round.
    let src = "function C takes integer i, real r returns boolean\n    if i != 3 then\n        return false\n    endif\n    if r < 1. then\n        return false\n    endif\n    if IsUnitAlly(u, p) then\n        return false\n    endif\n    return true\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), "function C takes integer i, real r returns boolean\n    return i == 3 and not (r < 1.) and not IsUnitAlly(u, p)\nendfunction\n");
}

#[test]
fn world_editors_or_condition_is_one_return() {
    let src = "function C takes nothing returns boolean\n    if (a == 1) then\n        return true\n    endif\n    if (b) then\n        return true\n    endif\n    return false\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), "function C takes nothing returns boolean\n    return (a == 1) or (b)\nendfunction\n");
    // Its parentheses are redundant-parentheses' to take off.
    assert_eq!(text(src, Dialect::Strict), "function C takes nothing returns boolean\n    return a == 1 or b\nendfunction\n");
}

#[test]
fn an_and_in_an_or_keeps_its_meaning() {
    // `or` binds tighter than `and`: `x or (y and z)` needs them, `not x and (y or z)` not.
    let src = "function C takes nothing returns boolean\n    if (x) then\n        return true\n    endif\n    if not (y) then\n        return false\n    endif\n    return z\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), "function C takes nothing returns boolean\n    return (x) or ((y) and z)\nendfunction\n");
    assert_eq!(text(src, Dialect::Strict), "function C takes nothing returns boolean\n    return x or (y and z)\nendfunction\n");
    let src = "function C takes nothing returns boolean\n    if not (x) then\n        return false\n    endif\n    if (y) then\n        return true\n    endif\n    return z\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function C takes nothing returns boolean\n    return x and y or z\nendfunction\n");
}

#[test]
fn reals_compared_are_wrapped_not_turned() {
    let src = "function C takes real r returns boolean\n    if not (r < 1.) then\n        return false\n    endif\n    if not (r != 2.) then\n        return false\n    endif\n    return true\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), "function C takes real r returns boolean\n    return (r < 1.) and (r != 2.)\nendfunction\n");
}

#[test]
fn a_commented_chain_stays() {
    let src = "function C takes nothing returns boolean\n    // why\n    if not (x) then\n        return false\n    endif\n    return true\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), src);
}

#[test]
fn doubled_parentheses_go_one_pair_at_a_time() {
    // Both at once would make `not ((a and b))` `not a and b`.
    let src = "function F takes boolean a, boolean b returns boolean\n    if ((a == b)) then\n        return not ((a and b))\n    endif\n    return false\nendfunction\n";
    let fixed = fix(src, Dialect::Strict, |k| k.name == "redundant-parentheses");
    assert_eq!(fixed.text, "function F takes boolean a, boolean b returns boolean\n    if a == b then\n        return not (a and b)\n    endif\n    return false\nendfunction\n");
}

/// Only `wrapper-call` made (and the parentheses it leaves taken off).
fn operator(src: &str, outside: &[Wrapper]) -> String {
    fix_with(src, Dialect::JassVm, |k| k.name == "wrapper-call" || k.name == "redundant-parentheses", outside).text
}

/// The wrappers of `src` (a Blizzard.j of the test's).
fn wrappers(src: &str) -> Vec<Wrapper> {
    wrappers_of(&crate::parse_with(src, Dialect::JassVm).unwrap().items, src)
}

#[test]
fn a_function_of_operators_is_called_as_its_operators() {
    // Blizzard.j's, from its body: not by name.
    let blizzard = "function GetBooleanAnd takes boolean valueA, boolean valueB returns boolean\n    return valueA and valueB\nendfunction\nfunction GetBooleanOr takes boolean valueA, boolean valueB returns boolean\n    return valueA or valueB\nendfunction\nfunction Twice takes integer a returns integer\n    return a + a\nendfunction\nfunction Sub takes integer a, integer b returns integer\n    return b - a\nendfunction\n";
    let ops = wrappers(blizzard);
    let names: Vec<&str> = ops.iter().map(|o| o.name.as_str()).collect();
    // A parameter twice, or out of order: wrappers too (each call says).
    assert_eq!(names, ["GetBooleanAnd", "GetBooleanOr", "Twice", "Sub"]);
    let src = "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction F takes nothing returns boolean\n    return GetBooleanAnd(not a, GetBooleanOr(b, i == 1))\nendfunction\n";
    // `or` binds tighter than `and`: the inner one needs none.
    assert_eq!(operator(src, &ops), "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction F takes nothing returns boolean\n    return not a and b or i == 1\nendfunction\n");
    let src = "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction F takes nothing returns boolean\n    return GetBooleanOr(a, GetBooleanAnd(b, c))\nendfunction\n";
    assert_eq!(operator(src, &ops), "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction F takes nothing returns boolean\n    return a or (b and c)\nendfunction\n");
    // One it might not evaluate changing the game: kept.
    let src = "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction F takes nothing returns boolean\n    return GetBooleanAnd(a, UnitAddAbility(u, 'A000'))\nendfunction\n";
    assert_eq!(operator(src, &ops), src);
    // The file's own one, found the same way.
    let src = "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction Both takes boolean x, boolean y returns boolean\n    return x and y\nendfunction\nfunction F takes nothing returns boolean\n    return Both(a, b)\nendfunction\n";
    assert_eq!(operator(src, &[]), "boolean a = false\nboolean b = false\nboolean c = false\ninteger i = 0\nunit u = null\nfunction Both takes boolean x, boolean y returns boolean\n    return x and y\nendfunction\nfunction F takes nothing returns boolean\n    return a and b\nendfunction\n");
}


#[test]
fn a_wrapper_is_called_as_what_it_passes_on() {
    // Blizzard.j's, from their bodies: not by name.
    let blizzard = "function SetDestructableInvulnerableBJ takes destructable d, boolean flag returns nothing\n    call SetDestructableInvulnerable(d, flag)\nendfunction\nfunction ShowImageBJ takes boolean flag, image whichImage returns nothing\n    call ShowImage(whichImage, flag)\nendfunction\nfunction SinBJ takes real degrees returns real\n    return Sin(degrees * bj_DEGTORAD)\nendfunction\nfunction TriggerRegisterTimerEventPeriodic takes trigger trig, real timeout returns event\n    return TriggerRegisterTimerEvent(trig, timeout, true)\nendfunction\nfunction Twice takes integer a returns integer\n    return a + a\nendfunction\nfunction Ident takes real r returns real\n    return r\nendfunction\nfunction Lots takes nothing returns nothing\n    call A()\n    call B()\nendfunction\n";
    let ws = wrappers(blizzard);
    let names: Vec<&str> = ws.iter().map(|o| o.name.as_str()).collect();
    // What computes more (SinBJ) is a function of its own.
    assert_eq!(names, ["SetDestructableInvulnerableBJ", "ShowImageBJ", "TriggerRegisterTimerEventPeriodic", "Twice", "Ident"]);
    let head = "constant real bj_DEGTORAD = 0.017\ndestructable d = null\nimage m = null\ntrigger t = null\nreal x = 0\ninteger n = 0\n";
    let fixed = |body: &str| operator(&format!("{head}function F takes nothing returns nothing\n{body}\nendfunction\n"), &ws);
    let same = |body: &str| format!("{head}function F takes nothing returns nothing\n{body}\nendfunction\n");
    let fixed_with = |ws: &[Wrapper], body: &str| operator(&format!("{head}function F takes nothing returns nothing\n{body}\nendfunction\n"), ws);
    // A call: the native's, in order.
    assert_eq!(fixed("    SetDestructableInvulnerableBJ(GetEnumDestructable(), true)"), same("    SetDestructableInvulnerable(GetEnumDestructable(), true)"));
    // Turned round: literals and globals read can be.
    assert_eq!(fixed("    ShowImageBJ(true, m)"), same("    ShowImage(m, true)"));
    // An integer where a real goes: a call's argument converts it the same.
    assert_eq!(fixed("    x = SinBJ(90)"), same("    x = SinBJ(90)"));
    assert_eq!(fixed("    TriggerRegisterTimerEventPeriodic(t, 2)"), same("    TriggerRegisterTimerEvent(t, 2, true)"));
    // A value given back alone: an integer stays one, kept.
    assert_eq!(fixed("    x = Ident(n) / 2"), same("    x = Ident(n) / 2"));
    // Used twice: a literal or a local only.
    assert_eq!(fixed("    n = Twice(3)"), same("    n = 3 + 3"));
    assert_eq!(fixed("    n = Twice(GetRandomInt(0, 1))"), same("    n = Twice(GetRandomInt(0, 1))"));
    // Turned round, the first changing the game and the second reading it: kept.
    assert_eq!(fixed("    ShowImageBJ(UnitAddAbility(null, 'A000'), CreateImage(\"\", 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))"), same("    ShowImageBJ(UnitAddAbility(null, 'A000'), CreateImage(\"\", 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))"));
    // A local of the wrapper's global's name where it's called: kept.
    let ws = wrappers("function GetLastCreatedImage takes nothing returns image\n    return m\nendfunction\n");
    assert_eq!(operator(&format!("{head}function F takes nothing returns nothing\n    image m = null\n    ShowImage(GetLastCreatedImage(), true)\nendfunction\n"), &ws), format!("{head}function F takes nothing returns nothing\n    image m = null\n    ShowImage(GetLastCreatedImage(), true)\nendfunction\n"));
    assert_eq!(fixed_with(&ws, "    ShowImage(GetLastCreatedImage(), true)"), same("    ShowImage(m, true)"));
}

#[test]
fn world_editors_parenthesised_not_comes_off_once() {
    // World Editor's own: `if ( not ( C ) ) then return false`: C, not `not ( not ( C ) )`.
    let src = "function C takes nothing returns boolean\n    if ( not ( GetUnitTypeId(GetTriggerUnit()) == 'e001' ) ) then\n        return false\n    endif\n    if ( not ( udg_On ) ) then\n        return false\n    endif\n    return true\nendfunction\n";
    assert_eq!(chain(src, Dialect::Strict), "function C takes nothing returns boolean\n    return ( GetUnitTypeId(GetTriggerUnit()) == 'e001' ) and ( udg_On )\nendfunction\n");
    assert_eq!(text(src, Dialect::Strict), "function C takes nothing returns boolean\n    return GetUnitTypeId(GetTriggerUnit()) == 'e001' and udg_On\nendfunction\n");
    // And as empty-then turns an if round.
    let src = "function F takes nothing returns nothing\n    if ( not ( udg_On ) ) then\n    else\n        call KillUnit(null)\n    endif\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function F takes nothing returns nothing\n    if udg_On then\n        call KillUnit(null)\n    endif\nendfunction\n");
}

#[test]
fn a_boolean_negated_twice_is_itself() {
    // What condition-chain once wrote of World Editor's conditions.
    let src = "function C takes integer a returns boolean\n    return not ( not ( a == 1 ) ) and not not udg_On or not (not (not udg_Off))\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), "function C takes integer a returns boolean\n    return a == 1 and udg_On or not udg_Off\nendfunction\n");
}

/// What JassHelper leaves of an empty `onPeriodic`: its arguments read
/// from globals it always sets.
#[test]
fn jasshelpers_arguments_unread_go() {
    let src = "globals\n    integer f__arg_this\nendglobals\nfunction A takes nothing returns boolean\nlocal integer this=f__arg_this\n    return true\nendfunction\n";
    assert!(!text(src, Dialect::Strict).contains("local"));
}

/// A local nothing reads, its value a call that does something: the call
/// stays alone, its null goes.
#[test]
fn an_unread_local_leaves_its_call() {
    let src = "function Make takes nothing returns unit\n    return CreateUnit(Player(0), 'hfoo', 0., 0., 0.)\nendfunction\nfunction F takes boolean b returns nothing\n    local unit u\n    if b then\n        set u = Make() // one\n    endif\n    set u = null\nendfunction\n";
    let out = text(src, Dialect::Strict);
    assert!(out.ends_with("returns nothing\n    if b then\n        call Make() // one\n    endif\nendfunction\n"), "{out}");
    // Declared with it: a call before another local isn't JASS.
    let src = "native Make takes nothing returns unit\nfunction F takes nothing returns integer\n    local unit u = Make()\n    local integer i = 1\n    return i\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
    let src = "native Make takes nothing returns unit\nfunction F takes nothing returns nothing\n    local unit u = Make()\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src.replace("local unit u =", "call"));
    // A value that only may stop the thread: not a call for nothing.
    let src = "globals\n    integer array m\nendglobals\nfunction R takes integer a returns integer\n    return m[a]\nendfunction\nfunction F takes integer a returns nothing\n    local integer v = R(a)\nendfunction\n";
    assert_eq!(text(src, Dialect::Strict), src);
}

#[test]
fn a_fix_never_takes_a_comment_out() {
    // An empty else with a comment in it stays; the one without goes.
    let src = "function F takes boolean b returns nothing\n    if b then\n        call DoNothing()\n    else\n        // later: the other side\n    endif\n    if b then\n        call DoNothing()\n    else\n    endif\nendfunction\n";
    let out = fix(src, Dialect::Strict, |_| true);
    assert!(out.text.contains("// later: the other side"), "{}", out.text);
    assert_eq!(out.text.matches("else").count(), 1, "{}", out.text);
    assert_eq!(crate::lexer::Lexer::comments(&out.text, Dialect::Strict), crate::lexer::Lexer::comments(src, Dialect::Strict));
}

#[test]
fn comments_compared_by_their_words() {
    let a = crate::lexer::Lexer::comments("// a  b\nfunction F takes nothing returns nothing\nendfunction\n", Dialect::VJass);
    let b = crate::lexer::Lexer::comments("function F takes nothing returns nothing\n        //   a b\nendfunction\n/* x */\n", Dialect::VJass);
    assert_eq!(a, vec!["// a b"]);
    assert_eq!(b, vec!["/* x */", "// a b"]);
}

#[test]
fn what_moves_from_a_files_top() {
    let src = "globals\n    integer A = 1\n    integer B\nendglobals\n// Makes it.\nfunction F takes nothing returns nothing\nendfunction\nstruct S\n    integer x\nendstruct\nlibrary L requires M\n    function G takes nothing returns nothing\n    endfunction\nendlibrary\nnative N takes nothing returns nothing\ntype T extends handle\nfunction H takes nothing returns nothing\nendfunction call H()\n";
    let d = Dialect::VJass;
    assert_eq!(top_extent(src, d, "A").unwrap(), Extent { name: "A".into(), first: 2, last: 2, block: false });
    assert_eq!(top_extent(src, d, "F").unwrap(), Extent { name: "F".into(), first: 5, last: 7, block: true });
    assert_eq!((top_extent(src, d, "S").unwrap().first, top_extent(src, d, "S").unwrap().last), (8, 10));
    assert_eq!((top_extent(src, d, "L").unwrap().first, top_extent(src, d, "L").unwrap().last), (11, 14));
    assert_eq!(top_extent(src, d, "N").unwrap().last, 15);
    assert_eq!(top_extent(src, d, "T").unwrap().last, 16);
    assert_eq!(top_extent(src, d, "B").unwrap().first, 3);
    assert!(top_extent(src, d, "G").unwrap_err().contains("is in L"));
    assert!(top_extent(src, d, "H").unwrap_err().contains("shares a line"), "{:?}", top_extent(src, d, "H"));
    assert!(top_extent(src, d, "Z").unwrap_err().starts_with("nothing named"));
    // By the cursor's line.
    assert_eq!(top_at(src, d, 6).unwrap().name, "F");
    assert_eq!(top_at(src, d, 5).unwrap().name, "F");
    assert_eq!(top_at(src, d, 9).unwrap().name, "S");
    assert_eq!(top_at(src, d, 11).unwrap().name, "L");
    assert!(top_at(src, d, 12).unwrap_err().starts_with("in L:"));
    assert_eq!(top_at(src, d, 14).unwrap().name, "L");
    assert!(top_at(src, d, 1).is_err());
}
