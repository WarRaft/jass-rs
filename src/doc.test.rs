use super::*;

const JASSDOC: &str = "type unit extends widget\n\n/**\nCreates a unit.\nIt faces `face`.\n\n@param id The owner.\n@param unitid @rawcode unit The unit's type.\n@param face In degrees,\nfrom east.\n\n@note Fails for a building\non a bad spot.\n@async\n@patch 1.00\n*/\nnative CreateUnit takes player id, integer unitid, real x, real y, real face returns unit\n";

#[test]
fn a_jassdoc_comment_read() {
    let text = comment_above(JASSDOC, 17).unwrap();
    assert!(text.starts_with("Creates a unit.") && text.ends_with("@patch 1.00"), "{text}");
    let d = parse(&text);
    assert_eq!(d.text, "Creates a unit.\nIt faces `face`.");
    assert_eq!(d.params.len(), 3);
    assert_eq!(d.meaning("unitid"), Some(&Meaning::Rawcode(vec![ObjectKind::Unit])));
    assert_eq!((d.params[1].text.as_str(), d.params[2].text.as_str()), ("The unit's type.", "In degrees,\nfrom east."));
    assert_eq!(d.tags, [("note".to_string(), "Fails for a building\non a bad spot.".to_string()), ("async".into(), String::new()), ("patch".into(), "1.00".into())]);
    let md = d.markdown();
    assert!(md.contains("- `unitid` *(unit id)* — The unit's type.") && md.contains("**Note:** Fails") && md.contains("*Since patch 1.00.*"), "{md}");
}

#[test]
fn slashes_stars_and_meanings() {
    // `//` lines, a directive and a rule above end it.
    let src = "//! zinc\n//==========\n// Tints a unit.\n// @color r g b a\n// @param path @file\n// @param kind @rawcode unit|item\n// @param f @frame A frame.\nfunction F takes nothing returns nothing\n";
    let d = parse(&comment_above(src, 8).unwrap());
    assert_eq!((d.text.as_str(), d.colors.clone()), ("Tints a unit.", vec![vec!["r".to_string(), "g".into(), "b".into(), "a".into()]]));
    assert_eq!(d.meaning("path"), Some(&Meaning::File));
    assert_eq!(d.meaning("kind"), Some(&Meaning::Rawcode(vec![ObjectKind::Unit, ObjectKind::Item])));
    assert_eq!((d.meaning("f"), d.params[2].text.as_str()), (Some(&Meaning::Frame), "A frame."));
    // Javadoc's stars; none above; a blank line between isn't its.
    let src = "/**\n * Stars.\n * @param x @rawcode\n */\nfunction G takes integer x returns nothing\n\nfunction H takes nothing returns nothing\n";
    let d = parse(&comment_above(src, 5).unwrap());
    assert_eq!((d.text.as_str(), d.meaning("x")), ("Stars.", Some(&Meaning::Rawcode(Vec::new()))));
    assert_eq!(comment_above(src, 7), None);
    assert_eq!(comment_above("function A takes nothing returns nothing\n", 1), None);
}

#[test]
fn patches_say_whose_version() {
    let d = parse("Text.\n@patch Blizzard 1.31.0.11889\n@patch UjAPI 1.0.1.9 or earlier\n@patch 1.00");
    assert_eq!(d.patches(), vec![("Blizzard", "1.31.0.11889"), ("UjAPI", "1.0.1.9")]);
}

#[test]
fn a_declaration_commented_out_is_no_doc() {
    let src = "// Of the frames.\n// native Old\t\ttakes boolean flag returns nothing // not active\nnative New takes nothing returns nothing\n// Says it.\nnative Next takes nothing returns nothing\n// native speakers know\nnative Last takes nothing returns nothing\n";
    assert_eq!(comment_above(src, 3), None);
    assert_eq!(comment_above(src, 5).as_deref(), Some("Says it."));
    assert_eq!(comment_above(src, 7).as_deref(), Some("native speakers know"));
}
