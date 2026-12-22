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

/// The columns of `what` on line `line` of `src` (from 1, the end just after).
fn cols(src: &str, line: usize, what: &str) -> ((usize, usize), (usize, usize)) {
    let l = src.lines().nth(line - 1).unwrap();
    let at = l.find(what).unwrap() + 1;
    ((line, at), (line, at + what.len()))
}

#[test]
fn an_expression_made_a_local_set_above_its_statement() {
    let src = "\
globals
    real Speed = 2.0
endglobals
function Move takes unit u, real d returns nothing
    local real x = GetUnitX(u)
    call SetUnitX(u, x + d * Speed)
endfunction
";
    let (a, b) = cols(src, 6, "d * Speed");
    let l = extract_local(src, D, a, b, "step", &Default::default()).unwrap();
    assert_eq!(l.type_name, "real");
    assert_eq!(l.line, 6);
    assert_eq!(
        l.text,
        "\
globals
    real Speed = 2.0
endglobals
function Move takes unit u, real d returns nothing
    local real x = GetUnitX(u)
    local real step
    set step = d * Speed
    call SetUnitX(u, x + step)
endfunction
"
    );
    // Spaces around the selection left out; a literal is the local's own value.
    let (a, b) = cols(src, 6, " Speed)");
    let l = extract_local(src, D, a, (b.0, b.1 - 1), "s", &Default::default()).unwrap();
    assert!(l.text.contains("    local real s\n    set s = Speed\n    call SetUnitX(u, x + d * s)\n"), "{}", l.text);
    let src2 = "function F takes nothing returns integer\n    return 7 * 3\nendfunction\n";
    let (a, b) = cols(src2, 2, "7 * 3");
    let l = extract_local(src2, D, a, b, "n", &Default::default()).unwrap();
    assert_eq!(l.text, "function F takes nothing returns integer\n    local integer n = 7 * 3\n    return n\nendfunction\n");
}

#[test]
fn a_locals_initial_value_made_a_local_right_above_it() {
    let src = "function F takes integer a returns boolean\n    local integer b = 1\n    local boolean c = (a + b) > 3\n    return c\nendfunction\n";
    let (a, b) = cols(src, 3, "(a + b)");
    let l = extract_local(src, D, a, b, "sum", &Default::default()).unwrap();
    assert_eq!(l.text, "function F takes integer a returns boolean\n    local integer b = 1\n    local integer sum = (a + b)\n    local boolean c = sum > 3\n    return c\nendfunction\n");
    // Inside its parentheses: the same.
    let (a, b) = cols(src, 3, "a + b");
    assert_eq!(extract_local(src, D, a, b, "sum", &Default::default()).unwrap().type_name, "integer");
    let (a, b) = cols(src, 3, "(a + b) > 3");
    assert_eq!(extract_local(src, D, a, b, "big", &Default::default()).unwrap().type_name, "boolean");
}

#[test]
fn an_expression_made_at_another_time_isnt_extracted() {
    let src = "\
globals
    integer array A
endglobals
native GetUnitY takes unit u returns real
function F takes unit u, integer i returns nothing
    if u != null and GetUnitX(u) > 0 then
    elseif A[i] > 0 then
    endif
    call SetUnitX(u, GetUnitY(u) + I2R(i))
    call SetUnitY(u, I2R(i) + GetUnitY(u))
    debug call BJDebugMsg(I2S(i + 1))
endfunction
";
    let err = |l, w: &str| {
        let (a, b) = cols(src, l, w);
        extract_local(src, D, a, b, "v", &Default::default()).unwrap_err()
    };
    assert!(err(6, "GetUnitX(u)").contains("and/or"));
    assert!(err(7, "A[i]").contains("elseif"));
    assert!(err(10, "GetUnitY(u)").contains("a call before it"));
    assert!(err(11, "i + 1").contains("debug"));
    assert!(err(9, "u, Get").contains("whole expression"));
    // Before every call of its statement: fine.
    let (a, b) = cols(src, 9, "GetUnitY(u)");
    assert_eq!(extract_local(src, D, a, b, "y", &Default::default()).unwrap().type_name, "real");
    // A taken name, a call of nothing, an unknown type.
    let (a, b) = cols(src, 10, "I2R(i)");
    assert!(extract_local(src, D, a, b, "i", &Default::default()).unwrap_err().contains("taken"));
    assert!(extract_local(src, D, a, b, "A", &Default::default()).unwrap_err().contains("taken"));
    let src2 = "function G takes nothing returns nothing\nendfunction\nfunction F takes nothing returns nothing\n    call H(G())\nendfunction\n";
    let (a, b) = cols(src2, 4, "G()");
    assert!(extract_local(src2, D, a, b, "v", &Default::default()).unwrap_err().contains("nothing"));
}
