//! The game's declarations: every native, function, type and global of
//! the game's scripts a warraft.org post describes, its declaration, its
//! doc comment's text (`crate::doc::parse`) and its post. Not built in:
//! given while running, a part at a time ([`add`]), by whoever has them
//! (wc3-rs: the editor asks the site for those wanted and keeps them).
//! A name looked up and not found is wanted ([`missed`], [`take_wanted`]):
//! the one who gives them asks for it. Without one, a game's name is only
//! what its scripts declare (no `@pure`, no description, no link).

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// One declaration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declaration {
    pub declaration: String,
    /// Its doc comment's text: the post's ([`doc_of_post`]).
    pub text: String,
    /// Its post's id.
    pub post: String,
}

/// The declarations by name, and the site they're of.
#[derive(Debug, Default)]
pub struct Base {
    pub site: String,
    pub by_name: HashMap<String, Declaration>,
    /// Its number: another for each [`set`] (what's made of it is made again).
    pub generation: u64,
}

static BASE: RwLock<Option<Arc<Base>>> = RwLock::new(None);

/// The base given last (an empty one before).
pub fn current() -> Arc<Base> {
    if let Some(b) = BASE.read().unwrap().as_ref() {
        return b.clone();
    }
    let mut w = BASE.write().unwrap();
    w.get_or_insert_with(|| Arc::new(first())).clone()
}

/// The base before any is given: none (under test, a few of the site's).
fn first() -> Base {
    #[cfg(test)]
    {
        let few: &[(&str, &str, &str, &str)] = include!("declarations.fixture.rs");
        let by_name = few.iter().map(|(n, d, t, p)| (n.to_string(), Declaration { declaration: d.to_string(), text: doc_of_post(t), post: p.to_string() })).collect();
        return Base { site: "https://warraft.org".into(), by_name, generation: 0 };
    }
    #[allow(unreachable_code)]
    Base::default()
}

/// A post's text (as the site gives it) as a doc comment's: its
/// description (the post's head, `<title>` and the like, left out), then
/// a tag a callout (`> [!PURE]` → `@pure`, `> [!PARAM] x` and its lines
/// → `@param x …`).
pub fn doc_of_post(text: &str) -> String {
    const HEAD: &[&str] = &["title", "declaration", "lang", "tags", "author", "translation"];
    let head = |l: &str| {
        let l = l.trim();
        HEAD.iter().any(|h| l.starts_with(&format!("<{h}>")) && l.ends_with(&format!("</{h}>")))
    };
    let callout = |l: &str| {
        let rest = l.strip_prefix('>')?.trim_start().strip_prefix("[!")?;
        let end = rest.find(']')?;
        let name = &rest[..end];
        (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic())).then(|| (name.to_ascii_lowercase(), rest[end + 1..].trim().to_string()))
    };
    let mut desc: Vec<String> = Vec::new();
    let mut tags: Vec<(String, Vec<String>)> = Vec::new();
    let mut open = false;
    for line in text.replace("\r\n", "\n").split('\n') {
        if head(line) {
            continue;
        }
        if let Some((name, words)) = callout(line) {
            tags.push((name, vec![words]));
            open = true;
            continue;
        }
        if open && let Some(more) = line.strip_prefix('>') {
            tags.last_mut().unwrap().1.push(more.trim().to_string());
            continue;
        }
        if open && line.trim().is_empty() {
            open = false;
            continue;
        }
        open = false;
        // A description line starting with @ would read as a tag.
        desc.push(if line.trim_start().starts_with('@') { format!(" {line}") } else { line.to_string() });
    }
    let body = desc.join("\n").trim().to_string();
    let mut parts: Vec<String> = if body.is_empty() { Vec::new() } else { vec![body] };
    for (name, words) in tags {
        let words: Vec<&str> = words.iter().map(String::as_str).filter(|w| !w.is_empty()).collect();
        parts.push(format!("@{name} {}", words.join(" ")).trim_end().to_string());
    }
    parts.join("\n")
}

/// Declarations given: `(name, Some(declaration))` added or changed,
/// `(name, None)` gone (its post no longer says it), each text a doc
/// comment's ([`doc_of_post`] of a post's). The names whose declarations
/// are other than before; some, or another site: what's made of the base
/// is made again.
pub fn add(site: &str, given: impl IntoIterator<Item = (String, Option<Declaration>)>) -> Vec<String> {
    let mut w = BASE.write().unwrap();
    let old = w.get_or_insert_with(|| Arc::new(first()));
    let site = site.trim_end_matches('/');
    let given: Vec<_> = given.into_iter().filter(|(name, d)| old.by_name.get(name) != d.as_ref()).collect();
    if given.is_empty() && old.site == site {
        return Vec::new();
    }
    let mut by_name = old.by_name.clone();
    let mut changed = Vec::new();
    for (name, d) in given {
        changed.push(name.clone());
        match d {
            Some(d) => by_name.insert(name, d),
            None => by_name.remove(&name),
        };
    }
    *w = Some(Arc::new(Base { site: site.to_string(), by_name, generation: old.generation + 1 }));
    changed
}

static WANTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// `name` looked up among the game's and not there: wanted, unless the
/// base has it (as another kind of declaration).
pub fn missed(name: &str) {
    if current().by_name.contains_key(name) {
        return;
    }
    let mut w = WANTED.lock().unwrap();
    if !w.iter().any(|n| n == name) {
        w.push(name.to_string());
    }
}

/// The names wanted since the last call.
pub fn take_wanted() -> Vec<String> {
    std::mem::take(&mut *WANTED.lock().unwrap())
}

/// `name`'s post on the site: its address.
pub fn post_url(name: &str) -> Option<String> {
    let b = current();
    let Some(d) = b.by_name.get(name).filter(|d| !d.post.is_empty()) else {
        missed(name);
        return None;
    };
    Some(format!("{}/post/{}", b.site, d.post))
}

/// What's made of the base (`make` of it), made again when it changes.
pub(crate) struct Made<T> {
    cell: RwLock<Option<(u64, Arc<T>)>>,
}

impl<T> Made<T> {
    pub(crate) const fn new() -> Self {
        Made { cell: RwLock::new(None) }
    }

    pub(crate) fn get(&self, make: impl FnOnce(&Base) -> T) -> Arc<T> {
        let base = current();
        if let Some((g, t)) = self.cell.read().unwrap().as_ref()
            && *g == base.generation
        {
            return t.clone();
        }
        let t = Arc::new(make(&base));
        *self.cell.write().unwrap() = Some((base.generation, t.clone()));
        t
    }
}

#[cfg(test)]
#[path = "declarations.test.rs"]
mod tests;
