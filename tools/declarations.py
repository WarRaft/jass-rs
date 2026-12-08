"""declarations.sh's work: every declaration /api/declarations/all
gives, its post's text read, written as jassdoc's comment text (callouts `> [!TAG] x` made
`@tag x`) into a Rust table."""
import json, re, sys, urllib.request

site, out = sys.argv[1].rstrip('/'), sys.argv[2]

def get(path):
    req = urllib.request.Request(site + path, headers={'User-Agent': 'jass-rs declarations.sh'})
    for attempt in range(4):
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                return json.load(r)
        except Exception:
            if attempt == 3:
                raise

rows = get('/api/declarations/all')
print(f'{len(rows)} declarations', file=sys.stderr)

HEAD = re.compile(r'^\s*<(title|declaration|lang|tags|author|translation)>.*</\1>\s*$')
CALLOUT = re.compile(r'^>\s*\[!([A-Za-z]+)\]\s*(.*)$')

def doc(text):
    """The post's text as a doc comment's: its description, then a tag
    a callout."""
    desc, tags, cur = [], [], None
    for line in text.replace('\r\n', '\n').split('\n'):
        if HEAD.match(line):
            continue
        m = CALLOUT.match(line)
        if m:
            cur = [m.group(1).lower(), m.group(2).strip()]
            tags.append(cur)
            continue
        if cur is not None and line.startswith('>'):
            cur.append(line[1:].strip())
            continue
        if cur is not None and not line.strip():
            cur = None
            continue
        cur = None
        desc.append(line)
    # A description line starting with @ would read as a tag.
    body = '\n'.join(l if not l.lstrip().startswith('@') else ' ' + l for l in desc).strip()
    parts = [body] if body else []
    for t in tags:
        words = ' '.join(w for w in t[1:] if w).strip()
        parts.append(f'@{t[0]} {words}'.rstrip())
    return '\n'.join(parts)

got = sorted((r['name'], r['declaration'], doc(r.get('text') or '')) for r in rows)
posts = sorted((r['name'], r['post']) for r in rows if r.get('post'))

def lit(s):
    n = 1
    while ('"' + '#' * n) in s:
        n += 1
    return 'r' + '#' * n + '"' + s + '"' + '#' * n

with open(out, 'w', encoding='utf-8', newline='\n') as f:
    f.write('//! The game\'s declarations: every native, function, type and global of\n')
    f.write('//! the game\'s scripts a warraft.org post describes, the declaration and\n')
    f.write('//! its doc comment\'s text (`crate::doc::parse`). Made by\n')
    f.write('//! `declarations.sh` from the site: not edited by hand (the posts are).\n\n')
    f.write('#![allow(clippy::invisible_characters)]\n\n')
    f.write('/// (name, declaration, doc comment text), sorted by name.\n')
    f.write('pub static DECLARATIONS: &[(&str, &str, &str)] = &[\n')
    for name, decl, text in got:
        f.write(f'    ({lit(name)}, {lit(decl)}, {lit(text)}),\n')
    f.write('];\n\n')
    f.write('/// (name, its post\'s id on the site), sorted by name: the post is\n')
    f.write('/// `<site>/post/<id>` (its comments, its versions).\n')
    f.write('pub static POSTS: &[(&str, &str)] = &[\n')
    for name, post in posts:
        f.write(f'    ({lit(name)}, {lit(post)}),\n')
    f.write('];\n\n')
    f.write('/// The site the base was read from.\n')
    f.write(f'pub const SITE: &str = {lit(site)};\n\n')
    f.write('/// `name`\'s post on the site: its address.\n')
    f.write('pub fn post_url(name: &str) -> Option<String> {\n')
    f.write('    let i = POSTS.binary_search_by(|(n, _)| (*n).cmp(name)).ok()?;\n')
    f.write('    Some(format!("{SITE}/post/{}", POSTS[i].1))\n')
    f.write('}\n')
print(f'{out}: {len(got)}', file=sys.stderr)
