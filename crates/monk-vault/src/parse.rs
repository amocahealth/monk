//! Turn one Markdown file into a [`Note`].

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use monk_core::{Link, LinkKind, Note, NoteId};
use regex::Regex;
use serde_json::Value;

/// `[[target#heading|alias]]`, optionally prefixed with `!` for embeds.
pub(crate) static WIKILINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(!?)\[\[([^\[\]|#^]+)(?:#([^\[\]|]*))?(?:\|([^\[\]]*))?\]\]").expect("valid regex")
});

/// `[text](relative/path.md#heading)`, with spaces written `%20`, or
/// `[text](<path with spaces.md#heading>)`; URLs with a scheme are skipped
/// later. Read the parts with [`md_link`].
pub(crate) static MD_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\[[^\]]*\]\((?:<([^<>\n]+?\.md)(?:#([^<>\n]*))?>|([^)\s#<]+\.md)(?:#([^)\s]*))?)\)",
    )
    .expect("valid regex")
});

/// `[text](path.ext)` or `![alt](<path with spaces.png>)`: a Markdown
/// link or embed of any path; those that are not attachments are skipped.
static ASSET_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(!?)\[[^\]\n]*\]\((?:<([^<>\n]+)>|([^)\s<>]+))(?:\s+\x22[^\x22]*\x22)?\)")
        .expect("valid regex")
});

/// Inside a Markdown table a wikilink's `|` is written `\|`
/// (`[[Note\|alias]]`); the backslash belongs to neither the target nor
/// the heading.
pub(crate) fn unescape_pipe<'t>(
    target: &'t str,
    heading: Option<&'t str>,
    has_alias: bool,
) -> (&'t str, Option<&'t str>) {
    if !has_alias {
        return (target, heading);
    }
    match heading {
        Some(h) => (target, Some(h.strip_suffix('\\').unwrap_or(h))),
        None => (target.strip_suffix('\\').unwrap_or(target), None),
    }
}

/// A link to something outside the vault: `https://…`, `obsidian://…`,
/// `mailto:…`. A scheme is a letter, then letters, digits or `+-.`, and a
/// `:`; it is external when `//` follows, or for the schemes used without
/// it. Anything else with a colon is a path (`Q1:Plan.md`, `Re: budget.md`
/// on file systems that allow `:`). Check the decoded target.
pub(crate) fn is_external(target: &str) -> bool {
    const OPAQUE: &[&str] = &[
        "mailto",
        "tel",
        "sms",
        "data",
        "javascript",
        "urn",
        "news",
        "geo",
        "magnet",
    ];
    let Some((scheme, rest)) = target.split_once(':') else {
        return false;
    };
    let valid = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid && (rest.starts_with("//") || OPAQUE.iter().any(|o| o.eq_ignore_ascii_case(scheme)))
}

/// The parts of one [`MD_LINK`] match.
pub(crate) struct MdLink<'t> {
    /// The path as written, without `#heading` or angle brackets.
    pub target: regex::Match<'t>,
    pub heading: Option<regex::Match<'t>>,
    /// Written as `<path>` (spaces as they are) rather than `path%20x`.
    pub angle: bool,
}

pub(crate) fn md_link<'t>(cap: &regex::Captures<'t>) -> MdLink<'t> {
    match cap.get(1) {
        Some(target) => MdLink {
            target,
            heading: cap.get(2),
            angle: true,
        },
        None => MdLink {
            target: cap.get(3).expect("one MD_LINK branch matched"),
            heading: cap.get(4),
            angle: false,
        },
    }
}

/// Percent-decoding for Markdown link paths (`My%20Note.md`); invalid
/// sequences stay as they are.
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// A path written into a Markdown link without angle brackets: the
/// characters that would end or break the link are percent-encoded, as
/// Obsidian writes them.
pub fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            c => out.push(c),
        }
    }
    out
}

