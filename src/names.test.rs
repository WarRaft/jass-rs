use super::*;
use crate::parser::Parser;

const COMMON: &str = "\
type agent extends handle
type widget extends agent
type unit extends widget
type timer extends agent
native KillUnit takes unit u returns nothing
native GetTriggerUnit takes nothing returns unit
native GetWidgetLife takes widget w returns real
native Condition takes code func returns handle
native I2S takes integer i returns string
constant integer bj_MAX = 12
integer array counts
";

fn env() -> Declarations {
    Declarations::of(&Parser::parse_str(COMMON).unwrap())
}

fn found(src: &str, env: &[&Declarations]) -> Vec<(usize, &'static str, String)> {
    let p = Parser::parse_str(src).unwrap_or_else(|e| panic!("{}: {}", e.line, e.message));
    check(&p, env).into_iter().map(|d| (d.line, d.rule, d.message)).collect()
}

#[test]
fn declarations_of_a_program() {
    let d = env();
    assert_eq!(d.types.get("unit").map(String::as_str), Some("widget"));
    assert_eq!(d.functions["KillUnit"], Signature { params: vec!["unit".into()], returns: None, native: true, constant: false });
    assert!(d.globals["bj_MAX"].constant);
}

#[test]
fn names_resolve_in_the_file_and_its_environment() {
    let common = env();
    let src = "\
unit u = null
function Helper takes integer n returns integer
    return n + bj_MAX
endfunction
function F
    integer k = Helper(1)
    KillUnit(GetTriggerUnit())
    u = GetTriggerUnit()
    if k > 0 then
        timer t
        t = null
    endif
    Condition(function B)
endfunction
function B returns boolean
    return true
endfunction
";
    assert_eq!(found(src, &[&common]), []);
}

#[test]
fn unknown_names_and_argument_counts() {
    let common = env();
    let src = "\
function G takes unit x returns nothing
endfunction
function F takes footman f
    Nope()
    KillUnit()
    KillUnit(GetTriggerUnit(), 1)
    missing = 1
    G(arr[2])
    Condition(function G)
    Condition(function Gone)
endfunction
";
    assert_eq!(
        found(src, &[&common]),
        [
            (3, rule::UNKNOWN_NAME, "the type 'footman' is declared nowhere".to_string()),
            (4, rule::UNKNOWN_NAME, "the function 'Nope' is declared nowhere".to_string()),
            (5, rule::ARGUMENT_COUNT, "'KillUnit' takes 1 argument, not 0".to_string()),
            (6, rule::ARGUMENT_COUNT, "'KillUnit' takes 1 argument, not 2".to_string()),
            (7, rule::UNKNOWN_NAME, "the variable 'missing' is declared nowhere".to_string()),
            (8, rule::UNKNOWN_NAME, "the variable 'arr' is declared nowhere".to_string()),
            (9, rule::ARGUMENT_COUNT, "'function G' is a code value, and 'G' takes arguments: a code value's function takes nothing".to_string()),
            (9, rule::FILTER_RETURNS_BOOLEAN, "'G' given to 'Condition' doesn't return boolean".to_string()),
            (10, rule::UNKNOWN_NAME, "the function 'Gone' is declared nowhere".to_string()),
        ]
    );
}

#[test]
fn a_name_of_another_language_is_known() {
    let mut zinc = Declarations::default();
    zinc.name("ZincHelper");
    assert_eq!(found("function F\n    ZincHelper(1, 2)\nendfunction\n", &[&zinc]), []);
}

#[test]
fn the_name_alone_is_marked() {
    let p = Parser::parse_str("function F\n    integer x = Nope(1)\nendfunction\n").unwrap();
    let d = check(&p, &[]);
    let s = d.iter().find(|d| d.message.contains("Nope")).unwrap().span.unwrap();
    assert_eq!((s.start_line, s.start_col, s.end_col), (2, 17, 21));
}

