//! What a note holds besides links and tags: block ids, callouts,
//! footnotes and highlights. Read from the note's prose (code and
//! `%%comments%%` already blanked out). The editor (`monk-editor`) parses
//! the same syntax again to draw it: it needs every span's position and
//! nesting, while this records only what is there.

use std::sync::LazyLock;

use monk_core::Block;
use regex::Regex;

static BLOCK_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)\^([A-Za-z0-9-]+)$").expect("valid regex"));
static CALLOUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:>\s*)+\[!([^\]\s]+)\]").expect("valid regex"));
static FOOTNOTE_DEF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[\^([^\]\s]+)\]:").expect("valid regex"));
static HIGHLIGHT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"==([^=\n](?:[^\n]*?[^=\n])?)==").expect("valid regex"));

/// A heading in a note's outline.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Heading {
    /// Heading level, 1 to 6.
    pub level: usize,
    /// Heading text, without the `#` marks.
    pub text: String,
    /// File line, from 1.
    pub line: usize,
}

/// The ATX headings of a note's full text, in order. Headings in the
/// frontmatter, code or `%%comments%%` are left out.
pub fn outline(text: &str) -> Vec<Heading> {
    let skip = match crate::parse::frontmatter_block(text) {
        Some((yaml, _)) => yaml.lines().count() + 2,
        None => 0,
    };
    crate::parse::strip_code(text)
        .lines()
        .enumerate()
        .skip(skip)
        .filter_map(|(i, line)| {
            let level = line.chars().take_while(|&c| c == '#').count();
            let rest = &line[level..];
            if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
                return None;
            }
            let text = rest.trim().trim_end_matches('#').trim();
            (!text.is_empty()).then(|| Heading {
                level,
                text: text.to_owned(),
                line: i + 1,
            })
        })
        .collect()
}

/// Blocks with an id. `first_line` is the file line of the prose's first
/// line (from 1).
pub(crate) fn blocks(prose: &str, first_line: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut previous = "";
    for (i, line) in prose.lines().enumerate() {
        let trimmed = line.trim_end();
        if let Some(cap) = BLOCK_ID.captures(trimmed) {
            let id = cap[1].to_owned();
            let before = trimmed[..cap.get(0).map_or(0, |m| m.start())].trim();
            // A lone `^id` names the block above it.
            let text = if before.is_empty() { previous } else { before };
            out.push(Block {
                id,
                line: first_line + i,
                text: text.to_owned(),
            });
        }
        if !trimmed.trim().is_empty() {
            previous = trimmed.trim();
        }
    }
    out
}

pub(crate) fn callouts(prose: &str) -> Vec<String> {
    prose
        .lines()
        .filter_map(|l| CALLOUT.captures(l).map(|c| c[1].to_lowercase()))
        .collect()
}

pub(crate) fn footnotes(prose: &str) -> Vec<String> {
    prose
        .lines()
        .filter_map(|l| FOOTNOTE_DEF.captures(l).map(|c| c[1].to_owned()))
        .collect()
}

pub(crate) fn highlights(prose: &str) -> Vec<String> {
    HIGHLIGHT
        .captures_iter(prose)
        .map(|c| c[1].to_owned())
        .collect()
}

/// `text` with `link` (`[[Note]]`, or a Markdown link) added as a list item
/// under its `## Related` heading, made at the end of the note when there is
/// none. The line ending (LF or CRLF) of the note is kept.
pub fn add_related_link(text: &str, link: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let item = format!("- {link}");
    let mut lines: Vec<&str> = text.lines().collect();
    let heading = outline(text)
        .into_iter()
        .find(|h| h.text.trim().eq_ignore_ascii_case("related"));
    match heading {
        Some(h) => {
            // After the section's last non-blank line, before the next heading.
            let next = outline(text)
                .into_iter()
                .find(|o| o.line > h.line && o.level <= h.level)
                .map_or(lines.len(), |o| o.line - 1);
            let mut at = h.line;
            for (i, l) in lines.iter().enumerate().take(next).skip(h.line) {
                if !l.trim().is_empty() {
                    at = i + 1;
                }
            }
            lines.insert(at, &item);
            let mut out = lines.join(nl);
            if text.ends_with('\n') || at == lines.len() - 1 {
                out.push_str(nl);
            }
            out
        }
        None => {
            let mut out = text.trim_end().to_owned();
            if !out.is_empty() {
                out.push_str(nl);
                out.push_str(nl);
            }
            out.push_str("## Related");
            out.push_str(nl);
            out.push_str(&item);
            out.push_str(nl);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn outline_skips_code_comments_and_frontmatter() {
        let text = "---\ntitle: x\n---\n# One\n```\n# code\n```\n%% # hidden %%\n## Two ##\n#tag\n### Three\n";
        let got: Vec<(usize, String, usize)> = super::outline(text)
            .into_iter()
            .map(|h| (h.level, h.text, h.line))
            .collect();
        assert_eq!(
            got,
            [
                (1, "One".into(), 4),
                (2, "Two".into(), 9),
                (3, "Three".into(), 11)
            ]
        );
    }

    use std::path::Path;

    use super::add_related_link;

    use crate::parse_note;

    #[test]
    fn blocks_callouts_footnotes_highlights() {
        let n = parse_note(
            Path::new("a.md"),
            "---\nx: 1\n---\n# A\n\nA claim worth linking. ^claim-1\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n^table\n\n- [ ] A task ^t1\n\n> [!Warning]+ Careful\n> > [!tip] nested\n\nSee this[^1] and ==that== and ==also this==.\n\n[^1]: The note.\n[^long-note]: More.\n\n```\n^in-code\n> [!note]\n==no==\n```\n%% ^in-comment %%",
        );
        let blocks: Vec<_> = n
            .blocks
            .iter()
            .map(|b| (b.id.as_str(), b.line, b.text.as_str()))
            .collect();
        assert_eq!(
            blocks,
            [
                ("claim-1", 6, "A claim worth linking."),
                ("table", 12, "| 1 | 2 |"),
                ("t1", 14, "- [ ] A task"),
            ]
        );
        assert_eq!(n.callouts, ["warning", "tip"]);
        assert_eq!(n.footnotes, ["1", "long-note"]);
        assert_eq!(n.highlights, ["that", "also this"]);
    }

    #[test]
    fn related_links_go_under_their_heading() {
        assert_eq!(
            add_related_link("# A\nText.\n", "[[B]]"),
            "# A\nText.\n\n## Related\n- [[B]]\n"
        );
        assert_eq!(
            add_related_link("# A\n\n## Related\n- [[B]]\n\n## Later\nx\n", "[[C]]"),
            "# A\n\n## Related\n- [[B]]\n- [[C]]\n\n## Later\nx\n"
        );
        assert_eq!(
            add_related_link("## related\n- [[B]]", "[[C]]"),
            "## related\n- [[B]]\n- [[C]]\n"
        );
        assert_eq!(
            add_related_link("x\r\n", "[[Y]]"),
            "x\r\n\r\n## Related\r\n- [[Y]]\r\n"
        );
        assert_eq!(add_related_link("", "[[Y]]"), "## Related\n- [[Y]]\n");
    }
}
