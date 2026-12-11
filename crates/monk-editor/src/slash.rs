//! The `/` menu and the `[[` / `#` completion triggers.
//!
//! Type `/` at the start of a line or after a space, then a few letters, to
//! insert a block. Every function takes the text and a cursor (byte
//! offset) and returns a [`Change`] plus where the cursor goes after it.

use crate::Change;

/// What a menu item inserts. `|` marks where the cursor goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snippet {
    /// Fixed text.
    Text(&'static str),
    /// Today's date, then the cursor.
    Today,
    /// The time (`HH:MM`), then the cursor.
    Now,
}

/// One entry of the `/` menu.
#[derive(Debug, Clone, Copy)]
pub struct SlashItem {
    /// The name shown and matched first.
    pub label: &'static str,
    /// More words to match, space-separated.
    pub keywords: &'static str,
    /// A hint shown beside the label, e.g. the Markdown it inserts.
    pub detail: &'static str,
    /// What it inserts.
    pub snippet: Snippet,
    /// Open another completion after inserting (e.g. `[[`).
    pub then_complete: bool,
    /// Needs the whole line: only offered at the start of a line.
    pub line_start: bool,
}

const fn item(
    label: &'static str,
    keywords: &'static str,
    detail: &'static str,
    text: &'static str,
) -> SlashItem {
    SlashItem {
        label,
        keywords,
        detail,
        snippet: Snippet::Text(text),
        then_complete: false,
        line_start: true,
    }
}

const fn inline(mut i: SlashItem) -> SlashItem {
    i.line_start = false;
    i
}

const fn completes(mut i: SlashItem) -> SlashItem {
    i.line_start = false;
    i.then_complete = true;
    i
}

/// The `/` menu, in the order it is shown.
pub const SLASH_ITEMS: &[SlashItem] = &[
    item("Heading 1", "h1 title", "#", "# |"),
    item("Heading 2", "h2 subtitle", "##", "## |"),
    item("Heading 3", "h3", "###", "### |"),
    item("Bulleted list", "ul bullet list", "-", "- |"),
    item("Numbered list", "ol ordered list", "1.", "1. |"),
    item("To-do", "task todo checkbox", "- [ ]", "- [ ] |"),
    item("Quote", "blockquote", ">", "> |"),
    item(
        "Callout",
        "note info warning admonition",
        "> [!note]",
        "> [!note] |\n> ",
    ),
    item("Code block", "pre fence", "```", "```|\n\n```"),
    item("Math block", "latex equation katex", "$$", "$$\n|\n$$"),
    item(
        "Table",
        "grid columns",
        "| a | b |",
        "| Column | Column |\n| --- | --- |\n| | |",
    ),
    item("Divider", "hr rule line separator", "---", "---\n|"),
    completes(item("Link to note", "wikilink reference", "[[", "[[|")),
    completes(item("Embed", "transclude image pdf base", "![[", "![[|")),
    completes(item("Tag", "label hashtag", "#", "#|")),
    inline(SlashItem {
        snippet: Snippet::Today,
        ..item("Date", "today now", "", "")
    }),
    inline(SlashItem {
        snippet: Snippet::Now,
        ..item("Time", "clock now", "", "")
    }),
    inline(item("Highlight", "mark", "==", "==|==")),
    inline(item("Footnote", "reference cite", "[^1]", "[^|]")),
];

impl SlashItem {
    /// The text to insert, with `|` at the cursor.
    pub fn snippet_text(&self, today: &str, now: &str) -> String {
        match self.snippet {
            Snippet::Text(t) => t.to_owned(),
            Snippet::Today => format!("{today}|"),
            Snippet::Now => format!("{now}|"),
        }
    }
}

/// Items matching what was typed after `/`, best first: label prefix, then
/// word prefix, then substring.
pub fn match_slash(query: &str, at_line_start: bool) -> Vec<&'static SlashItem> {
    let q = query.to_lowercase();
    let ok = SLASH_ITEMS
        .iter()
        .filter(|i| at_line_start || !i.line_start);
    if q.is_empty() {
        return ok.collect();
    }
    let rank = |i: &SlashItem| {
        let all = format!("{} {}", i.label, i.keywords).to_lowercase();
        if i.label.to_lowercase().starts_with(&q) {
            Some(0)
        } else if all.split_whitespace().any(|w| w.starts_with(&q)) {
            Some(1)
        } else {
            all.contains(&q).then_some(2)
        }
    };
    let mut ranked: Vec<(u8, &SlashItem)> = ok.filter_map(|i| rank(i).map(|r| (r, i))).collect();
    ranked.sort_by_key(|(r, _)| *r);
    ranked.into_iter().map(|(_, i)| i).collect()
}