/// `#tag` or `#nested/tag` preceded by start of line or whitespace.
static INLINE_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)#([\p{L}\p{N}_/-]+)").expect("valid regex"));

pub(crate) static INLINE_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`[^`\n]*`").expect("valid regex"));

/// Parse a note. `rel_path` is relative to the vault root.
///
/// Parsing never fails: a note with malformed frontmatter is kept with
/// `frontmatter = null` and its whole text as the body, so one bad file
/// never hides the rest of the vault.
pub fn parse_note(rel_path: &Path, text: &str) -> Note {
    let id = NoteId::from_rel_path(rel_path);
    let (frontmatter, body) = split_frontmatter(text);

    let prose = strip_code(&body);
    // The file line of the body's first line. The body is the text after
    // the frontmatter, or all of it when the frontmatter does not parse.
    let first_line = text[..text.len() - body.len()].matches('\n').count() + 1;
    let mut tags: BTreeSet<String> = frontmatter_list(&frontmatter, &["tags", "tag"])
        .into_iter()
        .filter_map(|t| normalize_tag(&t))
        .collect();
    for cap in INLINE_TAG.captures_iter(&prose) {
        if let Some(tag) = normalize_tag(&cap[1]) {
            tags.insert(tag);
        }
    }

    let title = frontmatter
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| first_h1(&prose))
        .unwrap_or_else(|| id.basename().to_owned());

    Note {
        path: rel_path
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        title,
        tags: tags.into_iter().collect(),
        aliases: frontmatter_list(&frontmatter, &["aliases", "alias"]),
        links: extract_links(&prose, &frontmatter, first_line),
        word_count: prose.split_whitespace().count(),
        body_line: first_line,
        hash: blake3::hash(text.as_bytes()).to_hex().to_string(),
        mtime: None,
        note_type: crate::props::note_type(&frontmatter),
        props: crate::props::inferred(&frontmatter),
        base_blocks: base_blocks(&body),
        tasks: crate::tasks::parse_tasks(text),
        blocks: crate::content::blocks(&prose, first_line),
        headings: crate::content::outline(text),
        callouts: crate::content::callouts(&prose),
        footnotes: crate::content::footnotes(&prose),
        highlights: crate::content::highlights(&prose),
        days: Vec::new(),
        frontmatter,
        body,
        id,
    }
}

/// The frontmatter (as JSON, keys in file order) and the body after it.
/// Frontmatter is a YAML block between a first line `---` and the next
/// line `---` (or `...`); YAML that does not parse to a map, or no
/// closing line, leaves the whole text as the body.
pub(crate) fn split_frontmatter(text: &str) -> (Value, String) {
    let Some((matter, body)) = frontmatter_block(text) else {
        return (Value::Null, text.to_owned());
    };
    match yaml_rust2::YamlLoader::load_from_str(matter) {
        Ok(docs) => match docs.into_iter().next() {
            None | Some(yaml_rust2::Yaml::Null) => (Value::Null, body.to_owned()),
            Some(doc @ yaml_rust2::Yaml::Hash(_)) => {
                (crate::base::yaml_to_json(&doc), body.to_owned())
            }
            Some(_) => (Value::Null, text.to_owned()),
        },
        Err(_) => (Value::Null, text.to_owned()),
    }
}

/// The YAML between the delimiters, and the text after the closing line.
pub(crate) fn frontmatter_block(text: &str) -> Option<(&str, &str)> {
    let first = text.split_inclusive('\n').next()?;
    if first.trim_end_matches(['\n', '\r']) != "---" {
        return None;
    }
    let start = first.len();
    let mut at = start;
    for line in text[start..].split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare == "---" || bare == "..." {
            let body = &text[at + line.len()..];
            // The body starts at its first line of text and has no final line
            // break (what Monk's earlier YAML parser gave).
            let body = body.trim_start_matches(['\r', '\n']);
            let body = body.strip_suffix('\n').unwrap_or(body);
            let body = body.strip_suffix('\r').unwrap_or(body);
            return Some((&text[start..at], body));
        }
        at += line.len();
    }
    None
}

/// A frontmatter key that may hold a list, or one comma/space separated
/// string (both are common in the wild).
fn frontmatter_list(fm: &Value, keys: &[&str]) -> Vec<String> {
    let Some(v) = keys.iter().find_map(|k| fm.get(*k)) else {
        return Vec::new();
    };
    match v {
        Value::Array(items) => items
            .iter()
            .filter_map(|i| match i {
                Value::String(s) => Some(s.trim().to_owned()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .filter(|s| !s.is_empty())
            .collect(),
        Value::String(s) => s
            .split([',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn normalize_tag(raw: &str) -> Option<String> {
    let tag = raw.trim().trim_start_matches('#').trim_end_matches('/');
    // `#123` is an issue number, not a tag (Obsidian agrees).
    if tag.is_empty() || tag.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(tag.to_lowercase())
}

