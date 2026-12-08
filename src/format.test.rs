use super::*;
use parser_rs::apply_edits;

fn fmt(src: &str, dialect: Dialect) -> String {
    let out = apply_edits(src, &format(src, dialect, "    ", 1..=usize::MAX));
    assert_eq!(line_count(&out), line_count(src), "a formatter keeps every line");
    out
}

#[test]
fn indents_functions_ifs_and_loops() {
    let src = "\
globals
integer x = 0
        endglobals
  function F takes nothing returns nothing
local integer i = 0
loop
exitwhen i > 10
if i == 1 then
call DoNothing()
    elseif i == 2 then
set x = 1
        else
// a comment
set x = 2
endif
set i = i + 1
endloop
     endfunction
";
    let want = "\
globals
    integer x = 0
endglobals
function F takes nothing returns nothing
    local integer i = 0
    loop
        exitwhen i > 10
        if i == 1 then
            call DoNothing()
        elseif i == 2 then
            set x = 1
        else
            // a comment
            set x = 2
        endif
        set i = i + 1
    endloop
endfunction
";
    assert_eq!(fmt(src, Dialect::JassVm), want);
}

#[test]
fn a_string_going_on_stays() {
    let src = "function F takes nothing returns nothing\ncall BJDebugMsg(\"a\n  b\")\nendfunction\n";
    assert_eq!(
        fmt(src, Dialect::JassVm),
        "function F takes nothing returns nothing\n    call BJDebugMsg(\"a\n  b\")\nendfunction\n"
    );
}

#[test]
fn vjass_blocks_and_modifiers() {
    let src = "\
library L initializer Init requires R
private keyword K
function interface Callback takes nothing returns nothing
interface I
method m takes nothing returns nothing
endinterface
struct S extends I
static integer n = 0
private static method create takes nothing returns thistype
static if DEBUG then
debug call BJDebugMsg(\"x\")
endif
return 0
endmethod
endstruct
module M
endmodule
private function Init takes nothing returns nothing
/* a
   b */
endfunction
endlibrary
";
    let want = "\
library L initializer Init requires R
    private keyword K
    function interface Callback takes nothing returns nothing
    interface I
        method m takes nothing returns nothing
    endinterface
    struct S extends I
        static integer n = 0
        private static method create takes nothing returns thistype
            static if DEBUG then
                debug call BJDebugMsg(\"x\")
            endif
            return 0
        endmethod
    endstruct
    module M
    endmodule
    private function Init takes nothing returns nothing
        /* a
           b */
    endfunction
endlibrary
";
    assert_eq!(fmt(src, Dialect::VJass), want);
}

#[test]
fn library_is_a_name_in_plain_jass() {
    let src = "function library takes nothing returns nothing\nendfunction\n";
    assert_eq!(fmt(src, Dialect::JassVm), src);
}

#[test]
fn embedded_zinc_is_formatted_as_zinc() {
    let src = "\
  //! zinc
library A {
function f() {
x = 1;
}
}
    //! endzinc
function G takes nothing returns nothing
endfunction
";
    let want = "\
//! zinc
library A {
    function f() {
        x = 1;
    }
}
//! endzinc
function G takes nothing returns nothing
endfunction
";
    assert_eq!(fmt(src, Dialect::VJass), want);
}

#[test]
fn a_textmacro_moves_with_its_directive() {
    let src = "\
library L
//! textmacro T takes NAME
  function $NAME$ takes nothing returns nothing
  endfunction
//! endtextmacro
endlibrary
";
    let want = "\
library L
    //! textmacro T takes NAME
      function $NAME$ takes nothing returns nothing
      endfunction
    //! endtextmacro
endlibrary
";
    assert_eq!(fmt(src, Dialect::VJass), want);
}

#[test]
fn an_unclosed_block_and_a_stray_end() {
    assert_eq!(fmt("endif\nfunction F\ncall X()\n", Dialect::JassVm), "endif\nfunction F\n    call X()\n");
}

#[test]
fn an_unterminated_zinc_block_goes_to_the_end() {
    assert_eq!(fmt("//! zinc\nlibrary A {\nx;\n", Dialect::VJass), "//! zinc\nlibrary A {\n    x;\n");
}

#[test]
fn spaces_operators_and_commas() {
    let src = "function F takes nothing returns nothing\nset dist=SquareRoot((GetUnitX(u)-x)*(GetUnitX(u)-x)+(GetUnitY(u)-y)*(GetUnitY(u)-y))\ncall F(a,b,-1)\nreturn -x\nendfunction\n";
    let want = "function F takes nothing returns nothing\n    set dist = SquareRoot((GetUnitX(u) - x) * (GetUnitX(u) - x) + (GetUnitY(u) - y) * (GetUnitY(u) - y))\n    call F(a, b, -1)\n    return -x\nendfunction\n";
    assert_eq!(fmt(src, Dialect::JassVm), want);
}

#[test]
fn spacing_keeps_unary_signs_and_spaces_there() {
    let src = "set x = a - -1\nset y=(-a)*-b\nset z = a  +  b\nif x>=1 and y!=2 then\nendif\nset s=\"a+b,c\" // x+y,z\n";
    let want = "set x = a - -1\nset y = (-a) * -b\nset z = a  +  b\nif x >= 1 and y != 2 then\nendif\nset s = \"a+b,c\" // x+y,z\n";
    assert_eq!(fmt(src, Dialect::JassVm), want);
}

#[test]
fn spacing_leaves_embedded_blocks() {
    let src = "//! textmacro T\nset x=$A$+1\n//! endtextmacro\nset y=1\n";
    let out = fmt(src, Dialect::VJass);
    assert!(out.contains("set x=$A$+1"), "{out}");
    assert!(out.contains("set y = 1"), "{out}");
}

#[test]
fn spacing_parts_words_and_brackets() {
    let src = "if(a and b)or(c)then\nendif\nif x and(y or z)and not(w)then\nendif\nexitwhen(i>n)\nreturn(a[1])and b\n";
    let want = "if (a and b) or (c) then\nendif\nif x and (y or z) and not (w) then\nendif\nexitwhen (i > n)\nreturn (a[1]) and b\n";
    assert_eq!(fmt(src, Dialect::JassVm), want);
}
