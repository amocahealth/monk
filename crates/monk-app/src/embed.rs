//! `![[...]]` embeds: which part of which file a page shows in place of
//! the link. A note embed is Markdown to render (the whole body, one
//! section, or one block); an attachment embed is a file the page plays
//! through the asset server ([`crate::assets`]).

use serde::Serialize;

use crate::App;

/// What an `![[target]]` shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Embed {
    /// Markdown from a note: its body, a section or a block. `line` is the
    /// file line (from 1) the text starts at.
    Note {
        /// Vault path of the note.
        path: String,
        /// The note's title.
        title: String,
        /// The Markdown to render.
        text: String,
        /// File line the text starts at, from 1.
        line: usize,
    },
    /// An attachment.
    File {
        /// Vault path of the file.
        path: String,
        /// How the page plays it.
        kind: Media,
    },
    /// The note exists but has no such heading or block.
    NoPart {
        /// Vault path of the note.
        path: String,
        /// What the link names after `#`.
        part: String,
    },
    /// Nothing in the vault has that name.
    Missing,
}

/// The kind of an embedded attachment, by extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Media {
    /// An image.
    Image,
    /// Audio.
    Audio,
    /// Video.
    Video,
    /// A PDF.
    Pdf,
    /// Any other file.
    Other,
}

impl Media {
    /// The kind of `path`'s file, by its extension.
    pub fn of(path: &str) -> Media {
        let ext = path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" => Media::Image,
            "mp3" | "wav" | "m4a" | "ogg" | "oga" | "flac" | "3gp" => Media::Audio,
            "mp4" | "webm" | "ogv" | "mov" | "mkv" => Media::Video,
            "pdf" => Media::Pdf,
            _ => Media::Other,
        }
    }

    /// The MIME type a page needs to play the file.
    pub fn mime(path: &str) -> &'static str {
        let ext = path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "svg" => "image/svg+xml",
            "avif" => "image/avif",
            "mp3" => "audio/mpeg",
            "wav" => "audio/wav",
            "m4a" => "audio/mp4",
            "ogg" | "oga" => "audio/ogg",
            "flac" => "audio/flac",
            "3gp" => "video/3gpp",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            "ogv" => "video/ogg",
            "mov" => "video/quicktime",
            "mkv" => "video/x-matroska",
            "pdf" => "application/pdf",
            _ => "application/octet-stream",
        }
    }
}

/// The part of a note a link names after `#`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// The whole note.
    Whole,
    /// `#A#B`: heading `B` under heading `A`.
    Heading(Vec<String>),
    /// `#^id`.
    Block(String),
}

/// `Note#A#B` → (`Note`, heading path); `Note#^id` → (`Note`, block).
/// An `|alias` is dropped.
pub fn split_target(target: &str) -> (&str, Part) {
    let target = target.split_once('|').map_or(target, |(t, _)| t).trim();
    let Some((name, rest)) = target.split_once('#') else {
        return (target, Part::Whole);
    };
    let part = match rest.strip_prefix('^') {
        Some(id) => Part::Block(id.trim().to_owned()),
        None => {
            let path: Vec<String> = rest
                .split('#')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if path.is_empty() {
                Part::Whole
            } else {
                Part::Heading(path)
            }
        }
    };
    (name.trim(), part)
}

impl App {
    /// What `![[target]]` shows.
    pub fn embed(&self, target: &str) -> Embed {
        let (name, part) = split_target(target);
        if monk_vault::is_attachment(name) {
            return match self.find_file(name) {
                Some(path) => Embed::File {
                    kind: Media::of(&path),
                    path,
                },
                None => Embed::Missing,
            };
        }
        let Some(path) = self.resolve(name) else {
            return Embed::Missing;
        };
        let Ok(doc) = self.read(&path) else {
            return Embed::Missing;
        };
        let title = {
            let notes = self.notes();
            notes
                .iter()
                .find(|n| n.path == path)
                .map(|n| n.title.clone())
                .unwrap_or_else(|| name.to_owned())
        };
        let found = match &part {
            Part::Whole => Some(body(&doc.text)),
            Part::Heading(headings) => section(&doc.text, headings),
            Part::Block(id) => block(&doc.text, id),
        };
        match found {
            Some((line, text)) => Embed::Note {
                path,
                title,
                text,
                line,
            },
            None => Embed::NoPart {
                path,
                part: target
                    .split_once('#')
                    .map(|(_, p)| p.to_owned())
                    .unwrap_or_default(),
            },
        }
    }