/// The text of each fenced code block whose info string is `base`. A block
/// left open runs to the end of the note, as in CommonMark.
pub fn base_blocks(body: &str) -> Vec<String> {
    fenced_blocks(body, "base")
}

/// The text of each fenced code block whose info string starts with
/// `lang` (` ```chart `, ` ```dataview `), in order. Blocks inside other
/// fences are not counted.
pub fn fenced_blocks(body: &str, lang: &str) -> Vec<String> {
    struct Open {
        fence: String,
        indent: usize,
        text: Option<String>,
    }
    let mut out = Vec::new();
    let mut open: Option<Open> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let first = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let fence: String = first
            .map(|f| trimmed.chars().take_while(|&c| c == f).collect())
            .unwrap_or_default();
        let is_fence = fence.len() >= 3 && indent <= 3;
        match &mut open {
            None if is_fence => {
                let info = trimmed[fence.len()..].trim();
                let this = info.split_whitespace().next().unwrap_or("");
                open = Some(Open {
                    fence,
                    indent,
                    text: (this == lang).then(String::new),
                });
            }
            None => {}
            Some(o) => {
                let closes = is_fence
                    && fence.starts_with(o.fence.as_str())
                    && trimmed[fence.len()..].trim().is_empty();
                if closes {
                    out.extend(o.text.take());
                    open = None;
                } else if let Some(text) = &mut o.text {
                    let keep = line.len() - line.trim_start_matches(' ').len();
                    text.push_str(&line[keep.min(o.indent)..]);
                    text.push('\n');
                }
            }
        }
    }
    out.extend(open.and_then(|o| o.text));
    out
}

/// Blank out `%%comments%%` (inline or over several lines; one left open
/// runs to the end, as in Obsidian), keeping line breaks.
pub(crate) fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_comment = false;
    let mut rest = text;
    while let Some(at) = rest.find("%%") {
        let (before, after) = rest.split_at(at);
        if in_comment {
            out.extend(before.chars().filter(|&c| c == '\n'));
        } else {
            out.push_str(before);
        }
        in_comment = !in_comment;
        rest = &after[2..];
    }
    if in_comment {
        out.extend(rest.chars().filter(|&c| c == '\n'));
    } else {
        out.push_str(rest);
    }
    out
}

/// Blank out fenced code blocks, inline code and `%%comments%%`, keeping
/// line structure, so that `[[x]]` or `#x` inside them is never read as a
/// link or tag.
pub(crate) fn strip_code(body: &str) -> String {
    strip_comments(&strip_fences(body))
}

fn strip_fences(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut fence: Option<&str> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        let marker = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        match (fence, marker) {
            (None, Some(m)) => fence = Some(m),
            (Some(open), Some(m)) if open == m => fence = None,
            (None, None) => out.push_str(&INLINE_CODE.replace_all(line, "")),
            _ => {}
        }
        out.push('\n');
    }
    out
}

