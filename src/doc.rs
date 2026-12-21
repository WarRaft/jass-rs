//! A declaration's doc comment: found above it ([`comment_above`]), read
//! ([`parse`]) and shown ([`Doc::markdown`]).

/// A kind of object an id names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Unit,
    Item,
    Ability,
    Buff,
    Upgrade,
    Destructable,
    Doodad,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 7] = [ObjectKind::Unit, ObjectKind::Item, ObjectKind::Ability, ObjectKind::Buff, ObjectKind::Upgrade, ObjectKind::Destructable, ObjectKind::Doodad];

    pub fn name(self) -> &'static str {
        match self {
            ObjectKind::Unit => "unit",
            ObjectKind::Item => "item",
            ObjectKind::Ability => "ability",
            ObjectKind::Buff => "buff",
            ObjectKind::Upgrade => "upgrade",
            ObjectKind::Destructable => "destructable",
            ObjectKind::Doodad => "doodad",
        }
    }

    pub fn of(name: &str) -> Option<ObjectKind> {
        ObjectKind::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// What an argument is, beyond its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning {
    /// An object's id: of these kinds (none: any).
    Rawcode(Vec<ObjectKind>),
    /// A path to a file.
    File,
    /// A frame's name (a frame definition's, FDF).
    Frame,
    /// A frame's type (`BACKDROP`, `TEXT` ...).
    FrameType,
}

impl Meaning {
    /// In words, for a hover.
    pub fn words(&self) -> String {
        match self {
            Meaning::Rawcode(kinds) if kinds.is_empty() => "an object's id".into(),
            Meaning::Rawcode(kinds) => format!("{} id", kinds.iter().map(|k| k.name()).collect::<Vec<_>>().join(" or ")),
            Meaning::File => "a file's path".into(),
            Meaning::Frame => "a frame's name".into(),
            Meaning::FrameType => "a frame's type".into(),
        }
    }
}

/// An argument's `@param`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Param {
    pub name: String,
    /// What's said of it, its meaning's tag taken out.
    pub text: String,
    pub meaning: Option<Meaning>,
}

/// A doc comment read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Doc {
    /// The description: Markdown, before the first tag.
    pub text: String,
    pub params: Vec<Param>,
    /// `@color`: the arguments making a color, each group in its order
    /// (red, green, blue and alpha when there is one).
    pub colors: Vec<Vec<String>>,
    /// `@note`, `@bug`, `@patch`, `@event` ... each tag and its text, in
    /// order; `@async` and `@pure` with none.
    pub tags: Vec<(String, String)>,
}

impl Doc {
    /// Its `@patch`es: whose version it came with, and it (`@patch
    /// Blizzard 1.29.2`, `@patch UjAPI 1.0.12.57`, `@patch jvm 0.1`;
    /// what follows a note). One with a version alone is skipped: whose
    /// isn't said.
    pub fn patches(&self) -> Vec<(&str, &str)> {
        self.tags
            .iter()
            .filter(|(t, _)| t == "patch")
            .filter_map(|(_, text)| {
                let mut w = text.split_whitespace();
                let (who, version) = (w.next()?, w.next()?);
                (!who.starts_with(|c: char| c.is_ascii_digit())).then_some((who, version))
            })
            .collect()
    }

    /// What `name`'s argument means, when its `@param` says.
    pub fn meaning(&self, name: &str) -> Option<&Meaning> {
        self.params.iter().find(|p| p.name == name)?.meaning.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.params.is_empty() && self.colors.is_empty() && self.tags.is_empty()
    }

