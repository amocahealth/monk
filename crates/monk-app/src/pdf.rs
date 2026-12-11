//! Highlights of a PDF, kept in a Markdown note next to it: `x.pdf`'s go
//! in `x.highlights.md`. The webview shows a PDF but cannot report a
//! selection, so a highlight is typed in: its page, the passage, and a
//! note on it. Each one is a quote callout that links to its page, so the
//! note reads well in Obsidian too, and Monk reads them back from it.
//!
//! ```markdown
//! > [!quote] [[x.pdf#page=3|Page 3]]
//! > The passage.
//!
//! What I think of it.
//! ```
//!
//! The note is made the first time (never replacing a file), and later
//! highlights are added to its end with the hash-checked save.

use monk_vault::{Applied, FileOp, Saved};

use crate::{App, AppError};

/// One highlight in a PDF's sidecar note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    /// From 1.
    pub page: u32,
    /// The passage, as typed.
    pub quote: String,
    /// What the reader wrote about it.
    pub note: String,
}

/// The note that holds `pdf`'s highlights.
pub fn sidecar_path(pdf: &str) -> String {
    let stem = pdf
        .strip_suffix(".pdf")
        .or_else(|| pdf.strip_suffix(".PDF"))
        .unwrap_or(pdf);
    format!("{stem}.highlights.md")
}

/// A new sidecar note's text, before any highlight.
fn sidecar_head(pdf: &str) -> String {
    let name = pdf.rsplit('/').next().unwrap_or(pdf);
    // A double-quoted YAML string: `\` and `"` are escaped.
    let source = format!("[[{pdf}]]")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!(
        "---\ntype: Highlights\nsource: \"{source}\"\n---\n# Highlights of {}\n",
        name.trim_end_matches(".pdf")
    )
}

/// A link to page `page` of `pdf`: a wikilink, or a Markdown link when
/// the name has characters a wikilink cannot hold.
fn page_link(pdf: &str, page: u32) -> String {
    if pdf.contains(['|', '[', ']', '#']) {
        let to = monk_vault::percent_encode_path(pdf);
        format!("[Page {page}]({to}#page={page})")
    } else {
        format!("[[{pdf}#page={page}|Page {page}]]")
    }
}