/// The game's scripts and maps' scripts read as the game reads them:
/// `JASS_GAME` is a folder with `common.j` and `Blizzard.j` (`common.j`
/// first, the last given wins), `JASS_FILES` the scripts to check, as a
/// path list (as PATH). The game's scripts must check clean; what the
/// others have is printed (a map's script may well have mistakes the game
/// lets through: `null` for an integer).
#[test]
#[ignore]
fn real_scripts() {
    let read = |p: &std::path::Path| String::from_utf8_lossy(&std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).into_owned();
    let game: Vec<std::path::PathBuf> = std::env::split_paths(&std::env::var_os("JASS_GAME").expect("JASS_GAME")).collect();
    let mut env = Declarations::default();
    for name in ["common.j", "Blizzard.j"] {
        // The last folder that has it.
        let Some(p) = game.iter().rev().map(|g| g.join(name)).find(|p| p.is_file()) else { panic!("no {name}") };
        let src = read(&p);
        let program = crate::parse(&src).unwrap_or_else(|e| panic!("{}: {}: {}", p.display(), e.line, e.message));
        let problems = check(&program, &[&env]);
        assert!(problems.is_empty(), "{}: {:?}", p.display(), &problems[..problems.len().min(5)]);
        env.extend(&Declarations::of(&program));
    }
    for p in std::env::split_paths(&std::env::var_os("JASS_FILES").expect("JASS_FILES")) {
        let src = read(&p);
        let program = crate::parse(&src).unwrap_or_else(|e| panic!("{}: {}: {}", p.display(), e.line, e.message));
        let problems: Vec<String> = check(&program, &[&env]).iter().map(|d| format!("{}: {}", d.line, d.message)).collect();
        println!("{}: {} problems", p.display(), problems.len());
        for problem in &problems {
            println!("    {problem}");
        }
    }
}

