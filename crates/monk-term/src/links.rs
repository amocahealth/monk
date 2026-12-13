//! What Ctrl/Cmd+click opens in a terminal line: a web address, or a file
//! path with an optional `:line[:column]`, as compilers and agents print.

/// Something on a terminal line that can be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// An `http://` or `https://` address.
    Url(String),
    /// A path (relative or absolute), with the line it names.
    File {
        /// As printed.
        path: String,
        /// The line, from 1.
        line: Option<u32>,
    },
}

/// The link under column `col` of `text` (columns counted in characters).
pub fn link_at(text: &str, col: usize) -> Option<Link> {
    let chars: Vec<char> = text.chars().collect();
    if col >= chars.len() || stop(chars[col]) {
        return None;
    }
    let mut start = col;
    while start > 0 && !stop(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < chars.len() && !stop(chars[end]) {
        end += 1;
    }
    let word: String = chars[start..end].iter().collect();
    let word = word.trim_end_matches(['.', ',', ';', ')', ']', '}', '\'', '"', '>']);
    let word = word.trim_start_matches(['(', '[', '{', '\'', '"', '<']);
    if word.starts_with("https://") || word.starts_with("http://") {
        return (word.len() > "https://".len()).then(|| Link::Url(word.to_owned()));
    }
    file(word)
}

fn stop(c: char) -> bool {
    c.is_whitespace() || matches!(c, '`' | '|' | '\u{2502}')
}

/// `src/main.rs:42:7`, `./notes/Plan.md`, `/etc/hosts`: a path with a
/// folder or an extension.
fn file(word: &str) -> Option<Link> {
    let mut parts = word.splitn(3, ':');
    let path = parts.next()?;
    let line = parts
        .next()
        .and_then(|l| l.parse::<u32>().ok())
        .filter(|l| *l > 0);
    let looks_like_path = (path.contains('/') || path.contains('\\'))
        || path.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && (1..=8).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
        });
    let sane = !path.is_empty()
        && !path.contains("://")
        && path.chars().any(|c| c.is_alphanumeric())
        && !path.chars().all(|c| c.is_ascii_digit() || c == '.');
    (looks_like_path && sane).then(|| Link::File {
        path: path.to_owned(),
        line,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_addresses_and_paths_under_the_pointer() {
        let line = "see https://example.com/a?b=1. and src/main.rs:42:7 too";
        assert_eq!(
            link_at(line, 6),
            Some(Link::Url("https://example.com/a?b=1".into()))
        );
        assert_eq!(
            link_at(line, 40),
            Some(Link::File {
                path: "src/main.rs".into(),
                line: Some(42)
            })
        );
        assert_eq!(link_at(line, 0), None, "a plain word");
        assert_eq!(link_at(line, 3), None, "a space");
        assert_eq!(
            link_at("error in (Notes/Plan.md)", 12),
            Some(Link::File {
                path: "Notes/Plan.md".into(),
                line: None
            })
        );
        assert_eq!(link_at("version 1.2.3", 9), None, "a version is not a file");
        assert_eq!(link_at("ok.", 0), None);
        assert_eq!(
            link_at("README.md", 2),
            Some(Link::File {
                path: "README.md".into(),
                line: None
            })
        );
    }
}