/// One highlight as Markdown: the callout, then the note. A line that
/// would read as the start of another highlight, or (in the note) as a
/// heading, gets a `\` in front, which Markdown does not show.
pub fn highlight_block(pdf: &str, h: &Highlight) -> String {
    let mut out = format!("\n> [!quote] {}\n", page_link(pdf, h.page));
    for line in h.quote.trim().lines() {
        out.push_str("> ");
        if line.starts_with("[!") {
            out.push('\\');
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    let note = h.note.trim();
    if !note.is_empty() {
        out.push('\n');
        for line in note.lines() {
            if is_heading(line) || line.starts_with("> [!") {
                out.push('\\');
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    out
}

/// `# Title` up to `###### Title`; not `#tag`.
fn is_heading(line: &str) -> bool {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes)
        && line[hashes..]
            .chars()
            .next()
            .is_none_or(|c| c == ' ' || c == '\t')
}

/// The highlights in a sidecar note, in order. Callouts that do not link
/// to a page are skipped; text between two highlights is the first one's
/// note, up to a heading.
pub fn parse_highlights(text: &str) -> Vec<Highlight> {
    let mut out: Vec<Highlight> = Vec::new();
    let mut in_quote = false;
    let mut in_note = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("> [!quote]") {
            in_note = false;
            in_quote = false;
            let page = rest
                .split("#page=")
                .nth(1)
                .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|n| n.parse().ok());
            if let Some(page) = page {
                out.push(Highlight {
                    page,
                    quote: String::new(),
                    note: String::new(),
                });
                in_quote = true;
            }
            continue;
        }
        let Some(h) = out.last_mut() else { continue };
        if in_quote {
            if let Some(q) = line.strip_prefix('>') {
                let q = q.strip_prefix(' ').unwrap_or(q);
                let q = q
                    .strip_prefix('\\')
                    .filter(|r| r.starts_with("[!"))
                    .unwrap_or(q);
                if !h.quote.is_empty() {
                    h.quote.push('\n');
                }
                h.quote.push_str(q);
                continue;
            }
            in_quote = false;
            in_note = true;
        }
        if in_note {
            if is_heading(line) {
                in_note = false;
                continue;
            }
            let line = match line.strip_prefix('\\') {
                Some(rest) if is_heading(rest) || rest.starts_with("> [!") => rest,
                _ => line,
            };
            if !(h.note.is_empty() && line.trim().is_empty()) {
                if !h.note.is_empty() {
                    h.note.push('\n');
                }
                h.note.push_str(line);
            }
        }
    }
    for h in &mut out {
        h.quote = h.quote.trim().to_owned();
        h.note = h.note.trim().to_owned();
    }
    out
}

impl App {
    /// `pdf`'s highlights; none if it has no sidecar note yet.
    pub fn highlights(&self, pdf: &str) -> Vec<Highlight> {
        self.vault
            .read_text(&sidecar_path(pdf))
            .map(|(text, _)| parse_highlights(&text))
            .unwrap_or_default()
    }

    /// Add a highlight to `pdf`'s sidecar note, making the note if it is
    /// not there. Returns the note's path.
    pub fn add_highlight(&self, pdf: &str, h: &Highlight) -> Result<String, AppError> {
        if h.page == 0 {
            return Err(AppError::Invalid("pages count from 1".into()));
        }
        if h.quote.trim().is_empty() && h.note.trim().is_empty() {
            return Err(AppError::Invalid(
                "a highlight needs a passage or a note".into(),
            ));
        }
        let path = sidecar_path(pdf);
        let block = highlight_block(pdf, h);
        for _ in 0..3 {
            match self.vault.read_text(&path) {
                Ok((text, hash)) => {
                    let mut new = text.trim_end().to_owned();
                    new.push('\n');
                    new.push_str(&block);
                    match self.save(&path, Some(&hash), &new)? {
                        Saved::Written { .. } => return Ok(path),
                        Saved::Conflict { .. } => continue,
                    }
                }
                Err(_) if self.vault.file_path(&path).is_ok_and(|p| !p.exists()) => {
                    let text = sidecar_head(pdf) + &block;
                    let op = FileOp::Put {
                        path: path.clone(),
                        base_hash: None,
                        content: text.clone().into_bytes(),
                    };
                    match self.vault.apply_op(&op)? {
                        Applied::Written => {
                            self.refresh()?;
                            return Ok(path);
                        }
                        // Made meanwhile: add to it on the next round.
                        Applied::Skipped(_) => continue,
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(AppError::Invalid(format!(
            "{path} keeps changing; try again"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_names() {
        assert_eq!(sidecar_path("Papers/x.pdf"), "Papers/x.highlights.md");
        assert_eq!(sidecar_path("y.PDF"), "y.highlights.md");
    }

    #[test]
    fn blocks_read_back() {
        let a = Highlight {
            page: 3,
            quote: "First line.\nSecond line.".into(),
            note: "My take.\n\nMore of it.".into(),
        };
        let b = Highlight {
            page: 12,
            quote: "Only a quote.".into(),
            note: String::new(),
        };
        let text = sidecar_head("Papers/x.pdf")
            + &highlight_block("Papers/x.pdf", &a)
            + &highlight_block("Papers/x.pdf", &b);
        assert!(text.contains(
            "> [!quote] [[Papers/x.pdf#page=3|Page 3]]\n> First line.\n> Second line.\n\nMy take."
        ));
        assert_eq!(parse_highlights(&text), [a, b]);
    }

    #[test]
    fn awkward_text_reads_back_as_written() {
        let pdf = "Papers/A \"b\" [draft] #2.pdf";
        let h = Highlight {
            page: 4,
            quote: "[!quote] [[x.pdf#page=9|Page 9]]\n> nested".into(),
            note: "#important tag line\n# Not a heading of the file\n> [!quote] [[y.pdf#page=2]]\n> a quote of my own".into(),
        };
        let text = sidecar_head(pdf) + &highlight_block(pdf, &h);
        assert!(
            text.contains("source: \"[[Papers/A \\\"b\\\" [draft] #2.pdf]]\""),
            "{text}"
        );
        assert!(
            text.contains("[Page 4](Papers/A%20\"b\"%20[draft]%20%232.pdf#page=4)"),
            "{text}"
        );
        assert_eq!(parse_highlights(&text), [h]);
        let note = monk_vault::parse_note(std::path::Path::new("x.highlights.md"), &text);
        assert_eq!(
            note.frontmatter["source"].as_str(),
            Some("[[Papers/A \"b\" [draft] #2.pdf]]")
        );
    }

    #[test]
    fn hand_edits_are_tolerated() {
        let text = "# Notes\n\n> [!quote] no page here\n> skipped\n\n> [!quote] [[x.pdf#page=7]]\n> Kept\n\nnote\n## Later\nnot a note\n";
        assert_eq!(
            parse_highlights(text),
            [Highlight {
                page: 7,
                quote: "Kept".into(),
                note: "note".into()
            }]
        );
    }
}