fn first_h1(prose: &str) -> Option<String> {
    prose
        .lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

/// The file line of each byte offset in the body's prose: `prose` keeps
/// the body's lines, which start at file line `first_line`.
struct Lines {
    breaks: Vec<usize>,
    first_line: usize,
}

impl Lines {
    fn new(prose: &str, first_line: usize) -> Lines {
        Lines {
            breaks: prose.match_indices('\n').map(|(i, _)| i).collect(),
            first_line,
        }
    }

    fn at(&self, offset: usize) -> usize {
        self.first_line + self.breaks.partition_point(|&b| b < offset)
    }
}

fn extract_links(prose: &str, frontmatter: &Value, first_line: usize) -> Vec<Link> {
    let mut links = Vec::new();
    let lines = Lines::new(prose, first_line);
    wikilinks_in(prose, None, None, Some(&lines), &mut links);
    for cap in MD_LINK.captures_iter(prose) {
        let line = lines.at(cap.get(0).expect("group 0").start());
        let l = md_link(&cap);
        let (target, heading) = if l.angle {
            (
                l.target.as_str().to_owned(),
                l.heading.map(|h| h.as_str().to_owned()),
            )
        } else {
            (
                percent_decode(l.target.as_str()),
                l.heading.map(|h| percent_decode(h.as_str())),
            )
        };
        if is_external(&target) {
            continue;
        }
        let target = target.trim_start_matches("./");
        let target = target.strip_suffix(".md").unwrap_or(target);
        push_link(
            &mut links,
            target,
            heading.as_deref(),
            None,
            LinkKind::Link,
            None,
            None,
            Some(line),
        );
    }

    // Pandoc citations, `[@key, p. 4]`: links to `@key`, resolved by
    // citekey; the locator is kept as the link's text.
    for c in crate::cite::citations(prose) {
        push_link(
            &mut links,
            &format!("@{}", c.key),
            None,
            c.locator.as_deref(),
            LinkKind::Cite,
            None,
            None,
            Some(lines.at(c.group.start)),
        );
    }

    // Markdown links to attachments: `![alt](img/a.png)`, `[spec](a.pdf)`.
    for cap in ASSET_LINK.captures_iter(prose) {
        let line = lines.at(cap.get(0).expect("group 0").start());
        let (raw, angle) = match cap.get(2) {
            Some(m) => (m.as_str(), true),
            None => (cap.get(3).map_or("", |m| m.as_str()), false),
        };
        let raw = raw.split('#').next().unwrap_or(raw);
        let target = if angle {
            raw.to_owned()
        } else {
            percent_decode(raw)
        };
        if is_external(&target) || !crate::resolve::is_attachment(&target) {
            continue;
        }
        let kind = if &cap[1] == "!" {
            LinkKind::Embed
        } else {
            LinkKind::Link
        };
        push_link(
            &mut links,
            &target,
            None,
            None,
            kind,
            None,
            None,
            Some(line),
        );
    }

    // Wikilinks in frontmatter values (`author: "[[Jane]]"`) count too, and
    // remember the property; an item of a list keeps its position.
    match frontmatter {
        Value::Object(map) => {
            for (key, value) in map {
                let mut text = String::new();
                match value {
                    Value::Array(items) => {
                        for (i, item) in items.iter().enumerate() {
                            text.clear();
                            collect_strings(item, &mut text);
                            wikilinks_in(&text, Some(key), Some(i), None, &mut links);
                        }
                    }
                    _ => {
                        collect_strings(value, &mut text);
                        wikilinks_in(&text, Some(key), None, None, &mut links);
                    }
                }
            }
        }
        other => {
            let mut text = String::new();
            collect_strings(other, &mut text);
            wikilinks_in(&text, None, None, None, &mut links);
        }
    }
    links
}

fn wikilinks_in(
    source: &str,
    via: Option<&str>,
    order: Option<usize>,
    lines: Option<&Lines>,
    links: &mut Vec<Link>,
) {
    for cap in WIKILINK.captures_iter(source) {
        let line = lines.map(|l| l.at(cap.get(0).expect("group 0").start()));
        let kind = if &cap[1] == "!" {
            LinkKind::Embed
        } else {
            LinkKind::Link
        };
        let (target, heading) = unescape_pipe(
            &cap[2],
            cap.get(3).map(|m| m.as_str()),
            cap.get(4).is_some(),
        );
        let alias = cap.get(4).map(|m| m.as_str());
        push_link(links, target, heading, alias, kind, via, order, line);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_link(
    links: &mut Vec<Link>,
    target: &str,
    heading: Option<&str>,
    alias: Option<&str>,
    kind: LinkKind,
    via: Option<&str>,
    order: Option<usize>,
    line: Option<usize>,
) {
    let target = target.trim();
    if target.is_empty() {
        return;
    }
    let clean = |s: Option<&str>| {
        s.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    // `[[Note#^id]]` reaches a block, not a heading.
    let (heading, block) = match heading.map(str::trim) {
        Some(h) if h.starts_with('^') => (None, clean(Some(&h[1..]))),
        h => (clean(h), None),
    };
    links.push(Link {
        target: target.to_owned(),
        heading,
        alias: clean(alias),
        kind,
        via: via.map(str::to_owned),
        order,
        block,
        file: None,
        line,
    });
}

fn collect_strings(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => {
            out.push_str(s);
            out.push('\n');
        }
        Value::Array(items) => items.iter().for_each(|i| collect_strings(i, out)),
        Value::Object(map) => map.values().for_each(|i| collect_strings(i, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Note {
        parse_note(Path::new("Folder/My Note.md"), text)
    }

    #[test]
    fn block_and_attachment_links() {
        let n = parse_note(
            Path::new("Notes/a.md"),
            "[[Dune#^claim-1|the claim]] [[Dune#Plot]] ![](../img/a%20b.png) [spec](<docs/spec v2.pdf#page=3> \"Spec\") [ext](https://x.org/a.png) [n](Other.md)",
        );
        let got: Vec<_> = n
            .links
            .iter()
            .map(|l| {
                (
                    l.target.as_str(),
                    l.kind,
                    l.heading.as_deref(),
                    l.block.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("Dune", monk_core::LinkKind::Link, None, Some("claim-1")),
                ("Dune", monk_core::LinkKind::Link, Some("Plot"), None),
                ("Other", monk_core::LinkKind::Link, None, None),
                ("../img/a b.png", monk_core::LinkKind::Embed, None, None),
                ("docs/spec v2.pdf", monk_core::LinkKind::Link, None, None),
            ]
        );
    }

    #[test]
    fn comments_hide_links_and_tags() {
        let n = parse_note(
            Path::new("a.md"),
            "# A\nSee [[Shown]] %%not [[Hidden]] #secret%% and\n%%\n[[Also hidden]]\n- [ ] hidden task\n%%\n`%%` in code [[After code]]\n%% open to the end [[Gone]]",
        );
        let targets: Vec<_> = n.links.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(targets, ["Shown", "After code"]);
        assert!(n.tags.is_empty());
        assert!(n.tasks.is_empty());
    }

    #[test]
    fn base_blocks_are_kept_raw() {
        let body = "Text\n\n```base\nviews:\n  - type: table\n```\n\n```yaml\nnot: me\n```\n  ````base\n  filters: x\n  ```\n  views: []\n  ````\n~~~ base\nlast: open";
        assert_eq!(
            base_blocks(body),
            [
                "views:\n  - type: table\n",
                "filters: x\n```\nviews: []\n",
                "last: open\n",
            ]
        );
        let n = parse_note(
            Path::new("a.md"),
            "---\nx: 1\n---\n```base\nfilters: y\n```\n[[in-code]]",
        );
        assert_eq!(n.base_blocks, ["filters: y\n"]);
        assert_eq!(n.links.len(), 1);
    }

    #[test]
    fn id_and_title_fallbacks() {
        let n = parse("no heading here");
        assert_eq!(n.id.as_str(), "Folder/My Note");
        assert_eq!(n.path, "Folder/My Note.md");
        assert_eq!(n.title, "My Note");
        assert_eq!(parse("# Heading\nbody").title, "Heading");
        assert_eq!(
            parse("---\ntitle: From FM\n---\n# Heading").title,
            "From FM"
        );
    }

    #[test]
    fn frontmatter_and_inline_tags_merge() {
        let n = parse("---\ntags: [Rust, '#pkm']\n---\nText #Graph/DB and #123 and a#not");
        assert_eq!(n.tags, ["graph/db", "pkm", "rust"]);
        let n = parse("---\ntags: one, two\n---\n");
        assert_eq!(n.tags, ["one", "two"]);
    }

    #[test]
    fn markdown_links_with_spaces() {
        let n = parse(
            "[a](My%20Note.md#Some%20Part) [b](<Other Note.md#A Part>) [c](./sub/Plain.md)\n\
             `[d](<Code Note.md>)`\n```\n[e](<Fenced Note.md>)\n```\n[f](<no extension>)",
        );
        let got: Vec<_> = n
            .links
            .iter()
            .map(|l| (l.target.as_str(), l.heading.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("My Note", Some("Some Part")),
                ("Other Note", Some("A Part")),
                ("sub/Plain", None),
            ]
        );
    }

    #[test]
    fn escaped_pipes_and_external_links() {
        let n = parse(
            "| [[Table view\\|Table]] | [[Note#Part\\|p]] |\n\
             [mail](mailto:support@obsidian.md) [o](obsidian://open?file=A.md) [w](https://x.org/a.md)",
        );
        let got: Vec<_> = n
            .links
            .iter()
            .map(|l| (l.target.as_str(), l.heading.as_deref(), l.alias.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("Table view", None, Some("Table")),
                ("Note", Some("Part"), Some("p")),
            ]
        );
        assert!(!is_external("Notes/a.md") && !is_external("C:x.md"));
        assert!(!is_external("Q1:Plan.md") && !is_external("Re: budget.md"));
        assert!(is_external("MAILTO:a@b.c") && is_external("zotero://select"));
        let n = parse("[a](Q1:Plan.md) [b](<Re: budget.md>) [c](Q2%3APlan.md) [d](tel:123.md)");
        let targets: Vec<_> = n.links.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(targets, ["Q1:Plan", "Re: budget", "Q2:Plan"]);
    }

    #[test]
    fn percent_coding_round_trip() {
        assert_eq!(percent_decode("My%20Note%C3%A9.md"), "My Noteé.md");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
        assert_eq!(percent_decode("a%+5b"), "a%+5b");
        let path = "A (draft) <x> 50% C#.md";
        assert_eq!(percent_decode(&percent_encode_path(path)), path);
        assert_eq!(percent_encode_path("My Note.md"), "My%20Note.md");
    }

    #[test]
    fn links_of_every_shape() {
        let n = parse(
            "See [[Alpha]], [[Beta#Goals|the goals]], ![[diagram.png]] and [x](sub/Gamma.md#h).\n\
             External [site](https://example.com/a.md) is skipped.",
        );
        let got: Vec<_> = n
            .links
            .iter()
            .map(|l| {
                (
                    l.target.as_str(),
                    l.heading.as_deref(),
                    l.alias.as_deref(),
                    l.kind,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("Alpha", None, None, LinkKind::Link),
                ("Beta", Some("Goals"), Some("the goals"), LinkKind::Link),
                ("diagram.png", None, None, LinkKind::Embed),
                ("sub/Gamma", Some("h"), None, LinkKind::Link),
            ]
        );
    }

    #[test]
    fn citations_are_links_to_citekeys() {
        let n = parse("See [@walker2017, p. 4; @doe2020].\n\n`[@code]`\n\n%%[@hidden]%%\n");
        let cites: Vec<_> = n
            .links
            .iter()
            .filter(|l| l.kind == LinkKind::Cite)
            .map(|l| (l.target.as_str(), l.alias.as_deref()))
            .collect();
        assert_eq!(cites, [("@walker2017", Some("p. 4")), ("@doe2020", None)]);
    }

    #[test]
    fn code_is_ignored() {
        let n = parse("```\n[[NotALink]] #nottag\n```\nInline `[[Nope]]` but [[Yes]] #yes\n");
        assert_eq!(n.links.len(), 1);
        assert_eq!(n.links[0].target, "Yes");
        assert_eq!(n.tags, ["yes"]);
    }

    #[test]
    fn frontmatter_wikilinks_and_aliases() {
        let n = parse(
            "---\naliases: [MN]\nrelated:\n  - \"[[Other]]\"\n  - x\n  - \"[[Third]]\"\nauthor: \"[[Jane]]\"\n---\nbody [[Body]]",
        );
        assert_eq!(n.aliases, ["MN"]);
        let links: Vec<_> = n
            .links
            .iter()
            .map(|l| (l.target.as_str(), l.via.as_deref(), l.order))
            .collect();
        assert_eq!(
            links,
            [
                ("Body", None, None),
                ("Other", Some("related"), Some(0)),
                ("Third", Some("related"), Some(2)),
                ("Jane", Some("author"), None),
            ]
        );
    }

    #[test]
    fn broken_frontmatter_keeps_the_note() {
        let n = parse("---\ntags: [unclosed\n---\n[[Still]]");
        assert!(n.frontmatter.is_null());
        assert_eq!(n.links[0].target, "Still");
        // It stays in the body, which starts at the top of the file.
        assert_eq!(n.body_line, 1);
    }

    #[test]
    fn the_body_line_is_a_file_line() {
        let n = parse("---\na: 1\nb: 2\n---\n\nText");
        assert_eq!(n.body.lines().next(), Some("Text"));
        assert_eq!(n.body_line, 6);
        assert_eq!(parse("Text").body_line, 1);
    }

    #[test]
    fn links_know_their_file_line() {
        let n = parse(
            "---\nauthor: \"[[Jane]]\"\n---\n# Top\n\nSee [[A]] and `[[not]]`.\n\n## Part\n[b](B.md) ![x](img/x.png) [@key]\n",
        );
        let line = |t: &str| n.links.iter().find(|l| l.target == t).and_then(|l| l.line);
        assert_eq!(line("Jane"), None, "frontmatter links have no line");
        assert_eq!(line("A"), Some(6));
        assert_eq!(line("B"), Some(9));
        assert_eq!(line("img/x.png"), Some(9));
        assert_eq!(line("@key"), Some(9));
        assert!(n.links.iter().all(|l| l.target != "not"));
    }

    #[test]
    fn headings_and_their_ids() {
        let n = parse("---\ntitle: T\n---\n# Top\n```\n# code\n```\n## Goals\ntext\n## Goals\n");
        let texts: Vec<_> = n
            .headings
            .iter()
            .map(|h| (h.level, h.text.as_str(), h.line))
            .collect();
        assert_eq!(texts, [(1, "Top", 4), (2, "Goals", 8), (2, "Goals", 10)]);
        assert_eq!(
            n.heading_ids(),
            [
                "Folder/My Note#Top",
                "Folder/My Note#Goals",
                "Folder/My Note#Goals (2)"
            ]
        );
        assert_eq!(n.section_at(9), Some(1));
        assert_eq!(n.section_at(3), None);
        assert_eq!(n.heading_named("  goals "), Some(1));
    }
}
