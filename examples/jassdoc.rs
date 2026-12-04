//! Reads every declaration's doc comment of jassdoc's files (`JASSDOC`:
//! its folder): how many have one, params, tags.
fn main() {
    let dir = std::env::var("JASSDOC").expect("JASSDOC");
    for f in ["common.j", "Blizzard.j", "common.ai"] {
        let src = std::fs::read_to_string(format!("{dir}/{f}")).unwrap();
        let (mut decls, mut with, mut params, mut unknown_params) = (0, 0, 0, 0);
        let mut tags = std::collections::BTreeMap::new();
        for (i, l) in parser_rs::lines::lines(&src).enumerate() {
            let t = l.trim_start();
            if !(t.starts_with("native ") || t.starts_with("constant native ") || t.starts_with("function ")) { continue }
            decls += 1;
            let Some(c) = jass_rs::doc::comment_above(&src, i + 1) else { continue };
            with += 1;
            let d = jass_rs::doc::parse(&c);
            let takes: Vec<&str> = t.split(" takes ").nth(1).unwrap_or("").split(" returns ").next().unwrap_or("").split(',').filter_map(|a| a.split_whitespace().nth(1)).collect();
            for p in &d.params { params += 1; if !takes.contains(&p.name.as_str()) { unknown_params += 1; if unknown_params < 4 { eprintln!("{f}:{} @param {} not in {takes:?}", i + 1, p.name) } } }
            for (t, _) in &d.tags { *tags.entry(t.clone()).or_insert(0) += 1 }
        }
        println!("{f}: {decls} declarations, {with} documented, {params} @param ({unknown_params} naming no argument), tags {tags:?}");
    }
}
