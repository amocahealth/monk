//! A pull request or an issue as a Markdown note (docs/github.md): the
//! facts in frontmatter, the thread in the body, one heading per comment.
//! Pure, so the app shows the note for review before anything is written.

use crate::{Kind, Thread};

/// The note's text for `thread` of `repo` (`owner/name`).
///
/// Frontmatter strings are written as JSON strings, which YAML reads as
/// double-quoted scalars, so a title with `:` or `#` stays one value.
pub fn note_text(repo: &str, kind: Kind, thread: &Thread) -> String {
    let q = |s: &str| serde_json::Value::from(s).to_string();
    let mut out = String::from("---\n");
    out.push_str(&format!(
        "github: {}\n",
        q(&format!("{repo}#{}", thread.number))
    ));
    out.push_str(&format!(
        "type: {}\n",
        match kind {
            Kind::Pr => "pull-request",
            Kind::Issue => "issue",
        }
    ));
    out.push_str(&format!("url: {}\n", q(&thread.url)));
    out.push_str(&format!("state: {}\n", q(&thread.state.to_lowercase())));
    if !thread.author.login.is_empty() {
        out.push_str(&format!("author: {}\n", q(&thread.author.login)));
    }
    if !thread.labels.is_empty() {
        out.push_str("labels:\n");
        for l in &thread.labels {
            out.push_str(&format!("  - {}\n", q(&l.name)));
        }
    }
    if let Some(day) = day(&thread.created_at) {
        out.push_str(&format!("created: {day}\n"));
    }
    out.push_str("---\n\n");
    out.push_str(&format!("# {}\n\n", one_line(&thread.title)));
    let by = |login: &str| {
        if login.is_empty() {
            "a deleted user".to_owned()
        } else {
            format!("@{login}")
        }
    };
    out.push_str(&format!(
        "{} {} by {}",
        capital(kind.noun()),
        thread.number,
        by(&thread.author.login)
    ));
    if let Some(day) = day(&thread.created_at) {
        out.push_str(&format!(", {day}"));
    }
    out.push_str(&format!(". [On GitHub]({})\n\n", thread.url));
    push_body(&mut out, &thread.body);
    for c in &thread.comments {
        out.push_str(&format!("## {}", by(&c.author.login)));
        if let Some(day) = day(&c.created_at) {
            out.push_str(&format!(", {day}"));
        }
        out.push_str("\n\n");
        push_body(&mut out, &c.body);
    }
    out
}

/// Where the note goes: `GitHub/<name> #<n> <title>.md`, with characters
/// that file systems or wikilinks dislike left out.
pub fn note_path(repo: &str, thread: &Thread) -> String {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    let title: String = one_line(&thread.title)
        .chars()
        .filter(|c| !"/\\:*?\"<>|[]#^%".contains(*c))
        .collect();
    let mut title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() > 60 {
        // Cut at the last word that fits, or at 60 characters.
        let cut: String = title.chars().take(60).collect();
        title = match cut.rfind(' ') {
            Some(i) if i > 20 => cut[..i].to_owned(),
            _ => cut.trim_end().to_owned(),
        };
    }
    let stem = format!("{name} {} {title}", thread.number);
    format!("GitHub/{}.md", stem.trim().trim_start_matches('.'))
}

/// A body, with GitHub's CRLF line ends made LF, and a line of its own.
fn push_body(out: &mut String, body: &str) {
    let body = body.replace("\r\n", "\n");
    let body = body.trim();
    if body.is_empty() {
        out.push_str("*No text.*\n\n");
    } else {
        out.push_str(body);
        out.push_str("\n\n");
    }
}

/// `2026-12-13T09:30:00Z` as `2026-12-13`.
fn day(iso: &str) -> Option<&str> {
    let d = iso.get(..10)?;
    let ok = d.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 => b == b'-',
        _ => b.is_ascii_digit(),
    });
    ok.then_some(d)
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Comment, Label, Login};

    fn thread() -> Thread {
        Thread {
            number: 42,
            title: "Parser: drops [[links]] in #tags".into(),
            body: "Steps:\r\n1. open\r\n".into(),
            author: Login {
                login: "ada".into(),
            },
            state: "OPEN".into(),
            labels: vec![Label { name: "bug".into() }],
            created_at: "2026-12-01T10:00:00Z".into(),
            url: "https://github.com/me/notes/issues/42".into(),
            comments: vec![
                Comment {
                    author: Login {
                        login: "bob".into(),
                    },
                    body: "Same here.".into(),
                    created_at: "2026-12-02T08:00:00Z".into(),
                },
                Comment {
                    author: Login::default(),
                    body: String::new(),
                    created_at: String::new(),
                },
            ],
        }
    }

    #[test]
    fn a_thread_becomes_a_note() {
        let text = note_text("me/notes", Kind::Issue, &thread());
        assert!(
            text.starts_with("---\ngithub: \"me/notes#42\"\ntype: issue\n"),
            "{text}"
        );
        assert!(text.contains("state: \"open\"\n"));
        assert!(text.contains("labels:\n  - \"bug\"\n"));
        assert!(text.contains("created: 2026-12-01\n"));
        assert!(text.contains("# Parser: drops [[links]] in #tags\n"));
        assert!(text.contains(
            "Issue 42 by @ada, 2026-12-01. [On GitHub](https://github.com/me/notes/issues/42)"
        ));
        assert!(text.contains("Steps:\n1. open\n"), "CRLF made LF");
        assert!(text.contains("## @bob, 2026-12-02\n\nSame here.\n"));
        assert!(text.contains("## a deleted user\n\n*No text.*\n"));
        assert!(!text.contains('\r'));
    }

    #[test]
    fn its_path_is_safe() {
        assert_eq!(
            note_path("me/notes", &thread()),
            "GitHub/notes 42 Parser drops links in tags.md"
        );
        let long = Thread {
            title: "x".repeat(200),
            ..thread()
        };
        assert!(note_path("me/notes", &long).len() < 90);
        let words = Thread {
            title: "Missions and composable Relate packs; data reports and charts".into(),
            ..thread()
        };
        assert_eq!(
            note_path("me/notes", &words),
            "GitHub/notes 42 Missions and composable Relate packs; data reports and.md"
        );
    }
}
