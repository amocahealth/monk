//! The parts of a `[[wikilink]]`.

use std::str::FromStr;

/// `Note#Heading|alias` split into its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRef {
    /// The note named, as written; empty for `[[#Heading]]`.
    pub target: String,
    /// The part after `#`.
    pub heading: Option<String>,
    /// The part after `|`; `None` when empty.
    pub alias: Option<String>,
}

impl LinkRef {
    /// What a rendered link shows: the alias, else `target › heading`.
    pub fn label(&self) -> String {
        match (&self.alias, &self.heading) {
            (Some(a), _) => a.clone(),
            (None, Some(h)) if self.target.is_empty() => h.clone(),
            (None, Some(h)) => format!("{} › {h}", self.target),
            (None, None) => self.target.clone(),
        }
    }
}

/// Any text is a link reference, so parsing cannot fail: the error type is
/// the never type, and callers use [`Result::into_ok`].
impl FromStr for LinkRef {
    type Err = !;

    fn from_str(inner: &str) -> Result<LinkRef, !> {
        let (reference, alias) = match inner.split_once('|') {
            // `[[Note\|alias]]`: the `\` escapes the `|` inside a table.
            Some((r, a)) => (
                r.strip_suffix('\\').unwrap_or(r),
                Some(a.trim()).filter(|a| !a.is_empty()),
            ),
            None => (inner, None),
        };
        let (target, heading) = match reference.split_once('#') {
            Some((t, h)) => (t, Some(h.trim().to_owned())),
            None => (reference, None),
        };
        Ok(LinkRef {
            target: target.trim().to_owned(),
            heading,
            alias: alias.map(str::to_owned),
        })
    }
}

/// `Note#Heading|alias` -> its parts. Accepts the text inside `[[...]]`
/// or the whole `[[...]]` / `![[...]]`.
pub fn split_link(text: &str) -> LinkRef {
    let inner = text
        .trim_prefix('!')
        .strip_circumfix("[[", "]]")
        .unwrap_or(text);
    inner.parse::<LinkRef>().into_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_target_heading_alias() {
        let l = split_link("Note#H|alias");
        assert_eq!(
            (l.target.as_str(), l.heading.as_deref(), l.alias.as_deref()),
            ("Note", Some("H"), Some("alias"))
        );
        assert_eq!(split_link("![[img.png]]").target, "img.png");
        assert_eq!(split_link("[[A#B]]").label(), "A › B");
        assert_eq!(split_link("#Local").label(), "Local");
        assert_eq!(split_link("A| ").alias, None);
        let l = split_link("[[Table view\\|Table]]");
        assert_eq!(
            (l.target.as_str(), l.alias.as_deref()),
            ("Table view", Some("Table"))
        );
        assert_eq!(split_link("Note#H\\|x").heading.as_deref(), Some("H"));
    }
}
