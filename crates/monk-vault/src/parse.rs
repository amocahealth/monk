//! Turn one Markdown file into a [`Note`].

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use gray_matter::Matter;
use gray_matter::engine::YAML;
use monk_core::{Link, LinkKind, Note, NoteId};
use regex::Regex;
use serde_json::Value;

/// `[[target#heading|alias]]`, optionally prefixed with `!` for embeds.
pub(crate) static WIKILINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(!?)\[\[([^\[\]|#^]+)(?:#([^\[\]|]*))?(?:\|([^\[\]]*))?\]\]").unwrap()
});

/// `[text](relative/path.md#heading)`, with spaces written `%20`, or
/// `[text](<path with spaces.md#heading>)`; URLs with a scheme are skipped
/// later. Read the parts with [`md_link`].
pub(crate) static MD_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\[[^\]]*\]\((?:<([^<>\n]+?\.md)(?:#([^<>\n]*))?>|([^)\s#<]+\.md)(?:#([^)\s]*))?)\)",
    )
    .unwrap()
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

/// A link to something outside the vault: `https://…`, `mailto:…`,
/// `obsidian://…`. A scheme is letters (then letters, digits, `+-.`) and a
/// `:` before any `/`.
pub(crate) fn is_external(target: &str) -> bool {
    let Some((scheme, _)) = target.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && !scheme.contains('/')
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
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
            c => out.push(c),
        }
    }
    out
}

/// `#tag` or `#nested/tag` preceded by start of line or whitespace.
static INLINE_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)#([\p{L}\p{N}_/-]+)").unwrap());

pub(crate) static INLINE_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`[^`\n]*`").unwrap());

/// Parse a note. `rel_path` is relative to the vault root.
///
/// Parsing never fails: a note with malformed frontmatter is kept with
/// `frontmatter = null` and its whole text as the body, so one bad file
/// never hides the rest of the vault.
pub fn parse_note(rel_path: &Path, text: &str) -> Note {
    let id = NoteId::from_rel_path(rel_path);
    let (frontmatter, body) = split_frontmatter(text);

    let prose = strip_code(&body);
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
        links: extract_links(&prose, &frontmatter),
        word_count: prose.split_whitespace().count(),
        hash: blake3::hash(text.as_bytes()).to_hex().to_string(),
        mtime: None,
        frontmatter,
        body,
        id,
    }
}

fn split_frontmatter(text: &str) -> (Value, String) {
    if !text.starts_with("---") {
        return (Value::Null, text.to_owned());
    }
    match Matter::<YAML>::new().parse::<Value>(text) {
        Ok(parsed) => (parsed.data.unwrap_or(Value::Null), parsed.content),
        Err(_) => (Value::Null, text.to_owned()),
    }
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

/// Blank out fenced code blocks and inline code, keeping line structure, so
/// that `[[x]]` or `#x` inside code is never read as a link or tag.
pub(crate) fn strip_code(body: &str) -> String {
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

fn extract_links(prose: &str, frontmatter: &Value) -> Vec<Link> {
    let mut links = Vec::new();
    let mut push = |target: &str, heading: Option<&str>, alias: Option<&str>, kind| {
        let target = target.trim();
        if target.is_empty() {
            return;
        }
        links.push(Link {
            target: target.to_owned(),
            heading: heading
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(str::to_owned),
            alias: alias
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::to_owned),
            kind,
        });
    };

    // Wikilinks in frontmatter values (e.g. `related: "[[Other]]"`) count too.
    let mut fm_text = String::new();
    collect_strings(frontmatter, &mut fm_text);

    for source in [prose, fm_text.as_str()] {
        for cap in WIKILINK.captures_iter(source) {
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
            push(target, heading, cap.get(4).map(|m| m.as_str()), kind);
        }
    }
    for cap in MD_LINK.captures_iter(prose) {
        let l = md_link(&cap);
        if is_external(l.target.as_str()) {
            continue;
        }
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
        let target = target.trim_start_matches("./");
        let target = target.strip_suffix(".md").unwrap_or(target);
        push(target, heading.as_deref(), None, LinkKind::Link);
    }
    links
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
    }

    #[test]
    fn percent_coding_round_trip() {
        assert_eq!(percent_decode("My%20Note%C3%A9.md"), "My Noteé.md");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
        let path = "A (draft) <x> 50%.md";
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
    fn code_is_ignored() {
        let n = parse("```\n[[NotALink]] #nottag\n```\nInline `[[Nope]]` but [[Yes]] #yes\n");
        assert_eq!(n.links.len(), 1);
        assert_eq!(n.links[0].target, "Yes");
        assert_eq!(n.tags, ["yes"]);
    }

    #[test]
    fn frontmatter_wikilinks_and_aliases() {
        let n = parse("---\naliases: [MN]\nrelated:\n  - \"[[Other]]\"\n---\nbody");
        assert_eq!(n.aliases, ["MN"]);
        assert_eq!(n.links[0].target, "Other");
    }

    #[test]
    fn broken_frontmatter_keeps_the_note() {
        let n = parse("---\ntags: [unclosed\n---\n[[Still]]");
        assert!(n.frontmatter.is_null());
        assert_eq!(n.links[0].target, "Still");
    }
}