/// An open `/` menu: where the `/` is, what follows it, and whether it
/// starts its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashTrigger {
    /// Offset of the `/`.
    pub slash: usize,
    /// What follows the `/`, up to the cursor.
    pub query: String,
    /// Only whitespace before the `/` on its line.
    pub at_line_start: bool,
    /// Where an inserted block starts: the line's indentation for
    /// line-start items, else the `/`.
    pub line_from: usize,
}

/// A `/` menu at `cursor`, if the text before it is `/` + word characters
/// at the start of a line or after whitespace.
pub fn slash_trigger(text: &str, cursor: usize) -> Option<SlashTrigger> {
    let line_start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..cursor];
    let slash = before.rfind('/')?;
    let query = &before[slash + 1..];
    if !query.chars().all(is_slash_char) {
        return None;
    }
    let lead = &before[..slash];
    if !(lead.is_empty() || lead.ends_with(char::is_whitespace)) {
        return None;
    }
    let indent = lead.len() - lead.trim_start().len();
    Some(SlashTrigger {
        slash: line_start + slash,
        query: query.to_owned(),
        at_line_start: lead.trim().is_empty(),
        line_from: line_start + indent,
    })
}

/// Apply a menu item: replace from the `/` (or the line start) up to the
/// cursor. Returns the change and the new cursor.
pub fn apply_slash(
    t: &SlashTrigger,
    item: &SlashItem,
    cursor: usize,
    today: &str,
    now: &str,
) -> (Change, usize) {
    let from = if t.at_line_start && item.line_start {
        t.line_from
    } else {
        t.slash
    };
    insert_snippet(from, cursor, &item.snippet_text(today, now))
}

/// Insert `snippet` over `from..to`, cursor at its first `|`.
pub fn insert_snippet(from: usize, to: usize, snippet: &str) -> (Change, usize) {
    let at = snippet.find('|');
    let text = snippet.replacen('|', "", 1);
    let cursor = from + at.unwrap_or(text.len());
    (Change::new(from, to, text), cursor)
}

/// Characters of a `/` menu query.
pub fn is_slash_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// Characters of a `#tag`.
pub fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || "_/-".contains(c)
}

/// Characters of a link target typed after `[[`.
pub fn is_link_char(c: char) -> bool {
    !"\n[]|#".contains(c)
}

/// The end of the word that a menu completes: from `from` (anywhere in
/// the word, such as a caret read a moment ago) over every following
/// character `part` accepts, stopping at `limit`. Accepting a menu item
/// replaces up to here, so a letter typed after the menu was drawn is
/// never left behind.
pub fn word_end(text: &str, from: usize, limit: usize, part: impl Fn(char) -> bool) -> usize {
    let limit = limit.min(text.len());
    let from = text.floor_char_boundary(from.min(text.len()));
    if from >= limit {
        return from.min(text.len());
    }
    let run: usize = text[from..limit]
        .chars()
        .take_while(|&c| part(c))
        .map(char::len_utf8)
        .sum();
    from + run
}

/// An open `[[` completion at `cursor`: the offset after `[[` and the text
/// typed since.
pub fn link_trigger(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = &text[..cursor];
    let open = before.rfind("[[")? + 2;
    let query = &before[open..];
    (!query.contains(['\n', ']', '[', '|', '#'])).then_some((open, query))
}

/// Complete a `[[` link: the target and the closing `]]` (unless the text
/// after the cursor already closes it).
pub fn complete_link(text: &str, open: usize, cursor: usize, target: &str) -> (Change, usize) {
    let closed = text[cursor..].starts_with("]]");
    let insert = if closed {
        target.to_owned()
    } else {
        format!("{target}]]")
    };
    let after = open + target.len() + 2;
    (Change::new(open, cursor, insert), after)
}

/// Characters of a Pandoc citekey typed after `[@`.
pub fn is_cite_char(c: char) -> bool {
    c.is_alphanumeric() || "_:.#$%&-+?<>~/".contains(c)
}

/// An open `[@key` completion at `cursor`: the offset after `@` and the key
/// typed since. The `@` starts an item of a bracketed citation: it follows
/// `[`, `[-`, `; ` or a prefix such as `[see `, inside an unclosed `[` that
/// is not a wikilink's `[[`.
pub fn cite_trigger(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = &text[..cursor];
    let at = before.rfind('@')?;
    let query = &before[at + 1..];
    if !query.chars().all(is_cite_char) {
        return None;
    }
    let lead = &before[..at];
    let open = lead.rfind('[')?;
    let inside = &lead[open + 1..];
    let lead_ok = lead
        .chars()
        .next_back()
        .is_some_and(|c| c == '[' || c == '-' || c.is_whitespace());
    let open_ok = !inside.contains([']', '\n']) && !lead[..open].ends_with('[');
    (lead_ok && open_ok).then_some((at + 1, query))
}

