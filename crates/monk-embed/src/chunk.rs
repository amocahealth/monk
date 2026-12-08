//! Cutting a note into chunks: a heading starts a new chunk, and paragraphs
//! join the current one until it reaches about `max_chars` characters. Code
//! blocks stay whole. The same body always gives the same chunks.

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// Position in the note, from 0.
    pub ordinal: usize,
    /// The nearest heading above the chunk ("" before the first).
    pub heading: String,
    pub text: String,
    /// The chunk's first line in the body, from 1.
    pub line: usize,
}

impl Chunk {
    /// What is embedded: the note title and heading give a short chunk its
    /// context.
    pub fn embed_text(&self, title: &str) -> String {
        match self.heading.as_str() {
            "" => format!("{title}\n{}", self.text),
            h => format!("{title}\n{h}\n{}", self.text),
        }
    }
}

/// The chunks of a note body (frontmatter already removed). Blank chunks
/// are left out.
pub fn chunks(body: &str, max_chars: usize) -> Vec<Chunk> {
    let max_chars = max_chars.max(80);
    let mut out: Vec<Chunk> = Vec::new();
    let mut heading = String::new();
    // The chunk being built: its text and first line.
    let mut cur = String::new();
    let mut cur_line = 0;
    // The paragraph being read.
    let mut para = String::new();
    let mut para_line = 0;
    let mut fence: Option<String> = None;

    fn flush(out: &mut Vec<Chunk>, heading: &str, text: &mut String, line: usize) {
        let t = text.trim();
        if !t.is_empty() {
            out.push(Chunk {
                ordinal: out.len(),
                heading: heading.to_owned(),
                text: t.to_owned(),
                line,
            });
        }
        text.clear();
    }
    // Adds the paragraph to the chunk, splitting what is too long.
    let end_para = |out: &mut Vec<Chunk>,
                    heading: &str,
                    cur: &mut String,
                    cur_line: &mut usize,
                    para: &mut String,
                    para_line: usize| {
        if para.trim().is_empty() {
            para.clear();
            return;
        }
        if !cur.is_empty() && cur.chars().count() + para.chars().count() > max_chars {
            flush(out, heading, cur, *cur_line);
        }
        if cur.is_empty() {
            *cur_line = para_line;
        } else {
            cur.push_str("\n\n");
        }
        cur.push_str(para.trim_end());
        para.clear();
        // A single paragraph far over the limit is cut at line ends, or
        // at `max_chars` when it has none.
        while cur.chars().count() > max_chars * 2 {
            let limit = cur
                .char_indices()
                .nth(max_chars)
                .map_or(cur.len(), |(i, _)| i);
            let cut = cur[..limit].rfind('\n').filter(|&i| i > 0).unwrap_or(limit);
            let rest = cur[cut..].trim_start().to_owned();
            let lines_in_head = cur[..cut].matches('\n').count();
            let mut head = cur[..cut].to_owned();
            flush(out, heading, &mut head, *cur_line);
            *cur_line += lines_in_head + 1;
            *cur = rest;
        }
    };

    for (i, line) in body.lines().enumerate() {
        let n = i + 1;
        let trimmed = line.trim_start();
        if let Some(f) = &fence {
            para.push_str(line);
            para.push('\n');
            if trimmed.starts_with(f.as_str()) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            if para.is_empty() {
                para_line = n;
            }
            fence = Some(trimmed[..3].to_owned());
            para.push_str(line);
            para.push('\n');
            continue;
        }
        if let Some(h) = heading_text(line) {
            end_para(
                &mut out,
                &heading,
                &mut cur,
                &mut cur_line,
                &mut para,
                para_line,
            );
            flush(&mut out, &heading, &mut cur, cur_line);
            heading = h;
            continue;
        }
        if line.trim().is_empty() {
            end_para(
                &mut out,
                &heading,
                &mut cur,
                &mut cur_line,
                &mut para,
                para_line,
            );
            continue;
        }
        if para.is_empty() {
            para_line = n;
        }
        para.push_str(line);
        para.push('\n');
    }
    end_para(
        &mut out,
        &heading,
        &mut cur,
        &mut cur_line,
        &mut para,
        para_line,
    );
    flush(&mut out, &heading, &mut cur, cur_line);
    out
}

/// `## Title` → `Title`.
fn heading_text(line: &str) -> Option<String> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &line[hashes..];
    if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t')) {
        return None; // `#tag`
    }
    Some(rest.trim().trim_end_matches('#').trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_start_chunks_and_paragraphs_join() {
        let body = "Intro line.\n\n# One\nFirst para.\n\nSecond para.\n## Two ##\n#tag is text\n";
        let c = chunks(body, 1000);
        assert_eq!(c.len(), 3);
        assert_eq!(
            (c[0].heading.as_str(), c[0].text.as_str(), c[0].line),
            ("", "Intro line.", 1)
        );
        assert_eq!(c[1].heading, "One");
        assert_eq!(c[1].text, "First para.\n\nSecond para.");
        assert_eq!(c[1].line, 4);
        assert_eq!(
            (c[2].heading.as_str(), c[2].text.as_str()),
            ("Two", "#tag is text")
        );
        assert_eq!(c[2].ordinal, 2);
        assert_eq!(c[1].embed_text("T"), "T\nOne\nFirst para.\n\nSecond para.");
        assert_eq!(chunks(body, 1000), c, "deterministic");
    }

    #[test]
    fn long_text_splits_and_code_stays_whole() {
        let para = "word ".repeat(30); // 150 chars
        let body = format!("{para}\n\n{para}\n\n```\n# not a heading\n\ncode\n```\n");
        let c = chunks(&body, 160);
        assert_eq!(c.len(), 3);
        assert_eq!(c[2].text, "```\n# not a heading\n\ncode\n```");
        assert_eq!((c[1].line, c[2].line), (3, 5));
        // Under the limit, the code joins the paragraph before it.
        assert_eq!(chunks(&body, 200).len(), 2);
        let long = "x".repeat(1000);
        let c = chunks(&long, 100);
        assert!(c.len() >= 5 && c.iter().all(|c| c.text.chars().count() <= 200));
        assert_eq!(c.iter().map(|c| c.text.len()).sum::<usize>(), 1000);
        assert!(chunks("\n\n# Empty\n\n", 100).is_empty());
    }
}
