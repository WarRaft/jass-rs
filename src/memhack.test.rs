use super::*;

fn found(src: &str) -> Vec<(usize, &'static str)> {
    let p = crate::parse_with(src, crate::lexer::Dialect::VJass).unwrap();
    let mut d: Vec<(usize, &'static str)> = lint(&p).iter().map(|d| (d.line, d.rule)).collect();
    d.sort();
    d
}

#[test]
fn typecasts_and_addresses() {
    let src = "\
globals
    integer array l__bytecode
    code l__Code
    integer Same
    string Site = \"see https://warraft.org\"
endglobals
native C2I takes code c returns integer
function I2C takes integer i returns code
    return null
endfunction
function GetHero takes integer i returns unit
    return null
endfunction
function Typecast takes nothing returns nothing
    local integer bytecode
    local integer Code
    local integer Same
    call DisplayTextToPlayer(Player(0), 0, 0, \"10.0.0.1 and 1.26.0.6401\")
endfunction
";
    assert_eq!(
        found(src),
        [(5, rule::NETWORK_ADDRESS), (7, rule::MEMHACK), (8, rule::MEMHACK), (15, rule::MEMHACK), (16, rule::MEMHACK), (18, rule::NETWORK_ADDRESS)]
    );
    assert!(!is_address("1.26.0.6401") && !is_address("version 1.2.3") && is_address("192.168.1.1:6112"));
}
