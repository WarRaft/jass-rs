use super::*;

fn close(src: &str, line: usize) -> Option<Close> {
    let text = src.lines().nth(line - 1).unwrap_or("");
    close_after(&blocks(src, Dialect::VJass), text, Dialect::VJass, line)
}

#[test]
fn blocks_by_their_words() {
    let src = "library L\n    function F takes nothing returns nothing\n        if a then\n        elseif b then\n        else\n        endif\n        loop\n        endloop\n    endfunction\n    interface I\n        method m takes nothing returns nothing\n    endinterface\nendlibrary\n";
    let b = blocks(src, Dialect::VJass);
    let got: Vec<(&str, usize, Vec<usize>, Option<usize>)> = b.iter().map(|b| (b.opener, b.line, b.parts.clone(), b.end)).collect();
    assert_eq!(got, [("library", 1, vec![], Some(13)), ("function", 2, vec![], Some(9)), ("if", 3, vec![4, 5], Some(6)), ("loop", 7, vec![], Some(8)), ("interface", 10, vec![], Some(12))]);
}

#[test]
fn a_line_break_closes_what_is_left_open() {
    // `loop` typed in a function.
    let src = "function F takes nothing returns nothing\n    loop\n    \nendfunction\n";
    assert_eq!(close(src, 2), Some(Close { closer: Some("endloop"), insert: None }));
    // `if` without `then`: both.
    let src = "function F takes nothing returns nothing\n    if true\n    \nendfunction\n";
    assert_eq!(close(src, 2), Some(Close { closer: Some("endif"), insert: Some((12, " then")) }));
    // `if ... then` open.
    let src = "function F takes nothing returns nothing\n    if true then\n    \nendfunction\n";
    assert_eq!(close(src, 2).and_then(|c| c.closer), Some("endif"));
    // Closed already: nothing.
    let src = "function F takes nothing returns nothing\n    if true then\n    endif\nendfunction\n";
    assert_eq!(close(src, 2), None);
    // An if typed above another's endif: the endif is the other's.
    let src = "function F takes nothing returns nothing\n    if a then\n        if b then\n        \n    endif\nendfunction\n";
    assert_eq!(close(src, 3).and_then(|c| c.closer), Some("endif"));
    // `elseif` without `then`: its `then`, no closer.
    let src = "function F takes nothing returns nothing\n    if a then\n    elseif b\n    \n    endif\nendfunction\n";
    assert_eq!(close(src, 3), Some(Close { closer: None, insert: Some((13, " then")) }));
    // A function, globals, a struct and its method, a directive.
    assert_eq!(close("function F takes nothing returns nothing\n", 1).and_then(|c| c.closer), Some("endfunction"));
    assert_eq!(close("globals\n", 1).and_then(|c| c.closer), Some("endglobals"));
    assert_eq!(close("struct S\n    method m takes nothing returns nothing\n    \nendstruct\n", 2).and_then(|c| c.closer), Some("endmethod"));
    assert_eq!(close("//! textmacro M takes A\n", 1).and_then(|c| c.closer), Some("//! endtextmacro"));
    // What has no body: nothing.
    assert_eq!(close("function interface F takes nothing returns nothing\n", 1), None);
    assert_eq!(close("interface I\n    method m takes nothing returns nothing\n    \nendinterface\n", 2), None);
}

#[test]
fn cjass_braces() {
    let b = braces("void f() {\n    s = \"{\"\n}\n");
    assert_eq!(b.iter().map(|b| (b.line, b.end)).collect::<Vec<_>>(), [(1, Some(3))]);
    assert!(braces("function F takes nothing returns nothing\n").is_empty());
}
