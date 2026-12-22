use super::*;

const D: Dialect = Dialect::VJass;

/// Line `line`'s column of `what` (from 1).
fn col(src: &str, line: usize, what: &str) -> usize {
    src.lines().nth(line - 1).unwrap().find(what).unwrap() + 1
}

#[test]
fn a_local_made_its_value_where_its_read() {
    let src = "\
function F takes integer a, integer b returns integer
    local integer s = a + b
    local integer t
    set t = s * 2
    return s - t
endfunction
";
    let i = inline_local(src, D, 2, col(src, 2, "s =")).unwrap();
    assert_eq!(i.count, 2);
    assert_eq!(
        i.text,
        "\
function F takes integer a, integer b returns integer
    local integer t
    set t = (a + b) * 2
    return a + b - t
endfunction
"
    );
    // Set once at the function's level: that set goes too.
    let j = inline_local(&i.text, D, 3, col(&i.text, 3, "t =")).unwrap();
    assert_eq!(j.text, "function F takes integer a, integer b returns integer\n    return a + b - (a + b) * 2\nendfunction\n");
}

#[test]
fn and_binds_looser_than_or() {
    let src = "function F takes boolean a, boolean b, boolean c returns boolean\n    local boolean x = a and b\n    return x or c\nendfunction\n";
    let i = inline_local(src, D, 2, col(src, 2, "x =")).unwrap();
    assert!(i.text.contains("return (a and b) or c"), "{}", i.text);
    let src = "function F takes boolean a, boolean b, boolean c returns boolean\n    local boolean x = a or b\n    return c and x\nendfunction\n";
    let i = inline_local(src, D, 2, col(src, 2, "x =")).unwrap();
    assert!(i.text.contains("return c and a or b"), "{}", i.text);
    let src = "function F takes integer a, integer b returns integer\n    local integer x = a - b\n    return 10 - x\nendfunction\n";
    assert!(inline_local(src, D, 2, col(src, 2, "x =")).unwrap().text.contains("return 10 - (a - b)"));
    let src = "function F takes boolean a returns boolean\n    local boolean x = not a\n    return x == true\nendfunction\n";
    assert!(inline_local(src, D, 2, col(src, 2, "x =")).unwrap().text.contains("return (not a) == true"));
}

#[test]
fn a_local_whose_value_would_differ_isnt_inlined() {
    let src = "\
globals
    integer G = 0
endglobals
function H takes nothing returns nothing
    set G = G + 1
endfunction
function F takes integer a returns integer
    local integer x = a + 1
    local integer y = G
    local integer z = GetRandomInt(0, 9)
    local integer w
    local integer array arr
    set a = 5
    call H()
    if a > 0 then
        set w = 1
    endif
    return x + y + z + z + w
endfunction
";
    let err = |name: &str| {
        let l = src.lines().position(|l| l.contains(&format!(" {name} ")) || l.ends_with(&format!(" {name}"))).unwrap() + 1;
        inline_local(src, D, l, src.lines().nth(l - 1).unwrap().rfind(&format!(" {name}")).unwrap() + 2).unwrap_err()
    };
    assert!(err("x").contains("'a' changes"), "{}", err("x"));
    assert!(err("y").contains("a call before a use"), "{}", err("y"));
    assert!(err("z").contains("called at each use"), "{}", err("z"));
    assert!(err("w").contains("inside an if"), "{}", err("w"));
    assert!(err("arr").contains("array"), "{}", err("arr"));
    assert!(inline_local(src, D, 13, col(src, 13, "a = 5")).unwrap_err().contains("parameter"));
}

#[test]
fn a_local_whose_value_calls_inlined_into_the_next_statement() {
    let src = "function F takes unit u returns nothing\n    local real x = GetUnitX(u)\n    call SetUnitX(u, x + 1.0)\nendfunction\n";
    let i = inline_local(src, D, 2, col(src, 2, "x =")).unwrap();
    assert_eq!(i.text, "function F takes unit u returns nothing\n    call SetUnitX(u, GetUnitX(u) + 1.0)\nendfunction\n");
    let src = "function F takes unit u returns nothing\n    local real x = GetUnitX(u)\n    call KillUnit(u)\n    call SetUnitX(u, x)\nendfunction\n";
    assert!(inline_local(src, D, 2, col(src, 2, "x =")).unwrap_err().contains("right after"));
}