/// Complete a `[@` citation with `key`, closing the bracket unless the text
/// after the cursor already does.
pub fn complete_cite(text: &str, open: usize, cursor: usize, key: &str) -> (Change, usize) {
    let rest = &text[cursor..];
    let closed = rest
        .trim_start_matches(|c: char| c != ']' && c != '\n' && c != '[')
        .starts_with(']');
    let insert = if closed {
        key.to_owned()
    } else {
        format!("{key}]")
    };
    let after = open + key.len() + usize::from(!closed);
    (Change::new(open, cursor, insert), after)
}

/// An open `#tag` completion at `cursor`: the offset after `#` and the
/// text typed since.
pub fn tag_trigger(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = &text[..cursor];
    let hash = before.rfind('#')?;
    let query = &before[hash + 1..];
    let lead_ok = before[..hash]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || c == '(');
    let body_ok = query.chars().all(is_tag_char);
    (lead_ok && body_ok).then_some((hash + 1, query))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(v: &[&SlashItem]) -> Vec<&'static str> {
        v.iter().map(|i| i.label).collect()
    }

    #[test]
    fn matching_ranks_prefixes_first() {
        let got = labels(&match_slash("h", true));
        assert_eq!(
            &got[..4],
            ["Heading 1", "Heading 2", "Heading 3", "Highlight"]
        );
        // Line-start items are hidden mid-line.
        assert!(!labels(&match_slash("", false)).contains(&"Heading 1"));
        assert_eq!(labels(&match_slash("todo", true)), ["To-do"]);
        assert!(labels(&match_slash("equation", true)).contains(&"Math block"));
    }

    #[test]
    fn citation_triggers() {
        assert_eq!(cite_trigger("As [@wal", 8), Some((5, "wal")));
        assert_eq!(cite_trigger("[see @do", 8), Some((6, "do")));
        assert_eq!(cite_trigger("[@a; @b", 7), Some((6, "b")));
        assert_eq!(cite_trigger("[-@x", 4), Some((3, "x")));
        assert_eq!(cite_trigger("mail a@b", 8), None);
        assert_eq!(cite_trigger("[[@note", 7), None);
        assert_eq!(cite_trigger("[done] @x", 9), None);
        let (c, after) = complete_cite("[@wa", 2, 4, "walker2017");
        assert_eq!(c.apply("[@wa"), "[@walker2017]");
        assert_eq!(after, 13);
        let (c, _) = complete_cite("[@wa, p. 4]", 2, 4, "walker2017");
        assert_eq!(c.apply("[@wa, p. 4]"), "[@walker2017, p. 4]");
    }

    #[test]
    fn triggers() {
        let t = "intro\n  /hea";
        let s = slash_trigger(t, t.len()).unwrap();
        assert_eq!(
            (s.query.as_str(), s.at_line_start, s.slash, s.line_from),
            ("hea", true, 8, 8)
        );
        assert!(slash_trigger("a/b", 3).is_none());
        assert!(slash_trigger("a /b c", 6).is_none());
        let mid = slash_trigger("word /da", 8).unwrap();
        assert!(!mid.at_line_start);

        assert_eq!(link_trigger("see [[Du", 8), Some((6, "Du")));
        assert_eq!(link_trigger("see [[Du]] x", 12), None);
        assert_eq!(tag_trigger("a #bo", 5), Some((3, "bo")));
        assert_eq!(tag_trigger("a#bo", 4), None);
    }

    #[test]
    fn applying_items() {
        let text = "  /h1";
        let trig = slash_trigger(text, text.len()).unwrap();
        let h1 = match_slash("h1", true)[0];
        let (c, cursor) = apply_slash(&trig, h1, text.len(), "2026-12-07", "09:05");
        let out = c.apply(text);
        assert_eq!((out.as_str(), cursor), ("  # ", 4));

        let text = "met on /da";
        let trig = slash_trigger(text, text.len()).unwrap();
        let date = match_slash("date", false)[0];
        let (c, cursor) = apply_slash(&trig, date, text.len(), "2026-12-07", "09:05");
        assert_eq!((c.apply(text).as_str(), cursor), ("met on 2026-12-07", 17));

        let text = "see [[Du";
        let (c, cursor) = complete_link(text, 6, 8, "Dune");
        assert_eq!((c.apply(text).as_str(), cursor), ("see [[Dune]]", 12));
    }

    #[test]
    fn a_late_caret_still_replaces_the_whole_word() {
        // The menu saw `/he`, the user has typed `/hea` since.
        let text = "x\n/hea more";
        assert_eq!(word_end(text, 5, text.len(), is_slash_char), 6);
        assert_eq!(word_end(text, 5, 5, is_slash_char), 5, "limit");
        assert_eq!(word_end("[[Dü n]] x", 3, 99, is_link_char), 7);
        assert_eq!(word_end("[[Dü n]] x", 4, 99, is_link_char), 7, "mid-char");
        assert_eq!(word_end("#a/b c", 2, 99, is_tag_char), 4);
        assert_eq!(word_end("ab", 9, 9, is_tag_char), 2);
    }
}
