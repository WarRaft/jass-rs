use super::*;

#[test]
fn not_equal_to_either_is_always_true() {
    let src = "function F takes integer i, destructable d returns boolean\n    if GetDestructableTypeId(d) != 'B00V' or GetDestructableTypeId(d) != 'B00S' then\n        return true\n    endif\n    if i == 1 and i == 2 then\n        return true\n    endif\n    if i != 1 and i != 2 then\n        return true\n    endif\n    if i != 1 or i != 1 then\n        return true\n    endif\n    return i == 1 or i == 2\nendfunction\n";
    let p = crate::parse_with(src, crate::Dialect::JassVm).unwrap();
    let lines: Vec<usize> = lint(&p, src).iter().map(|d| d.line).collect();
    assert_eq!(lines, [2, 5]);
}