#[test]
fn a_call_made_the_functions_value() {
    let src = "\
function Twice takes integer n returns integer
    return n + n
endfunction
function F takes integer a, integer b returns integer
    return Twice(a - b) * 3
endfunction
";
    let c = callee(src, D, "Twice").unwrap();
    let i = inline_call(src, D, Some((5, col(src, 5, "Twice")+1)), &c).unwrap();
    assert!(i.text.contains("    return (a - b + (a - b)) * 3\n"), "{}", i.text);
    assert_eq!(target(src, D, 1, col(src, 1, "Twice")).unwrap(), Target::Function("Twice".into()));
    assert_eq!(target(src, D, 5, col(src, 5, "Twice")).unwrap(), Target::Call("Twice".into()));
    // All the file's calls, then the function taken away.
    let src = "\
// Doubles.
function Twice takes integer n returns integer
    return n * 2
endfunction

function F takes integer a returns integer
    return Twice(a) + Twice(Twice(1))
endfunction
";
    let c = callee(src, D, "Twice").unwrap();
    let i = inline_call(src, D, None, &c).unwrap();
    assert_eq!(i.count, 3, "{:?}", i.kept);
    let (out, gone) = remove_function(&i.text, D, "Twice").unwrap();
    assert!(gone.starts_with("// Doubles."));
    assert_eq!(out, "function F takes integer a returns integer\n    return a * 2 + 1 * 2 * 2\nendfunction\n");
}

#[test]
fn a_call_made_the_functions_lines() {
    let src = "\
globals
    integer Count = 0
endglobals
function Bump takes integer by returns nothing
    // counted
    set Count = Count + by
    call BJDebugMsg(I2S(Count))
endfunction
function F takes integer a returns nothing
    if a > 0 then
        call Bump(a * 2)
    endif
endfunction
";
    let c = callee(src, D, "Bump").unwrap();
    let i = inline_call(src, D, Some((11, col(src, 11, "Bump"))), &c).unwrap();
    assert!(i.text.contains("    if a > 0 then\n        // counted\n        set Count = Count + a * 2\n        call BJDebugMsg(I2S(Count))\n    endif\n"), "{}", i.text);
    // An argument that calls, given to lines: refused.
    let src2 = src.replace("call Bump(a * 2)", "call Bump(GetRandomInt(0, a))");
    let e = inline_call(&src2, D, Some((11, col(&src2, 11, "Bump"))), &c);
    assert!(e.clone().is_err_and(|e| e.contains("calls")), "{e:?}");
    let src3 = src.replace("call Bump(a * 2)", "call Bump(GetRandomInt(0, a))").replace("Count + by", "by + 1").replace("I2S(Count)", "I2S(by)");
    let c3 = callee(&src3, D, "Bump").unwrap();
    assert!(inline_call(&src3, D, Some((11, col(&src3, 11, "Bump"))), &c3).unwrap_err().contains("pass a variable"));
}

#[test]
fn a_call_whose_meaning_would_change_isnt_inlined() {
    let src = "\
globals
    integer G = 0
endglobals
function Pick takes integer a, integer b returns integer
    return b + a
endfunction
function Skip takes integer a returns integer
    return 1
endfunction
function Read takes integer a returns integer
    return G + a
endfunction
function Loc takes nothing returns integer
    return x
endfunction
function Lp takes integer n returns integer
    local integer k = n
    return k
endfunction
function F takes integer x returns integer
    return Pick(GetRandomInt(0, 1), GetRandomInt(0, 2)) + Skip(GetRandomInt(0, 1)) + Read(GetRandomInt(0, 1)) + Loc() + Lp(1)
endfunction
";
    let at = |n: &str| inline_call(src, D, Some((21, col(src, 21, n))), &callee(src, D, n).unwrap()).unwrap_err();
    assert!(at("Pick").contains("another order"), "{}", at("Pick"));
    assert!(at("Skip").contains("would be lost"), "{}", at("Skip"));
    assert!(at("Read").contains("another time"), "{}", at("Read"));
    assert!(at("Loc").contains("is a local here"), "{}", at("Loc"));
    assert!(at("Lp").contains("returns one value"), "{}", at("Lp"));
}

#[test]
fn a_library_private_name_isnt_inlined_outside() {
    let src = "\
library L
    globals
        private integer secret = 1
    endglobals
    function Peek takes nothing returns integer
        return secret
    endfunction
    function In takes nothing returns integer
        return Peek()
    endfunction
endlibrary
function Out takes nothing returns integer
    return Peek()
endfunction
";
    let c = callee(src, D, "Peek").unwrap();
    assert_eq!(c.hidden, vec!["secret"]);
    let n = "native Far takes nothing returns real\nstruct P\nendstruct\n";
    assert!(callee(n, D, "Far").unwrap_err().contains("a native"));
    assert!(callee(n, D, "P").unwrap_err().contains("a cast"));
    assert!(inline_call(src, D, Some((13, col(src, 13, "Peek"))), &c).unwrap_err().contains("not seen here"));
    let i = inline_call(src, D, Some((9, col(src, 9, "Peek"))), &c).unwrap();
    assert!(i.text.contains("        return secret\n    endfunction\nendlibrary"), "{}", i.text);
}