    /// The vault file an attachment link names: its path, or the shortest
    /// path that ends with it (Obsidian links attachments by file name).
    pub fn find_file(&self, name: &str) -> Option<String> {
        let files = self.vault.files().ok()?;
        let index = monk_vault::FileIndex::new(
            files
                .into_iter()
                .filter(|f| f.kind != monk_vault::FileKind::Folder)
                .map(|f| f.path),
        );
        index
            .resolve(name.trim_start_matches('/'))
            .map(str::to_owned)
    }
}

/// A hover preview of a link's target: the start of the note (or of the
/// section or block the link names).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Preview {
    /// Vault path of the note.
    pub path: String,
    /// The note's title.
    pub title: String,
    /// The lines shown.
    pub text: String,
    /// The note goes on past `text`.
    pub more: bool,
}

impl App {
    /// What hovering `[[target]]` shows: at most `max_lines` lines of the
    /// note's part the link names. `None` for a missing note, a missing
    /// part, or an attachment.
    pub fn preview(&self, target: &str, max_lines: usize) -> Option<Preview> {
        match self.embed(target) {
            Embed::Note {
                path, title, text, ..
            } => {
                let (text, more) = excerpt(&text, max_lines);
                Some(Preview {
                    path,
                    title,
                    text,
                    more,
                })
            }
            _ => None,
        }
    }
}

/// The first `max_lines` lines of Markdown `text`, cut at a blank line
/// when there is one (so a paragraph is not split), with a code fence left
/// open closed. Returns whether anything was left out.
pub fn excerpt(text: &str, max_lines: usize) -> (String, bool) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= max_lines {
        return (text.to_owned(), false);
    }
    let mut end = max_lines.max(1);
    if let Some(blank) = (1..end).rev().find(|&i| lines[i].trim().is_empty()) {
        end = blank;
    }
    let mut out = lines[..end].join("\n");
    let fences = lines[..end]
        .iter()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("```") || t.starts_with("~~~")
        })
        .count();
    if fences % 2 == 1 {
        out.push_str("\n```");
    }
    out.push('\n');
    (out, true)
}

/// The note's text after its frontmatter, and the line it starts at.
pub fn body(text: &str) -> (usize, String) {
    let line = monk_vault::parse_note(std::path::Path::new("x.md"), text).body_line;
    let rest: Vec<&str> = text.lines().skip(line.saturating_sub(1)).collect();
    (line, rest.join("\n").trim_end().to_owned() + "\n")
}

/// The section under the heading `path` (its last name, under the others
/// in order), from the heading to the next one of the same or a higher
/// level. Names match without case.
pub fn section(text: &str, path: &[String]) -> Option<(usize, String)> {
    let outline = monk_vault::content::outline(text);
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let mut from = 0;
    let mut level = 0;
    let mut found = None;
    for name in path {
        let i = outline
            .iter()
            .enumerate()
            .skip(from)
            .take_while(|(_, h)| found.is_none() || h.level > level)
            .find(|(_, h)| same(&h.text, name))
            .map(|(i, _)| i)?;
        level = outline[i].level;
        found = Some(i);
        from = i + 1;
    }
    let h = &outline[found?];
    let end = outline
        .iter()
        .find(|o| o.line > h.line && o.level <= h.level)
        .map_or(usize::MAX, |o| o.line);
    let lines: Vec<&str> = text
        .lines()
        .enumerate()
        .filter(|(i, _)| i + 1 >= h.line && i + 1 < end)
        .map(|(_, l)| l)
        .collect();
    Some((h.line, lines.join("\n").trim_end().to_owned() + "\n"))
}

