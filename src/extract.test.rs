use super::*;

const D: Dialect = Dialect::VJass;

#[test]
fn lines_made_a_function_with_what_they_read_its_parameters() {
    let src = "\
globals
    integer Total = 0
endglobals
// Adds.
function Add takes integer n, integer m returns nothing
    local integer x = n * 2
    local integer unused
    set Total = Total + x
    call BJDebugMsg(I2S(m))
endfunction
";
    let e = extract_function(src, D, 8, 9, "Report").unwrap();
    assert_eq!(e.params, vec!["x", "m"]);
    assert_eq!(e.returns, None);
    assert_eq!(
        e.text,
        "\
globals
    integer Total = 0
endglobals
function Report takes integer x, integer m returns nothing
    set Total = Total + x
    call BJDebugMsg(I2S(m))
endfunction

// Adds.
function Add takes integer n, integer m returns nothing
    local integer x = n * 2
    local integer unused
    call Report(x, m)
endfunction
"
    );
    assert_eq!(e.line, 4);
}

#[test]
fn a_value_set_and_read_after_is_returned() {
    let src = "\
function F takes integer n returns integer
    local integer r = 0
    if n > 0 then
        set r = n * n
    endif
    return r
endfunction
";
    // Set only in an if: the value before goes in too.
    let e = extract_function(src, D, 3, 5, "Square").unwrap();
    assert_eq!((e.params.clone(), e.returns.clone()), (vec!["n".to_string(), "r".to_string()], Some("integer".to_string())));
    assert!(e.text.contains("function Square takes integer n, integer r returns integer\n    if n > 0 then\n        set r = n * n\n    endif\n    return r\nendfunction\n"), "{}", e.text);
    assert!(e.text.contains("    set r = Square(n, r)\n    return r\n"), "{}", e.text);
    // Set first at its own level: its own local, not passed.
    let src = "\
function G takes integer n returns integer
    local integer r
    set r = n + 1
    set r = r * 2
    return r
endfunction
";
    let e = extract_function(src, D, 3, 4, "Twice").unwrap();
    assert_eq!(e.params, vec!["n"]);
    assert!(e.text.contains("function Twice takes integer n returns integer\n    local integer r\n    set r = n + 1\n    set r = r * 2\n    return r\nendfunction"), "{}", e.text);
    assert!(e.text.contains("    set r = Twice(n)\n"), "{}", e.text);
}

#[test]
fn a_local_only_the_lines_use_moves_with_them() {
    let src = "\
function F takes nothing returns nothing
    local unit u = null
    local integer i = 0
    set i = i + 1
    set u = CreateUnit(Player(0), 'hfoo', 0, 0, 0)
    call KillUnit(u)
endfunction
";
    let e = extract_function(src, D, 5, 6, "Spawn").unwrap();
    assert!(e.params.is_empty());
    assert!(e.text.starts_with("function Spawn takes nothing returns nothing\n    local unit u = null\n    set u = CreateUnit("), "{}", e.text);
    assert!(e.text.ends_with("function F takes nothing returns nothing\n    local integer i = 0\n    set i = i + 1\n    call Spawn()\nendfunction\n"), "{}", e.text);
}

#[test]
fn in_a_loop_a_value_read_on_the_next_round_is_returned() {
    let src = "\
function F takes nothing returns nothing
    local integer i = 0
    loop
        exitwhen i > 10
        set i = i + 1
    endloop
endfunction
";
    let e = extract_function(src, D, 5, 5, "Step").unwrap();
    assert!(e.text.contains("        set i = Step(i)\n"), "{}", e.text);
    // The exitwhen of the loop around: refused.
    assert!(extract_function(src, D, 4, 5, "Step").unwrap_err().contains("exitwhen"));
    // The loop whole: its exitwhen goes with it.
    let e = extract_function(src, D, 3, 6, "Count").unwrap();
    assert!(e.text.contains("function Count takes nothing returns nothing\n    local integer i = 0\n    loop\n"), "{}", e.text);
}

#[test]
fn refused_saying_why() {
    let src = "\
function F takes integer n returns integer
    local integer a = 1
    local integer b = 2
    local integer array c
    set a = a + n
    set b = b + n
    set c[0] = n
    if n > 0 then
        return a
    endif
    return a + b
endfunction
";
    assert!(extract_function(src, D, 5, 6, "G").unwrap_err().contains("a, b are set here and read after"));
    assert!(extract_function(src, D, 7, 7, "G").unwrap_err().contains("local array"));
    assert!(extract_function(src, D, 8, 10, "G").unwrap_err().contains("a return"));
    assert!(extract_function(src, D, 8, 9, "G").unwrap_err().contains("whole statements"));
    assert!(extract_function(src, D, 5, 5, "1x").unwrap_err().contains("isn't a name"));
    assert!(extract_function(src, D, 5, 5, "endif").unwrap_err().contains("isn't a name"));
    assert!(extract_function("globals\nendglobals\n", D, 1, 1, "G").unwrap_err().contains("not in a function"));
}

#[test]
fn in_a_library_private_stays_private_and_crlf_stays() {
    let src = "library L\r\n    private function F takes nothing returns nothing\r\n        call DoNothing()\r\n        call DoNothing()\r\n    endfunction\r\nendlibrary\r\n";
    let e = extract_function(src, D, 3, 4, "G").unwrap();
    assert_eq!(e.text, "library L\r\n    private function G takes nothing returns nothing\r\n        call DoNothing()\r\n        call DoNothing()\r\n    endfunction\r\n\r\n    private function F takes nothing returns nothing\r\n        call G()\r\n    endfunction\r\nendlibrary\r\n");
}