#[test]
fn types_that_fit() {
    let common = env();
    // A subtype where its parent is wanted, an integer where a real,
    // null where a handle, a string or code, numbers mixed, strings joined,
    // handles compared, anything compared with null.
    let src = "\
string s = null
function Life takes unit u returns real
    return GetWidgetLife(u) + 1
endfunction
function F returns boolean
    real r = 1
    unit u = GetTriggerUnit()
    handle h = u
    code c = null
    timer t = null
    counts[2] = counts[1] * 2 + 1
    r = r / 2 - Life(u)
    s = \"a\" + I2S(counts[0]) + null
    if u == h and t != null and r >= 1 and (1 < 2.5) != null then
        return not (s == \"x\")
    endif
    exitwhen_ok()
    return u != null
endfunction
function exitwhen_ok
    loop
        exitwhen true
    endloop
endfunction
";
    assert_eq!(found(src, &[&common]), []);
}

#[test]
fn types_that_dont() {
    let common = env();
    let src = "\
constant integer MAX = 1
integer n = \"text\"
function G takes unit u returns integer
    return GetWidgetLife(u)
endfunction
function H
    return 1
endfunction
function F
    widget w = GetTriggerUnit()
    KillUnit(w)
    MAX = 2
    counts = 1
    n[1] = 2
    integer i = counts
    if 1 then
    endif
    i = H()
    i = 1 + true
    i = n[0]
    counts[\"a\"] = 1
    i = \"a\" + 1
    boolean b = 1.5 < GetTriggerUnit()
endfunction
";
    let got: Vec<(usize, &str, String)> = found(src, &[&common]);
    assert_eq!(
        got,
        [
            (2, rule::TYPE_MISMATCH, "the value of 'n' is a string, where integer is wanted".to_string()),
            (4, rule::TYPE_MISMATCH, "the value returned is a real, where integer is wanted".to_string()),
            (7, rule::TYPE_MISMATCH, "the function returns nothing: 'return' takes no value here".to_string()),
            (11, rule::TYPE_MISMATCH, "argument 1 of 'KillUnit' is a widget, where unit is wanted".to_string()),
            (12, rule::CONSTANT_ASSIGNMENT, "'MAX' is a constant: it can't be set".to_string()),
            (13, rule::ARRAY_ACCESS, "'counts' is an array: it's set by an index (counts[i] = ...)".to_string()),
            (14, rule::ARRAY_ACCESS, "'n' isn't an array: it has no index".to_string()),
            (15, rule::ARRAY_ACCESS, "'counts' is an array: a value of it needs an index (counts[i])".to_string()),
            (16, rule::TYPE_MISMATCH, "the condition of 'if' is an integer, where boolean is wanted".to_string()),
            (18, rule::TYPE_MISMATCH, "the value set to 'i' is a call of a function that returns nothing, where integer is wanted".to_string()),
            (19, rule::TYPE_MISMATCH, "'+' takes numbers, not a boolean".to_string()),
            (20, rule::ARRAY_ACCESS, "'n' isn't an array: it has no index".to_string()),
            (21, rule::TYPE_MISMATCH, "an array's index is a string, where integer is wanted".to_string()),
            (22, rule::TYPE_MISMATCH, "'+' joins a string to a string, not an integer".to_string()),
            (23, rule::TYPE_MISMATCH, "a real and a unit can't be compared by size: numbers can".to_string()),
        ]
    );
}

#[test]
fn comments_above_declarations() {
    let src = "\
//============================================================================
// MathAPI
native Deg2Rad takes real degrees returns real

// Expect values between -1 and 1...returns 0 for invalid input
native Asin takes real y returns real
native Acos takes real x returns real // the arc cosine
//
// y == 0.0 => 1
//
native Pow takes real x, real power returns real
native S takes nothing returns string // \"//\" isn't one
";
    assert_eq!(comment_of(src, 3), "MathAPI");
    assert_eq!(comment_of(src, 6), "Expect values between -1 and 1...returns 0 for invalid input");
    assert_eq!(comment_of(src, 7), "the arc cosine");
    assert_eq!(comment_of(src, 11), "y == 0.0 => 1");
    assert_eq!(comment_of(src, 12), "\"//\" isn't one");
    assert_eq!(comment_of(src, 1), "");
}

#[test]
fn vjass_names_and_members() {
    let src = include_str!("../tests/fixtures/vjass.j");
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let d = Declarations::of(&prog);
    // A library's names by theirs, a public one as `Scope_name` too.
    assert!(d.globals.contains_key("count") && d.globals.contains_key("Counters_MAX"));
    assert!(d.functions.contains_key("Init") && d.functions.contains_key("Start"));
    for n in ["Counter", "Shape", "Pooled", "Callback", "Ahead", "IntList"] {
        assert!(d.others.contains(n), "{n}");
    }
    // Without the game's declarations only the game's names are unknown:
    // members, `this`, casts and `function Counter.tick` aren't.
    let found: Vec<String> = check(&prog, &[]).into_iter().map(|d| d.message).collect();
    assert_eq!(found, ["the function 'CreateTimer' is declared nowhere", "the function 'TimerStart' is declared nowhere"], "{found:#?}");
}

#[test]
fn array_structs_as_the_manual_says() {
    let src = "\
module Alloc
    static method allocate takes nothing returns thistype
        return 1
    endmethod
endmodule
struct P extends array
    integer a = 5
    integer array b[4]
    static integer count = 0
    method onDestroy takes nothing returns nothing
    endmethod
    method kill takes nothing returns nothing
        call this.destroy()
        call thistype.allocate()
    endmethod
endstruct
struct Q extends array
    implement Alloc
    static method create takes nothing returns thistype
        return thistype.allocate()
    endmethod
endstruct
struct R
endstruct
function F takes nothing returns nothing
    local P p = P.create()
    local Q q = Q.create()
    local R r = R.create()
    call p.deallocate()
    call r.destroy()
    call P[2].sum()
endfunction
";
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let mut said: Vec<(usize, String)> = crate::lint(&prog).into_iter().chain(check(&prog, &[])).filter(|d| d.rule == rule::ARRAY_STRUCT).map(|d| (d.line, d.message)).collect();
    said.sort();
    let lines: Vec<usize> = said.iter().map(|(l, _)| *l).collect();
    // Q's allocate is its module's, its create its own; R isn't an array struct.
    assert_eq!(lines, vec![7, 8, 10, 13, 14, 26, 29], "{said:?}");
    assert!(said[0].1.contains("'a' can't have a default value"), "{said:?}");
    assert!(said[1].1.contains("'b' can't be an array"), "{said:?}");
    assert!(said[2].1.contains("onDestroy"), "{said:?}");
    assert!(said[3].1.starts_with("P.destroy: P extends array, so it has no destroy."), "{said:?}");
    assert!(said[4].1.starts_with("P.allocate:"), "{said:?}");
    assert!(said[5].1.starts_with("P.create:"), "{said:?}");
    assert!(said[6].1.starts_with("P.deallocate:"), "{said:?}");
}

#[test]
fn an_array_structs_modules() {
    let module = "\
module Counted
    integer made = 0
    integer array marks[2]
    implement Cleaned
endmodule
";
    let other = "\
module Cleaned
    method onDestroy takes nothing returns nothing
    endmethod
endmodule
";
    let src = "\
struct P extends array
    implement Counted
endstruct
struct Q
    implement Counted
endstruct
";
    let parse = |t: &str| crate::Parser::parse_str_with(t, crate::Dialect::VJass).unwrap();
    // The modules in other files: what they give P is said at its implement.
    let (m1, m2) = (Declarations::of(&parse(module)), Declarations::of(&parse(other)));
    let said: Vec<(usize, String)> = check(&parse(src), &[&m1, &m2]).into_iter().filter(|d| d.rule == rule::ARRAY_STRUCT).map(|d| (d.line, d.message)).collect();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said.iter().all(|(l, _)| *l == 2), "{said:?}");
    assert!(said.iter().any(|(_, m)| m.starts_with("P extends array: its member 'made' (from module Counted) can't have a default value.")), "{said:?}");
    assert!(said.iter().any(|(_, m)| m.starts_with("P extends array: its member 'marks' (from module Counted) can't be an array.")), "{said:?}");
    assert!(said.iter().any(|(_, m)| m.starts_with("P extends array: onDestroy (from module Cleaned) would never run.")), "{said:?}");
    // Nothing of the manual: the error says what's wrong itself.
    assert!(!said.iter().any(|(_, m)| m.contains("manual")), "{said:?}");
}

#[test]
fn a_nested_scopes_public_names() {
    let src = "\
library nestedtest
    scope B
        globals
            public integer N = 5
        endglobals
        public function display takes nothing returns nothing
        endfunction
    endscope
    function nestedDoTest takes nothing returns nothing
        call B_display()
    endfunction
endlibrary
function outside takes nothing returns nothing
    set nestedtest_B_N = -4
    call nestedtest_B_display()
endfunction
";
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let said: Vec<String> = check(&prog, &[]).into_iter().map(|d| d.message).collect();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn a_function_where_a_function_interface_goes() {
    let src = "\
function interface realfunc takes real x returns real
function double takes real x returns real
    return 2 * x
endfunction
function repeater3 takes real x, realfunc F returns real
    return x
endfunction
interface withpos
    real x
endinterface
function test takes nothing returns nothing
    local realfunc f = double
    local real r = repeater3(2.0, double)
    set f = double
endfunction
";
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let said: Vec<String> = check(&prog, &[]).into_iter().map(|d| d.message).collect();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn sized_and_2d_arrays() {
    let src = "\
globals
    constant integer W = 100
    integer array mat1[10][20]
    integer array mat2[W][200]
    integer array myArray[500]
endglobals
function test takes nothing returns nothing
    local integer i = mat1.width + mat1.height + mat2.size + myArray.size
    set mat1[i][2] = mat1[0][1] + 1
endfunction
";
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let said: Vec<String> = check(&prog, &[]).into_iter().map(|d| d.message).collect();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn dynamic_arrays_are_indexed() {
    let src = "\
type arsample extends integer array[8]
type iar extends integer array[3]
type iar_ar extends iar array[3]
function test takes nothing returns integer
    local arsample r = arsample.create()
    local iar_ar m = iar_ar.create()
    set r[1] = r[0] + arsample.size
    set m[0] = iar.create()
    set m[0][1] = 2
    return r[1]
endfunction
";
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let said: Vec<String> = check(&prog, &[]).into_iter().map(|d| d.message).collect();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn casts_of_vjass_types() {
    let src = "\
type anarrayofdata extends integer array [6]
struct S
endstruct
function getdata5 takes integer u returns integer
    return anarrayofdata(u)[5] + integer(S(u))
endfunction
";
    let prog = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap();
    let said: Vec<String> = check(&prog, &[]).into_iter().map(|d| d.message).collect();
    assert!(said.is_empty(), "{said:?}");
}

/// `+=`, `-=`: the target's sum with the value is what's set, checked so.
#[test]
fn compound_assignments_are_typed_as_their_sum() {
    let src = "function F takes nothing returns nothing\n    local integer i = 0\n    local real r = 0\n    local string s = \"\"\n    local boolean b = false\n    set i += 1\n    set r -= i\n    set s += I2S(i)\n    set i += 1.5\n    set b += 1\n    set s -= \"a\"\nendfunction\n";
    let lines: Vec<usize> = found(src, &[&env()]).into_iter().map(|(l, _, _)| l).collect();
    assert_eq!(lines, [9, 10, 11], "{:?}", found(src, &[&env()]));
}

/// A variable named as a type: a primitive's name is the game's error
/// (`hidden-type`, as pjass); a declared type's or a function's, legal
/// but confusing (`shadowed-name`, a warning); the type named after it,
/// an error.
#[test]
fn variables_named_as_types() {
    let src = "type effect extends handle\nfunction F takes nothing returns nothing\n    local integer integer\n    local effect effect\n    local effect sfx\n    local real F\nendfunction\n";
    let got: Vec<(usize, &str)> = found(src, &[]).into_iter().map(|(l, r, _)| (l, r)).collect();
    assert_eq!(got, [(3, rule::HIDDEN_TYPE), (4, rule::SHADOWED_NAME), (5, rule::HIDDEN_TYPE), (6, rule::SHADOWED_NAME)], "{:?}", found(src, &[]));
}

/// A struct's field named as a type is no global of that name.
#[test]
fn a_field_named_as_a_type() {
    let got = found_vjass("struct Burn\n    real timer\n    static integer unit = 0\nendstruct\nglobals\n    real timer\nendglobals\n");
    let lines: Vec<(usize, &str)> = got.iter().filter(|d| d.1 == rule::HIDDEN_TYPE).map(|(l, r, _)| (*l, *r)).collect();
    assert_eq!(lines, [(6, rule::HIDDEN_TYPE)], "{got:?}");
}

fn found_vjass(src: &str) -> Vec<(usize, &'static str, String)> {
    let common = env();
    let p = crate::Parser::parse_str_with(src, crate::Dialect::VJass).unwrap_or_else(|e| panic!("{}: {}", e.line, e.message));
    check(&p, &[&common]).into_iter().map(|d| (d.line, d.rule, d.message)).collect()
}

/// A scope's private function is seen in it alone: elsewhere the name is
/// the one everyone sees, whichever is declared first, in this file or not.
#[test]
fn a_private_function_hides_no_other_s() {
    let scope = "scope S\n    private function F takes unit u returns nothing\n    endfunction\n    function G takes nothing returns nothing\n        call F(null)\n    endfunction\nendscope\n";
    let free = "function F takes integer a, integer b returns nothing\nendfunction\n";
    let user = "function H takes nothing returns nothing\n    call F(1, 2)\nendfunction\n";
    let all = format!("{scope}{free}{user}");
    assert_eq!(found_vjass(&all), []);
    let of = |s: &str| Declarations::of(&crate::Parser::parse_str_with(s, crate::Dialect::VJass).unwrap());
    let (a, b, common) = (of(scope), of(free), env());
    assert_eq!(check(&crate::Parser::parse_str_with(user, crate::Dialect::VJass).unwrap(), &[&a, &b, &common]), []);
}

/// A function's name alone where a number is wanted (`F(F)`): a warning;
/// not where a function interface is, nor a variable hiding the function.
#[test]
fn a_functions_name_as_a_number() {
    let src = "function interface I takes integer x returns nothing\nfunction F takes integer x returns nothing\nendfunction\nfunction G takes I f returns nothing\nendfunction\nfunction H takes nothing returns integer\n    local integer i = F\n    call F(F)\n    call G(F)\n    set i = F\n    return F\nendfunction\nfunction K takes integer F returns nothing\n    call H()\n    set F = F\n    call I(F).evaluate(1)\nendfunction\n";
    let got: Vec<(usize, &str)> = found_vjass(src).into_iter().map(|(l, r, _)| (l, r)).filter(|(_, r)| *r == rule::FUNCTION_AS_NUMBER).collect();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [7, 8, 10, 11], "{:?}", found_vjass(src));
    assert_eq!(found_vjass(src).len(), 5, "{:?}", found_vjass(src));
}

#[test]
fn vjass_members_without_this() {
    // A method names its struct's fields and methods without `this.`, its
    // modules' and its parent's too, and the members every struct has.
    let src = "\
module Counted
    static integer made
endmodule
struct Base
    real life
endstruct
struct Font extends Base
    string path
    integer array widths[8]
    implement Counted
    method show takes nothing returns nothing
        call I2S(widths[0])
    endmethod
    static method create takes string p returns thistype
        local thistype this = allocate()
        set path = p
        set made = made + 1
        set life = 1.
        call show()
        return this
    endmethod
    method onDestroy takes nothing returns nothing
        set this = 0
        call deallocate()
    endmethod
endstruct
function F takes nothing returns nothing
    set path = \"x\"
endfunction
";
    // Outside the struct, `path` is no one's.
    assert_eq!(found_vjass(src), [(28, "unknown-name", "the variable 'path' is declared nowhere".to_string())]);
}

#[test]
fn vjass_private_names_are_their_librarys() {
    // Two libraries' private `i`: each its own, an array in one.
    let src = "\
library A
    globals
        private integer array i
    endglobals
    function FA takes nothing returns integer
        return i[0]
    endfunction
endlibrary
library B
    globals
        private integer i = 0
    endglobals
    function FB takes nothing returns integer
        return i
    endfunction
endlibrary
";
    assert_eq!(found_vjass(src), []);
}

#[test]
fn vjass_values_and_constants() {
    // A struct's value is an integer: added, compared; `this` and the
    // constants JassHelper gives; a static if's locals; a code value for a
    // native's boolexpr; a branch of a library that isn't there left out.
    let src = "\
native TriggerAddCondition takes integer t, boolexpr b returns nothing
type boolexpr extends handle
library L
    struct S
        integer n
        method next takes nothing returns thistype
            static if DEBUG_MODE then
                local integer k = 1
            else
                local integer k = 2
            endif
            if this == 0 or this + k > 8 then
                return 0
            endif
            call I2S(StringLength(SCOPE_PRIVATE))
            return this + 1
        endmethod
    endstruct
    function Cond takes nothing returns boolean
        return true
    endfunction
    function Init takes nothing returns nothing
        local S s = 0
        call TriggerAddCondition(0, function Cond)
        if s == 1 then
        endif
        static if LIBRARY_Missing then
            call Nothing(1, 2, 3)
        elseif LIBRARY_L then
            call I2S(1)
        else
            call AlsoNothing()
        endif
    endfunction
endlibrary
";
    let got = found_vjass(src);
    // `StringLength` isn't in this test's common.j: that alone.
    assert_eq!(got, [(15, "unknown-name", "the function 'StringLength' is declared nowhere".to_string())], "{got:?}");
}

/// jass-vm's overloads (as AngelScript's): the one the arguments fit
/// at the least cost (a step up the types extended, an integer into a
/// real, `null`), two as cheap an error, none an error; the return type
/// chooses nothing.
#[test]
fn overloads_chosen_by_their_arguments() {
    let src = "type widget extends handle\ntype unit extends widget\n\
function Log takes string s returns nothing\nendfunction\n\
function Log takes integer i returns nothing\nendfunction\n\
function Log takes widget w returns nothing\nendfunction\n\
function Both takes integer a, real b returns nothing\nendfunction\n\
function Both takes real a, integer b returns nothing\nendfunction\n\
function U takes nothing returns unit\n    return null\nendfunction\n\
function Use takes nothing returns nothing\n    call Log(\"a\")\n    call Log(1)\n    call Log(U())\n    call Log(true)\n    call Both(1, 1)\nendfunction\n";
    let program = crate::parse_with(src, crate::Dialect::JassVm).unwrap();
    let found: Vec<(String, usize)> = check(&program, &[]).into_iter().map(|d| (d.rule.to_string(), d.line)).collect();
    assert_eq!(found, [("argument-count".to_string(), 20), ("ambiguous-call".to_string(), 21)], "{:?}", check(&program, &[]));
    let calls: Vec<(usize, Vec<String>)> = resolve_calls(&program, &[]).into_iter().filter(|(_, n, _)| n == "Log").map(|(s, _, p)| (s.start_line, p)).collect();
    assert_eq!(calls, [(17, vec!["string".to_string()]), (18, vec!["integer".to_string()]), (19, vec!["widget".to_string()])]);
}

#[test]
fn overloads_named_apart_for_the_game() {
    let src = "native Native takes integer i returns nothing\n\
function Log takes string s returns nothing\nendfunction\n\
function Log takes integer i returns nothing\n    call Log(I2S(i))\nendfunction\n\
function I2S takes integer i returns string\n    return \"\"\nendfunction\n\
function Use takes nothing returns nothing\n    call Log(1)\n    call Native(2)\nendfunction\n";
    let mut program = crate::parse_with(src, crate::Dialect::JassVm).unwrap();
    rename_overloads(&mut program, &[]);
    let functions: Vec<&str> = program.items.iter().filter_map(|i| match i {
        TopLevel::Function(f) => Some(f.sig.name.as_str()),
        _ => None,
    }).collect();
    assert_eq!(functions, ["Log__string", "Log__integer", "I2S", "Use"]);
    // The calls: each the overload it calls; the native's as it is.
    let mut calls: Vec<String> = Vec::new();
    for i in &program.items {
        if let TopLevel::Function(f) = i {
            for st in &f.body {
                if let Stmt::Call { name, args, .. } = st {
                    calls.push(name.clone());
                    for a in args {
                        if let ExprKind::Call(n, _) = &a.kind {
                            calls.push(n.clone());
                        }
                    }
                }
            }
        }
    }
    assert_eq!(calls, ["Log__string", "I2S", "Log__integer", "Native"]);
}

/// vJASS: a private function of a scope is its scope's; two of a name in
/// two scopes are no overloads of each other.
#[test]
fn private_functions_of_scopes_are_no_overloads() {
    let src = "scope A\n    private function F takes integer i returns nothing\n    endfunction\n    function UseA takes nothing returns nothing\n        call F(1)\n    endfunction\nendscope\nscope B\n    private function F takes real r returns nothing\n    endfunction\n    function UseB takes nothing returns nothing\n        call F(1.5)\n    endfunction\nendscope\n";
    let program = crate::parse_with(src, crate::Dialect::VJass).unwrap();
    let found: Vec<String> = check(&program, &[]).into_iter().map(|d| d.message).collect();
    assert!(found.iter().all(|m| !m.contains("could be")), "{found:?}");
    let decls = Declarations::of(&program);
    assert!(decls.overloads.get("F").is_none_or(|v| v.len() < 2));
}

/// Overloads named apart: a scope's private function of their name keeps
/// it, and what's named so in the scope.
#[test]
fn a_scope_s_private_function_keeps_its_name() {
    let src = "function Start takes integer i returns nothing\nendfunction\nfunction Start takes real r returns nothing\nendfunction\nscope A\n    private function Start takes nothing returns nothing\n    endfunction\n    function UseA takes nothing returns nothing\n        call Start()\n    endfunction\nendscope\n";
    let mut program = crate::parse_with(src, crate::Dialect::VJass).unwrap();
    rename_overloads(&mut program, &[]);
    let TopLevel::Library(l) = &program.items[2] else { panic!() };
    let TopLevel::Function(f) = &l.items[0] else { panic!() };
    assert_eq!(f.sig.name, "Start");
    let TopLevel::Function(u) = &l.items[1] else { panic!() };
    assert!(matches!(&u.body[0], Stmt::Call { name, .. } if name == "Start"), "{:?}", u.body);
}

/// vJASS: a module's methods name the members of the structs implementing
/// it alone, another file's struct too (JassHelper puts the module in).
#[test]
fn a_module_names_its_struct_s_members() {
    let m = crate::parse_with("module M\n    method bump takes nothing returns nothing\n        set count = count + 1\n        call step()\n    endmethod\nendmodule\n", crate::Dialect::VJass).unwrap();
    let s = crate::parse_with("struct S\n    integer count\n    method step takes nothing returns nothing\n    endmethod\n    implement M\nendstruct\n", crate::Dialect::VJass).unwrap();
    let other = Declarations::of(&s);
    let found: Vec<String> = check(&m, &[&other]).into_iter().map(|d| d.message).collect();
    assert!(found.is_empty(), "{found:?}");
}

/// JassHelper's `public function InitTrig` is `InitTrig_<scope>` (the
/// trigger's own), and `a:X` takes any operand before it (`X[a]`).
#[test]
fn a_public_inittrig_and_colon_operands() {
    let common = env();
    let src = "\
globals
    integer array X
endglobals
scope Spell
    public function InitTrig takes nothing returns nothing
    endfunction
endscope
struct D extends array
    integer v
endstruct
function f takes nothing returns integer
    return 2
endfunction
function main takes nothing returns nothing
    local integer i = 1
    call InitTrig_Spell()
    set X[f():X] = (i + 1):X
    set counts[1]:X = i:X
    set i:D.v = i:D.v + 1
endfunction
";
    let p = Parser::parse_str_with(src, crate::Dialect::VJass).unwrap_or_else(|e| panic!("{}: {}", e.line, e.message));
    assert_eq!(check(&p, &[&common]).into_iter().map(|d| (d.line, d.message)).collect::<Vec<_>>(), []);
}

/// `hidden-field`: a child's field named as its parent's (or its module's)
/// is a second one; a private one of the parent's, a static one aren't.
#[test]
fn a_childs_field_of_its_parents_name() {
    let src = "\
struct P
    boolean q = false
    private integer own
endstruct
struct M extends P
endstruct
struct C extends M
    boolean q = true
    integer own
    static boolean s
endstruct
";
    let found = found_vjass(src);
    assert_eq!(found.iter().map(|f| (f.0, f.1)).collect::<Vec<_>>(), [(8, "hidden-field")], "{found:?}");
    assert!(found[0].2.contains("'P', which 'C' extends"), "{found:?}");
}

/// `array-bounds`: an index written as a number, outside the size declared.
#[test]
fn an_index_outside_the_size_declared() {
    let src = "\
globals
    integer array A[31]
    integer array Any
endglobals
struct S
    integer array f[4]
    method m takes nothing returns nothing
        set f[4] = 1
        set this.f[3] = 1
        set this.f[4] = this.f[5]
    endmethod
endstruct
function F takes nothing returns nothing
    local integer array B
    set A[30] = A[31]
    set A[-1] = 0
    set Any[8000] = 0
    set B[40] = 0
endfunction
";
    let found: Vec<(usize, &str)> = found_vjass(src).iter().map(|f| (f.0, f.1)).collect();
    assert_eq!(found, [(8, "array-bounds"), (10, "array-bounds"), (10, "array-bounds"), (15, "array-bounds"), (16, "array-bounds")]);
}

/// Sizes and indexes worked out of constants and arithmetic.
#[test]
fn an_index_worked_out_of_constants() {
    let src = "\
globals
    constant integer N = 4
    constant integer M = N * 2 - 1
    integer array A[N + 1]
    integer changing = 3
endglobals
function F takes nothing returns nothing
    local integer N2 = 9
    set A[N] = 0
    set A[N + 1] = 0
    set A[M] = 0
    set A[changing + 9] = 0
    set A[N2] = 0
    set A[M / 0] = 0
endfunction
";
    let found: Vec<(usize, &str)> = found_vjass(src).iter().map(|f| (f.0, f.1)).collect();
    assert_eq!(found, [(10, "array-bounds"), (11, "array-bounds")]);
}

/// Calls of functions declared nowhere: their arguments' types and what's
/// wanted of them.
#[test]
fn calls_of_functions_declared_nowhere() {
    let src = "\
native GetUnitX takes unit u returns real
function F takes unit u returns boolean
    local integer i = ReadMemory(0x6F000000 + 8)
    call WriteMemory(i, 1.5, \"x\")
    set i = ReadMemory(i)
    if IsOn() then
        return Check(u, GetUnitX(u))
    endif
    return false
endfunction
";
    let p = crate::parse_with(src, crate::lexer::Dialect::VJass).unwrap();
    let u: Vec<(String, Vec<Option<String>>, Option<String>, bool)> = unknown_calls(&p, &[]).into_iter().map(|u| (u.name, u.args, u.returns, u.statement)).collect();
    let s = |x: &str| Some(x.to_string());
    assert_eq!(
        u,
        [
            ("ReadMemory".into(), vec![s("integer")], s("integer"), false),
            ("WriteMemory".into(), vec![s("integer"), s("real"), s("string")], None, true),
            ("ReadMemory".into(), vec![s("integer")], s("integer"), false),
            ("IsOn".into(), vec![], s("boolean"), false),
            ("Check".into(), vec![s("unit"), s("real")], s("boolean"), false),
        ]
    );
}

/// A counting loop's last round goes past the array; what's under a
/// condition, a loop with another way out, one that stops in time: nothing.
#[test]
fn an_index_of_a_loops_variable() {
    let common = env();
    let of = |size: usize, body: &str| {
        let src = format!("globals\n    integer array A[{size}]\nendglobals\nfunction F takes nothing returns nothing\n    local integer i = 0\n    loop\n{body}    endloop\nendfunction\n");
        found(&src, &[&common]).into_iter().filter(|(_, r, _)| *r == rule::ARRAY_BOUNDS).map(|(l, _, m)| (l, m)).collect::<Vec<_>>()
    };
    let last = "'A' has 31 elements, 0 to 30: there's no 31 (the loop's last round: i = 31)".to_string();
    assert_eq!(of(31, "        exitwhen i > 31\n        set A[i] = 1\n        set i = i + 1\n"), [(8, last.clone())]);
    assert_eq!(of(31, "        set A[i] = 1\n        set i = i + 1\n        exitwhen i > 31\n"), [(7, last.clone())]);
    assert_eq!(of(31, "        set i = i + 1\n        exitwhen i > 31\n        set A[i] = 1\n"), [(9, last)]);
    assert_eq!(of(32, "        exitwhen i > 31\n        set A[i] = 1\n        set i = i + 1\n"), []);
    assert_eq!(of(31, "        exitwhen i == 31\n        set A[i] = 1\n        set i = i + 1\n"), []);
    assert_eq!(of(31, "        exitwhen i > 31\n        if i < 31 then\n            set A[i] = 1\n        endif\n        set i = i + 1\n"), []);
    assert_eq!(of(31, "        exitwhen i > 31\n        exitwhen A[0] == 1\n        set A[i] = 1\n        set i = i + 1\n"), []);
    assert_eq!(of(31, "        exitwhen i > 31\n        set A[i] = 1\n        set i = i + 2\n"), []);
}