/// The block `^id` names: its paragraph or list item (with the item's
/// nested lines), or for a lone `^id` line the block just above it. The
/// `^id` itself is left out.
pub fn block(text: &str, id: &str) -> Option<(usize, String)> {
    let note = monk_vault::parse_note(std::path::Path::new("x.md"), text);
    let b = note.blocks.iter().find(|b| b.id.eq_ignore_ascii_case(id))?;
    let lines: Vec<&str> = text.lines().collect();
    let at = b.line - 1;
    let marker = format!("^{}", b.id);
    let strip = |l: &str| -> String {
        let t = l.trim_end();
        match t.strip_suffix(&marker) {
            Some(rest) => rest.trim_end().to_owned(),
            None => t.to_owned(),
        }
    };
    let blank = |l: &str| l.trim().is_empty();
    let heading = |l: &str| l.trim_start().starts_with('#');
    let own = strip(lines.get(at)?);
    let (start, end) = if own.trim().is_empty() {
        // A lone `^id`: the block above, up to a blank line.
        let end = (0..at).rev().find(|&i| !blank(lines[i]))?;
        let mut start = end;
        while start > 0 && !blank(lines[start - 1]) && !heading(lines[start]) {
            start -= 1;
        }
        (start, end)
    } else if is_item(&own) {
        let indent = own.len() - own.trim_start().len();
        let mut end = at;
        while end + 1 < lines.len() {
            let next = lines[end + 1];
            if blank(next) || next.len() - next.trim_start().len() <= indent {
                break;
            }
            end += 1;
        }
        (at, end)
    } else if heading(&own) {
        (at, at)
    } else {
        let mut start = at;
        while start > 0 && !blank(lines[start - 1]) && !heading(lines[start - 1]) {
            start -= 1;
        }
        (start, at)
    };
    let out: Vec<String> = (start..=end).map(|i| strip(lines[i])).collect();
    Some((start + 1, out.join("\n").trim_end().to_owned() + "\n"))
}

fn is_item(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return true;
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntags: [a]\n---\n# Top\n\nIntro line.\n\n## One\n\nFirst para\ncontinues. ^p1\n\n- item a ^i1\n  - nested\n- item b\n\n### Deep\n\nDeep text.\n\n## Two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n^t1\n";

    #[test]
    fn targets_split() {
        assert_eq!(split_target("Note"), ("Note", Part::Whole));
        assert_eq!(
            split_target("Note#One#Deep|alias"),
            ("Note", Part::Heading(vec!["One".into(), "Deep".into()]))
        );
        assert_eq!(split_target("Note#^p1"), ("Note", Part::Block("p1".into())));
        assert_eq!(split_target("#^p1"), ("", Part::Block("p1".into())));
    }

    #[test]
    fn body_skips_frontmatter() {
        let (line, text) = body(NOTE);
        assert_eq!(line, 4);
        assert!(text.starts_with("# Top\n"));
    }

    #[test]
    fn sections_stop_at_same_level() {
        let (line, text) = section(NOTE, &["one".into()]).unwrap();
        assert_eq!(line, 8);
        assert!(text.starts_with("## One"));
        assert!(text.contains("Deep text."));
        assert!(!text.contains("## Two"));
        let (_, deep) = section(NOTE, &["One".into(), "Deep".into()]).unwrap();
        assert_eq!(deep, "### Deep\n\nDeep text.\n");
        assert!(section(NOTE, &["Two".into(), "Deep".into()]).is_none());
        assert!(section(NOTE, &["Nope".into()]).is_none());
    }

    #[test]
    fn blocks_are_paragraphs_items_or_the_block_above() {
        assert_eq!(
            block(NOTE, "p1").unwrap(),
            (10, "First para\ncontinues.\n".into())
        );
        assert_eq!(
            block(NOTE, "i1").unwrap(),
            (13, "- item a\n  - nested\n".into())
        );
        assert_eq!(
            block(NOTE, "t1").unwrap().1,
            "| a | b |\n|---|---|\n| 1 | 2 |\n"
        );
        assert!(block(NOTE, "zz").is_none());
    }

    #[test]
    fn excerpts_cut_at_blank_lines_and_close_fences() {
        let text = "one\ntwo\n\nthree\nfour\nfive\n";
        assert_eq!(excerpt(text, 4), ("one\ntwo\n".into(), true));
        assert_eq!(excerpt(text, 10), (text.into(), false));
        let code = "```rust\nfn a() {}\nfn b() {}\nfn c() {}\n```\n";
        let (cut, more) = excerpt(code, 3);
        assert!(more);
        assert!(cut.ends_with("```\n"));
        assert_eq!(cut.matches("```").count(), 2);
    }

    #[test]
    fn media_kinds() {
        assert_eq!(Media::of("a/b.PDF"), Media::Pdf);
        assert_eq!(Media::of("x.webm"), Media::Video);
        assert_eq!(Media::of("x.mp3"), Media::Audio);
        assert_eq!(Media::of("x.png"), Media::Image);
        assert_eq!(Media::of("x.zip"), Media::Other);
        assert_eq!(Media::mime("x.mp4"), "video/mp4");
    }
}
