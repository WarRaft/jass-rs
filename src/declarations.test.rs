use super::*;

#[test]
fn a_posts_text_as_a_doc_comments() {
    let post = "<title>Sin</title>\n<declaration>native Sin takes real radians returns real</declaration>\n\nThe sine.\n@not a tag\n\n> [!PARAM] radians\n> The input\n> radians.\n\n> [!PURE]\n\n> [!PATCH] Blizzard 1.00";
    assert_eq!(doc_of_post(post), "The sine.\n @not a tag\n@param radians The input radians.\n@pure\n@patch Blizzard 1.00");
}

#[test]
fn declarations_given_a_part_at_a_time() {
    // The fixture's (under test) before.
    assert!(post_url("Sin").is_some_and(|u| u.starts_with("https://warraft.org/post/")));
    let first = current().generation;
    let made = Made::<usize>::new();
    assert_eq!(*made.get(|b| b.by_name.len()), current().by_name.len());
    // Wanted: looked up, not there.
    assert_eq!(post_url("Mine"), None);
    assert!(take_wanted().contains(&"Mine".to_string()));
    let n = current().by_name.len();
    add("https://example.org/", [("Mine".to_string(), Some(Declaration { declaration: "native Mine takes nothing returns nothing".into(), text: String::new(), post: "1".into() }))]);
    assert!(current().generation > first);
    assert_eq!(*made.get(|b| b.by_name.len()), n + 1, "made again");
    assert_eq!(post_url("Mine").as_deref(), Some("https://example.org/post/1"));
    add("https://example.org/", [("Mine".to_string(), None)]);
    assert_eq!(current().by_name.len(), n, "gone");
}
