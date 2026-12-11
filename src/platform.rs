//! A platform's own declarations (`jvm`: what wc3-run gives a map besides
//! the game's `common.j`), as JASS: every declaration of
//! [`crate::declarations::DECLARATIONS`] whose doc has a `@patch` of that
//! platform. The site's posts are where they're said (a `## jvm` part
//! with `> [!PATCH] jvm 0.1`); a build for the platform (`[build]
//! script=jvm`) and the editor read them so, a map declaring none of them.

/// `platform`'s declarations as a script: its types (each after the one
/// it extends), its natives, then its globals; those `skip` says (the
/// game's `common.j` has them already) left out. Empty when it has none.
pub fn script(platform: &str, skip: &dyn Fn(&str) -> bool) -> String {
    let mut types: Vec<(&str, &str, &str)> = Vec::new();
    let mut natives = Vec::new();
    let mut globals = Vec::new();
    for (name, declaration, text) in crate::declarations::DECLARATIONS {
        if skip(name) || !crate::doc::parse(text).patches().iter().any(|(who, _)| *who == platform) {
            continue;
        }
        let words: Vec<&str> = declaration.split_whitespace().collect();
        match words.as_slice() {
            ["type", _, "extends", parent, ..] => types.push((name, parent, declaration)),
            ["native", ..] | ["constant", "native", ..] => natives.push(*declaration),
            _ => globals.push(*declaration),
        }
    }
    if types.is_empty() && natives.is_empty() && globals.is_empty() {
        return String::new();
    }
    let mut out = format!("// {platform}'s declarations (made of warraft.org's posts: edit those, not this)\n");
    // A type after its parent when that's one of these.
    let mut done: Vec<&str> = Vec::new();
    while done.len() < types.len() {
        let before = done.len();
        for (name, parent, declaration) in &types {
            if !done.contains(name) && (done.contains(parent) || !types.iter().any(|(n, ..)| n == parent)) {
                done.push(name);
                out += declaration;
                out.push('\n');
            }
        }
        if done.len() == before {
            break;
        }
    }
    for n in natives {
        out += n;
        out.push('\n');
    }
    if !globals.is_empty() {
        out += "globals\n";
        for g in globals {
            out += "    ";
            out += g;
            out.push('\n');
        }
        out += "endglobals\n";
    }
    out
}

#[cfg(test)]
#[path = "platform.test.rs"]
mod tests;
