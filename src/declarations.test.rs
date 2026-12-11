use super::*;

#[test]
fn a_posts_text_as_a_doc_comments() {
    let post = "<title>Sin</title>\n<declaration>native Sin takes real radians returns real</declaration>\n\nThe sine.\n@not a tag\n\n> [!PARAM] radians\n> The input\n> radians.\n\n> [!PURE]\n\n> [!PATCH] Blizzard 1.00";
    assert_eq!(doc_of_post(post), "The sine.\n @not a tag\n@param radians The input radians.\n@pure\n@patch Blizzard 1.00");
}

#[test]
fn a_base_given_is_what_is_read_after() {
    // The fixture's (under test) before.
    assert!(post_url("Sin").is_some_and(|u| u.starts_with("https://warraft.org/post/")));
    let first = current().generation;
    let made = Made::<usize>::new();
    assert_eq!(*made.get(|b| b.by_name.len()), current().by_name.len());
    let mut all: Vec<(String, Declaration)> = current().by_name.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    all.push(("Mine".into(), Declaration { declaration: "native Mine takes nothing returns nothing".into(), text: String::new(), post: "1".into() }));
    let n = all.len();
    set("https://example.org/", all);
    assert_eq!(current().generation, first + 1);
    assert_eq!(*made.get(|b| b.by_name.len()), n, "made again");
    assert_eq!(post_url("Mine").as_deref(), Some("https://example.org/post/1"));
}
