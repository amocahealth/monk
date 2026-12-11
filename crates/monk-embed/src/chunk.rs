//! Cutting a note into chunks: a heading starts a new chunk, and paragraphs
//! join the current one until it reaches about `max_chars` characters. Code
//! blocks stay whole. The same body always gives the same chunks.

/// A piece of a note body, embedded as one vector.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// Position in the note, from 0.
    pub ordinal: usize,
    /// The nearest heading above the chunk ("" before the first).
    pub heading: String,
    /// The chunk's Markdown.
    pub text: String,
    /// The chunk's first line in the body, from 1 (add the body's first
    /// file line, less one, for a line in the file).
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
/// are left out. Lines count from 1 at the start of `body`.
pub fn chunks(body: &str, max_chars: usize) -> Vec<Chunk> {
    let max_chars = max_chars.max(80);
    let mut b = Builder {
        out: Vec::new(),
        heading: String::new(),
        cur: String::new(),
        cur_lines: Vec::new(),
        max_chars,
    };
    // The paragraph being read, and the line each of its lines came from.
    let mut para = String::new();
    let mut para_lines: Vec<usize> = Vec::new();
    // The open code fence: its character and how many of them opened it.
    let mut fence: Option<(char, usize)> = None;

    for (i, line) in body.lines().enumerate() {
        let n = i + 1;
        let trimmed = line.trim_start();
        if let Some((ch, len)) = fence {
            para.push_str(line);
            para.push('\n');
            para_lines.push(n);
            let closing = trimmed.trim_end();
            if closing.chars().count() >= len && closing.chars().all(|c| c == ch) {
                fence = None;
            }
            continue;
        }
        if let Some(ch) = ['`', '~'].into_iter().find(|c| trimmed.starts_with(*c)) {
            let len = trimmed.chars().take_while(|c| *c == ch).count();
            if len >= 3 {
                fence = Some((ch, len));
                para.push_str(line);
                para.push('\n');
                para_lines.push(n);
                continue;
            }
        }
        if let Some(h) = heading_text(line) {
            b.add(&mut para, &mut para_lines);
            b.flush();
            b.heading = h;
            continue;
        }
        if line.trim().is_empty() {
            b.add(&mut para, &mut para_lines);
            continue;
        }
        para.push_str(line);
        para.push('\n');
        para_lines.push(n);
    }
    b.add(&mut para, &mut para_lines);
    b.flush();
    b.out
}

struct Builder {
    out: Vec<Chunk>,
    heading: String,
    /// The chunk being built, and the body line of each of its lines.
    cur: String,
    cur_lines: Vec<usize>,
    max_chars: usize,
}

impl Builder {
    fn flush(&mut self) {
        let t = self.cur.trim();
        if !t.is_empty() {
            self.out.push(Chunk {
                ordinal: self.out.len(),
                heading: self.heading.clone(),
                text: t.to_owned(),
                line: self.cur_lines.first().copied().unwrap_or(1),
            });
        }
        self.cur.clear();
        self.cur_lines.clear();
    }

    /// Add the paragraph to the chunk, splitting what is too long.
    fn add(&mut self, para: &mut String, para_lines: &mut Vec<usize>) {
        let text = para.trim_end();
        if text.trim().is_empty() {
            para.clear();
            para_lines.clear();
            return;
        }
        let max = self.max_chars;
        if !self.cur.is_empty() && self.cur.chars().count() + text.chars().count() > max {
            self.flush();
        }
        if !self.cur.is_empty() {
            // The blank line between two paragraphs.
            let after = self.cur_lines.last().copied().unwrap_or(0) + 1;
            self.cur.push_str("\n\n");
            self.cur_lines.push(after);
        }
        self.cur.push_str(text);
        self.cur_lines
            .extend(para_lines.iter().take(text.matches('\n').count() + 1));
        para.clear();
        para_lines.clear();
        // A single paragraph far over the limit is cut at line ends, or
        // at `max_chars` when it has none.
        while self.cur.chars().count() > max * 2 {
            let limit = self
                .cur
                .char_indices()
                .nth(max)
                .map_or(self.cur.len(), |(i, _)| i);
            let cut = self.cur[..limit]
                .rfind('\n')
                .filter(|&i| i > 0)
                .unwrap_or(limit);
            let rest = self.cur[cut..].trim_start().to_owned();
            // The line the rest starts on: the newlines before it.
            let skipped = self.cur.len() - rest.len();
            let first = self.cur[..skipped].matches('\n').count();
            let rest_lines = self.cur_lines[first.min(self.cur_lines.len())..].to_vec();
            self.cur.truncate(cut);
            self.flush();
            self.cur = rest;
            self.cur_lines = rest_lines;
        }
    }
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

    #[test]
    fn lines_survive_splits() {
        // A paragraph cut mid-line stays on its line.
        let c = chunks(&"x".repeat(1000), 100);
        assert!(c.iter().all(|c| c.line == 1), "{c:?}");
        // Cut at line ends, each piece starts on its own line, whatever
        // blank lines came before.
        let body = format!("a\n\n\n\nb\n\n{}\nz", "y".repeat(300));
        let lines: Vec<usize> = chunks(&body, 80).iter().map(|c| c.line).collect();
        assert_eq!(lines.first(), Some(&1));
        assert!(lines[1..].iter().all(|l| *l == 7 || *l == 8), "{lines:?}");
        let long = (1..=40)
            .map(|i| format!("line {i} {}", "w".repeat(20)))
            .collect::<Vec<_>>();
        let c = chunks(&long.join("\n"), 100);
        for ch in &c {
            let first = ch.text.lines().next().unwrap();
            assert_eq!(long[ch.line - 1], first, "{ch:?}");
        }
    }

    #[test]
    fn fences_close_on_their_own_marker() {
        let c = chunks("````\n```\n# inside\n````\nafter", 1000);
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].heading, "");
        let c = chunks("```\n```rust\n# still code\n```\n# Real", 1000);
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(c[0].text.contains("# still code"));
    }
}
