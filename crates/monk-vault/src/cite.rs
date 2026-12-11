//! Pandoc citations (docs/adr/0030): `[@key]`, `[@a; @b]`,
//! `[see @key, p. 4]` and `[-@key]` (the author left out). A citation is a
//! link to the note whose `citekey` property is the key; Pandoc builds the
//! same text into a bibliography, so the syntax stays Pandoc's.
//!
//! Only bracketed citations count: a bare `@word` is too often an e-mail or
//! a handle. `[@x](url)` is a Markdown link and `[@x]: …` a reference
//! definition, not citations.

use std::sync::LazyLock;

use regex::Regex;

/// One cited key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    /// The citekey, without `@` or braces.
    pub key: String,
    /// Text before the key in its item: `see` in `[see @key]`.
    pub prefix: Option<String>,
    /// Text after the key: `p. 4` in `[@key, p. 4]`.
    pub locator: Option<String>,
    /// `[-@key]`: cite the year only.
    pub suppress_author: bool,
    /// Byte range of the whole bracketed group in the text searched.
    pub group: std::ops::Range<usize>,
}

/// A bracketed group with no nested brackets, on one line.
static GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\[\]\n]*@[^\[\]\n]*)\]").expect("valid regex"));

/// `@key` or `@{key}` at the start of an item or after a space, with `-`
/// to suppress the author. Pandoc's key: a letter, digit or `_`, then
/// those and internal punctuation.
static KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|\s)(-?)@(?:\{([^{}\n]+)\}|([\p{L}\p{N}_][\p{L}\p{N}_:.#$%&+?<>~/-]*))")
        .expect("valid regex")
});

/// Every citation in `text`, in order. `text` should have its code and
/// comments blanked out first (`parse::strip_code`).
pub fn citations(text: &str) -> Vec<Citation> {
    let mut out = Vec::new();
    for cap in GROUP.captures_iter(text) {
        let whole = cap.get(0).expect("group 0");
        let next = text[whole.end()..].chars().next();
        let prev = text[..whole.start()].chars().next_back();
        if matches!(next, Some('(' | '[' | ':' | ']')) || matches!(prev, Some('!' | ']' | '[')) {
            continue;
        }
        let inner = cap.get(1).expect("group 1").as_str();
        let mut items = Vec::new();
        for part in inner.split(';') {
            let Some(k) = KEY.captures(part) else {
                items.clear();
                break;
            };
            let m = k.get(0).expect("key match");
            let (key, braced) = match (k.get(2), k.get(3)) {
                (Some(b), _) => (b.as_str().trim(), true),
                (None, Some(p)) => (p.as_str(), false),
                _ => unreachable!("one key branch matches"),
            };
            // Pandoc keeps punctuation inside a key, not at its end.
            let (key, tail) = if braced {
                (key, "")
            } else {
                let kept = key.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
                (kept, &key[kept.len()..])
            };
            if key.is_empty() {
                items.clear();
                break;
            }
            let before = part[..m.start()].trim();
            let after = format!("{tail}{}", &part[m.end()..]);
            let after = after.trim().trim_start_matches(',').trim();
            items.push(Citation {
                key: key.to_owned(),
                prefix: (!before.is_empty()).then(|| before.to_owned()),
                locator: (!after.is_empty()).then(|| after.to_owned()),
                suppress_author: !k[1].is_empty(),
                group: whole.range(),
            });
        }
        out.extend(items);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Vec<(String, Option<String>, Option<String>, bool)> {
        citations(text)
            .into_iter()
            .map(|c| (c.key, c.prefix, c.locator, c.suppress_author))
            .collect()
    }

    #[test]
    fn every_pandoc_shape() {
        assert_eq!(
            keys("As shown [@walker2017]."),
            [("walker2017".into(), None, None, false)]
        );
        assert_eq!(
            keys("[see @doe:2020, p. 4; also @smith.etal_99]"),
            [
                (
                    "doe:2020".into(),
                    Some("see".into()),
                    Some("p. 4".into()),
                    false
                ),
                ("smith.etal_99".into(), Some("also".into()), None, false),
            ]
        );
        assert_eq!(
            keys("Walker says [-@walker2017, chap. 3]"),
            [("walker2017".into(), None, Some("chap. 3".into()), true)]
        );
        assert_eq!(
            keys("[@{Key with spaces}]"),
            [("Key with spaces".into(), None, None, false)]
        );
        // Trailing punctuation is not part of the key.
        assert_eq!(keys("[@walker2017.]")[0].0, "walker2017");
    }

    #[test]
    fn links_mails_and_definitions_are_not_citations() {
        assert!(keys("[@home](https://example.com)").is_empty());
        assert!(keys("[@walker2017]: https://x").is_empty());
        assert!(keys("[mail me at a@b.com]").is_empty());
        assert!(keys("![@alt](img.png)").is_empty());
        assert!(keys("@walker2017 bare").is_empty());
        assert!(keys("[see @a; and not a key]").is_empty());
        assert!(keys("[[@not a citation]]").is_empty());
    }

    #[test]
    fn group_range_covers_the_brackets() {
        let text = "x [@a; @b] y";
        let c = citations(text);
        assert_eq!(&text[c[0].group.clone()], "[@a; @b]");
        assert_eq!(c[1].group, c[0].group);
    }
}