    /// As Markdown, for a hover: the description, the arguments, the
    /// notes and bugs, the patch it came with, whether it's asynchronous.
    pub fn markdown(&self) -> String {
        let mut parts = Vec::new();
        if !self.text.is_empty() {
            parts.push(self.text.clone());
        }
        if !self.params.is_empty() {
            let lines: Vec<String> = self
                .params
                .iter()
                .map(|p| {
                    let mut l = format!("- `{}`", p.name);
                    if let Some(m) = &p.meaning {
                        l += &format!(" *({})*", m.words());
                    }
                    if !p.text.is_empty() {
                        l += &format!(" — {}", p.text.replace('\n', " "));
                    }
                    l
                })
                .collect();
            parts.push(lines.join("\n"));
        }
        for group in &self.colors {
            parts.push(format!("*A color:* {}", group.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")));
        }
        for (tag, text) in &self.tags {
            parts.push(match tag.as_str() {
                "note" => format!("**Note:** {text}"),
                "bug" => format!("**Bug:** {text}"),
                "patch" => format!("*Since patch {text}.*"),
                "async" => "*Asynchronous: its result may differ between players.*".into(),
                "pure" => "*Pure: no side effects.*".into(),
                "event" => format!("*Event:* {text}"),
                _ if text.is_empty() => format!("*@{tag}*"),
                _ => format!("*@{tag}* {text}"),
            });
        }
        parts.join("\n\n")
    }
}

/// The doc comment of the declaration on `line` (from 1) of `src`: the
/// `/** ... */` block ending right above it, else the `//` lines right
/// above (not `//!` directives, not rules like `//=====`, not a declaration
/// commented out: `// native A takes ...`); its text
/// without the comment's marks. `None` when there's none.
pub fn comment_above(src: &str, line: usize) -> Option<String> {
    let lines: Vec<&str> = parser_rs::lines::lines(src).collect();
    comment_above_in(&lines, line)
}

/// [`comment_above`] over a file's lines, split once for many lookups.
pub fn comment_above_in(lines: &[&str], line: usize) -> Option<String> {
    let above = &lines[..line.saturating_sub(1).min(lines.len())];
    let last = above.last()?.trim();
    if last.ends_with("*/") {
        let start = above.iter().rposition(|l| l.contains("/**"))?;
        if above[start..above.len() - 1].iter().skip(1).any(|l| l.contains("*/")) {
            return None;
        }
        let block = above[start..].join("\n");
        let inner = block.split_once("/**")?.1;
        let inner = &inner[..inner.rfind("*/")?];
        let rows: Vec<&str> = parser_rs::lines::lines(inner).collect();
        // A leading `*` on every line (Javadoc's way) taken off.
        let starred = rows.iter().filter(|r| !r.trim().is_empty()).all(|r| r.trim_start().starts_with('*'));
        let text: Vec<&str> = rows
            .iter()
            .map(|r| if starred { r.trim_start().strip_prefix('*').map_or("", |r| r.strip_prefix(' ').unwrap_or(r)) } else { r.trim_end() })
            .collect();
        let text = text.join("\n").trim().to_string();
        return (!text.is_empty()).then_some(text);
    }
    let rule = |c: &str| !c.is_empty() && c.chars().all(|ch| matches!(ch, '=' | '-' | '*' | '/' | '#' | '~' | '_'));
    let declares = |c: &str| {
        let mut words = c.split_whitespace();
        let native = words.next().map(|w| if w == "constant" { words.next().unwrap_or("") } else { w });
        matches!(native, Some("native" | "function")) && words.nth(1) == Some("takes")
    };
    let mut out = Vec::new();
    for l in above.iter().rev() {
        let Some(c) = l.trim().strip_prefix("//") else { break };
        if c.starts_with('!') || rule(c.trim()) || declares(c) {
            break;
        }
        out.push(c.strip_prefix(' ').unwrap_or(c).trim_end());
    }
    out.reverse();
    let text = out.join("\n").trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Reads a doc comment's text (`comment_above`'s): its description up to
/// the first line starting with a tag, then each tag with its lines.
pub fn parse(text: &str) -> Doc {
    let mut doc = Doc::default();
    let mut description = Vec::new();
    let mut tags: Vec<(String, Vec<String>)> = Vec::new();
    for line in parser_rs::lines::lines(text) {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('@').filter(|r| r.starts_with(|c: char| c.is_ascii_alphabetic())) {
            let (tag, body) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            tags.push((tag.to_ascii_lowercase(), vec![body.trim().to_string()]));
        } else if let Some((_, body)) = tags.last_mut() {
            body.push(t.to_string());
        } else {
            description.push(line.trim_end());
        }
    }
    doc.text = description.join("\n").trim().to_string();
    for (tag, body) in tags {
        let body = body.join("\n").trim().to_string();
        match tag.as_str() {
            "param" => {
                let (name, rest) = body.split_once(char::is_whitespace).unwrap_or((&body, ""));
                let (text, meaning) = meaning_in(rest);
                doc.params.push(Param { name: name.to_string(), text, meaning });
            }
            "color" => doc.colors.push(body.split_whitespace().map(String::from).collect()),
            _ => doc.tags.push((tag, body)),
        }
    }
    doc
}

/// A `@param`'s text with its meaning's tag (`@rawcode unit`, `@file`,
/// `@frame`, `@frametype`) taken out, and the meaning.
fn meaning_in(text: &str) -> (String, Option<Meaning>) {
    let words: Vec<&str> = text.split(' ').collect();
    let mut meaning = None;
    let mut kept = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        match w.to_ascii_lowercase().as_str() {
            "@rawcode" => {
                let kinds: Vec<ObjectKind> = words.get(i + 1).map_or(Vec::new(), |k| k.split('|').filter_map(ObjectKind::of).collect());
                if !kinds.is_empty() {
                    i += 1;
                }
                meaning = Some(Meaning::Rawcode(kinds));
            }
            "@file" => meaning = Some(Meaning::File),
            "@frame" => meaning = Some(Meaning::Frame),
            "@frametype" => meaning = Some(Meaning::FrameType),
            _ => kept.push(w),
        }
        i += 1;
    }
    (kept.join(" ").trim().to_string(), meaning)
}

#[cfg(test)]
#[path = "doc.test.rs"]
mod tests;
