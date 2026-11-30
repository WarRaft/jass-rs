use super::*;

#[test]
fn source_finds_text_by_line_and_column() {
    let src = Source::new("set a = 'Ab'\r\nset b = 1.5\nx\n");
    assert_eq!(src.text_of(Span::new(1, 9, 1, 13)), Some("'Ab'"));
    assert_eq!(src.text_at(Span::new(2, 9, 2, 12)), Some("1.5"));
    // To the end of the line, without its line break.
    assert_eq!(src.text_at(Span::new(1, 9, 1, 99)), Some("'Ab'"));
    // Several lines: text_of only.
    assert_eq!(src.text_of(Span::new(2, 9, 3, 2)), Some("1.5\nx"));
    assert_eq!(src.text_at(Span::new(2, 9, 3, 2)), None);
    // No such line.
    assert_eq!(src.text_at(Span::new(4, 1, 4, 2)), None);
    assert_eq!(src.text_of(Span::new(9, 1, 9, 2)), None);
}

#[test]
fn source_counts_columns_in_characters() {
    let src = Source::new("// ё\nset s = 'ё'\n");
    assert_eq!(src.text_of(Span::new(2, 9, 2, 12)), Some("'ё'"));
    assert_eq!(src.text_at(Span::new(2, 9, 2, 12)), Some("'ё'"));
}

#[test]
fn source_breaks_lines_at_a_lone_carriage_return() {
    // As the lexer reads any code: a lone `\r` ends a line, a comment's too.
    let text = "globals\rreal r = 1.5 // a\rb\rendglobals\r";
    let src = Source::new(text);
    assert_eq!(src.text_at(Span::new(2, 10, 2, 13)), Some("1.5"));
    assert_eq!(src.text_at(Span::new(3, 1, 3, 2)), Some("b"));
}

/// A map's script with lone carriage returns (protected maps have them):
/// its numbers read where they are, no panic.
#[test]
fn strict_lint_reads_numbers_after_lone_carriage_returns() {
    let text = "globals\rinteger a = 0\rendglobals\rfunction f takes nothing returns nothing\rcall SetPlayerColor(Player(9), ConvertPlayerColor(9))\rset a = 99999999999\rcall TriggerSleepAction(1.0)\rendfunction\r";
    let program = crate::parse_with(text, crate::Dialect::Strict).unwrap();
    let options = Options { source: Some(text), ..Default::default() };
    let diags = crate::lint_with(&program, &options);
    let overflow: Vec<_> = diags.iter().filter(|d| d.rule == crate::lint::rule::NUMBER_OVERFLOW).map(|d| (d.line, d.message.clone())).collect();
    assert_eq!(overflow.len(), 1, "{overflow:?}");
    assert_eq!(overflow[0].0, 6);
    assert!(overflow[0].1.starts_with("99999999999 "), "{overflow:?}");
}

/// As the game read them (wc3-run's tests/maps/literals, 1.26).
#[test]
fn reals_as_the_game_reads_them() {
    assert_eq!(real_misread("1.5"), None);
    assert_eq!(real_misread("\rc"), None);
    assert_eq!(real_misread("ll"), None);
    assert_eq!(real_misread("0.0000000001"), None);
    assert_eq!(real_misread("1.00000000000000000001"), None);
    assert_eq!(real_misread("2147483647.0"), None);
    assert_eq!(real_misread("2147483648.0").as_deref(), Some("-2147483600"));
    assert_eq!(real_misread("9999999999.0").as_deref(), Some("1410065400"));
    assert_eq!(real_misread("3.14159265358979").as_deref(), Some("-1.4920541"));
    assert_eq!(real_misread("0.1234567891").as_deref(), Some("0.8755394"));
    assert_eq!(real_misread("4294967297.5").as_deref(), Some("1.5"));
}
