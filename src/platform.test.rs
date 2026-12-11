use super::*;

#[test]
fn jvms_declarations_parse_in_order() {
    let s = script("jvm", &|_| false);
    // A type before what uses it, natives before the constants they make.
    let at = |w: &str| s.find(w).unwrap_or_else(|| panic!("{w} missing:\n{s}"));
    assert!(at("type framehandle extends") < at("native BlzGetOriginFrame"));
    assert!(at("native ConvertOriginFrameType") < at("ORIGIN_FRAME_GAME_UI"));
    assert!(at("FRAMEPOINT_BOTTOMRIGHT") > at("globals"));
    assert!(crate::parse(&s).is_ok(), "{s}");
    // Not the game's own, nor another platform's alone.
    assert!(!s.contains("native CreateUnit "));
    assert!(!s.contains("ABILITY_BF_BONUS_IN_PERCENT"));
}

#[test]
fn what_the_game_has_is_left_out() {
    let s = script("jvm", &|n| n == "framehandle");
    assert!(!s.contains("type framehandle"));
    assert!(s.contains("native BlzGetOriginFrame"));
    assert_eq!(script("nobody", &|_| false), "");
}
