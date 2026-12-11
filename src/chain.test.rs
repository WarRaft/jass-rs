use super::*;

#[test]
fn guards_then_a_return_are_a_chain() {
    let src = "function A takes nothing returns boolean\n    if not (x) then\n        return false\n    endif\n    return true\nendfunction\n\
function B takes nothing returns boolean\n    if (x) then\n        return true\n    endif\n    call F()\n    return false\nendfunction\n\
function C takes nothing returns boolean\n    if (x) then\n        return true\n    else\n        return false\n    endif\n    return false\nendfunction\n\
function D takes nothing returns integer\n    if (x) then\n        return 1\n    endif\n    return 0\nendfunction\n";
    let p = crate::parse_with(src, crate::Dialect::JassVm).unwrap();
    let names: Vec<&str> = found(&p).iter().map(|f| f.sig.name.as_str()).collect();
    assert_eq!(names, ["A"]);
    assert_eq!(lint(&p).len(), 1);
}
