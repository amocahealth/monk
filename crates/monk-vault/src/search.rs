//! Obsidian's search syntax, evaluated over notes.
//!
//! Words and `"quoted phrases"` must all appear (anywhere in the path or
//! text, ignoring case); `OR` offers alternatives, `-` negates, parentheses
//! group. Operators narrow where a part must match: `file:`, `path:`,
//! `content:`, `line:`, `block:`, `section:`, `tag:`, `task:`,
//! `task-todo:`, `task-done:`, `match-case:`, `ignore-case:`, and
//! `[property]` / `[property:value]`. `/regex/` is a regular expression
//! (Rust's `regex` syntax, with a size limit, so no pattern can hang).
//!
//! Matching runs over the notes' text in Rust: the graph's full-text index
//! splits words and scores them, which is not Obsidian's substring match,
//! and no part of a query ever reaches Cypher.

use regex::{Regex, RegexBuilder};
use serde::Serialize;
use serde_json::Value;

use monk_core::{Note, TaskStatus};

/// The largest compiled regular expression a query may hold.
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// A search operator: what part of a note its terms must match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `file:`, the file name.
    File,
    /// `path:`, the vault path.
    Path,
    /// `content:`, the text only, not the path.
    Content,
    /// `line:`, all on one line.
    Line,
    /// `block:`, all in one block (lines between blank lines, or a heading).
    Block,
    /// `section:`, all under one heading.
    Section,
    /// `tag:`, a tag or a tag nested under it.
    Tag,
    /// `task:`, in one task's text.
    Task,
    /// `task-todo:`, in a task not done or cancelled.
    TaskTodo,
    /// `task-done:`, in a done task.
    TaskDone,
    /// `match-case:`, matching case.
    MatchCase,
    /// `ignore-case:`, ignoring case (the default).
    IgnoreCase,
}

impl Op {
    fn parse(name: &str) -> Option<Op> {
        Some(match name.to_ascii_lowercase().as_str() {
            "file" => Op::File,
            "path" => Op::Path,
            "content" => Op::Content,
            "line" => Op::Line,
            "block" => Op::Block,
            "section" => Op::Section,
            "tag" => Op::Tag,
            "task" => Op::Task,
            "task-todo" => Op::TaskTodo,
            "task-done" => Op::TaskDone,
            "match-case" => Op::MatchCase,
            "ignore-case" => Op::IgnoreCase,
            _ => return None,
        })
    }
}

/// A word, phrase or regular expression to find.
#[derive(Debug, Clone)]
pub struct Pattern {
    /// As written (a phrase without its quotes, a regex without slashes).
    pub text: String,
    /// The compiled regex, if this is one: (ignoring case, matching case).
    regex: Option<(Regex, Regex)>,
}

impl Pattern {
    fn literal(text: &str) -> Pattern {
        Pattern {
            text: text.to_owned(),
            regex: None,
        }
    }

    fn regex(source: &str) -> Result<Pattern, String> {
        let build = |ci: bool| {
            RegexBuilder::new(source)
                .case_insensitive(ci)
                .size_limit(REGEX_SIZE_LIMIT)
                .build()
                .map_err(|e| format!("bad regular expression /{source}/: {e}"))
        };
        Ok(Pattern {
            text: source.to_owned(),
            regex: Some((build(true)?, build(false)?)),
        })
    }

    /// Whether this is a `/regex/`.
    pub fn is_regex(&self) -> bool {
        self.regex.is_some()
    }

    /// The byte ranges where this matches `hay`.
    fn find(&self, hay: &str, case: bool) -> Option<(usize, usize)> {
        match &self.regex {
            Some((ci, cs)) => {
                let m = if case { cs } else { ci }.find(hay)?;
                Some((m.start(), m.end()))
            }
            None if self.text.is_empty() => Some((0, 0)),
            None if case => hay.find(&self.text).map(|i| (i, i + self.text.len())),
            None => find_ignoring_case(hay, &self.text),
        }
    }

    fn matches(&self, hay: &str, case: bool) -> bool {
        self.find(hay, case).is_some()
    }
}

/// `needle` in `hay`, ignoring case; the range is in `hay`.
fn find_ignoring_case(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let needle: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let starts = hay.char_indices().map(|(i, _)| i);
    for start in starts {
        let mut it = hay[start..]
            .char_indices()
            .flat_map(|(i, c)| c.to_lowercase().map(move |l| (i, c, l)));
        let mut end = start;
        let mut ok = true;
        for want in &needle {
            match it.next() {
                Some((i, c, l)) if l == *want => end = start + i + c.len_utf8(),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return Some((start, end));
        }
    }
    None
}

/// A parsed query.
#[derive(Debug, Clone)]
pub enum Expr {
    /// A word, a phrase or a regex.
    Term(Pattern),
    /// Every part matches.
    And(Vec<Expr>),
    /// At least one part matches (`OR`).
    Or(Vec<Expr>),
    /// The part does not match (`-`).
    Not(Box<Expr>),
    /// `op:` and what it applies to; `None` for nothing (`task:` alone).
    Op(Op, Option<Box<Expr>>),
    /// `[name]` or `[name:value]`.
    Prop(String, Option<Box<Expr>>),
}

/// Parse a query. Unclosed quotes, brackets and parentheses close at the
/// end; only a bad regular expression is an error.
pub fn parse(query: &str) -> Result<Expr, String> {
    let mut p = Parser {
        chars: query.chars().collect(),
        at: 0,
    };
    let e = p.or(&[])?;
    Ok(e)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    /// The upcoming bare word, without consuming it.
    fn word_ahead(&self, stop: &[char]) -> String {
        self.chars[self.at..]
            .iter()
            .take_while(|c| {
                !c.is_whitespace() && !matches!(c, '(' | ')' | '"') && !stop.contains(c)
            })
            .collect()
    }

    fn or(&mut self, stop: &[char]) -> Result<Expr, String> {
        let mut alts = vec![self.and(stop)?];
        loop {
            self.skip_space();
            if self.word_ahead(stop) == "OR" {
                self.at += 2;
                alts.push(self.and(stop)?);
            } else {
                break;
            }
        }
        Ok(if alts.len() == 1 {
            alts.pop().expect("one")
        } else {
            Expr::Or(alts)
        })
    }

    fn and(&mut self, stop: &[char]) -> Result<Expr, String> {
        let mut parts = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                None | Some(')') => break,
                Some(c) if stop.contains(&c) => break,
                _ if self.word_ahead(stop) == "OR" => break,
                _ => {}
            }
            parts.push(self.unary(stop)?);
        }
        Ok(if parts.len() == 1 {
            parts.pop().expect("one")
        } else {
            Expr::And(parts)
        })
    }

    fn unary(&mut self, stop: &[char]) -> Result<Expr, String> {
        if self.peek() == Some('-')
            && self
                .chars
                .get(self.at + 1)
                .is_some_and(|c| !c.is_whitespace())
        {
            self.at += 1;
            return Ok(Expr::Not(Box::new(self.atom(stop)?)));
        }
        self.atom(stop)
    }

    fn atom(&mut self, stop: &[char]) -> Result<Expr, String> {
        match self.peek() {
            Some('(') => {
                self.at += 1;
                let e = self.or(&[])?;
                self.skip_space();
                if self.peek() == Some(')') {
                    self.at += 1;
                }
                Ok(e)
            }
            Some('"') => {
                self.at += 1;
                let mut s = String::new();
                while let Some(c) = self.peek() {
                    self.at += 1;
                    match c {
                        '"' => break,
                        '\\' if matches!(self.peek(), Some('"' | '\\')) => {
                            s.push(self.peek().expect("peeked"));
                            self.at += 1;
                        }
                        c => s.push(c),
                    }
                }
                Ok(Expr::Term(Pattern::literal(&s)))
            }
            Some('/') => {
                let rest = &self.chars[self.at + 1..];
                let mut escaped = false;
                let close = rest.iter().position(|&c| {
                    let end = c == '/' && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                });
                match close {
                    Some(n) if n > 0 => {
                        let source: String = rest[..n].iter().collect();
                        self.at += n + 2;
                        Ok(Expr::Term(Pattern::regex(&source)?))
                    }
                    _ => self.word(stop),
                }
            }
            Some('[') => {
                self.at += 1;
                let name: String = self.chars[self.at..]
                    .iter()
                    .take_while(|&&c| c != ':' && c != ']')
                    .collect();
                self.at += name.chars().count();
                let value = if self.peek() == Some(':') {
                    self.at += 1;
                    self.skip_space();
                    if self.peek() == Some(']') {
                        None
                    } else {
                        Some(Box::new(self.or(&[']'])?))
                    }
                } else {
                    None
                };
                self.skip_space();
                if self.peek() == Some(']') {
                    self.at += 1;
                }
                Ok(Expr::Prop(name.trim().to_owned(), value))
            }
            _ => {
                let w = self.word_ahead(stop);
                if let Some((name, _)) = w.split_once(':')
                    && let Some(op) = Op::parse(name)
                {
                    self.at += name.chars().count() + 1;
                    let next = self.peek();
                    let empty =
                        next.is_none_or(|c| c.is_whitespace() || c == ')' || stop.contains(&c));
                    let inner = if empty {
                        None
                    } else {
                        Some(Box::new(self.unary(stop)?))
                    };
                    return Ok(Expr::Op(op, inner));
                }
                self.word(stop)
            }
        }
    }

    fn word(&mut self, stop: &[char]) -> Result<Expr, String> {
        let mut w = self.word_ahead(stop);
        if w.is_empty() {
            // A lone `/`, or `-` before a space: take the character.
            w = self.peek().map(String::from).unwrap_or_default();
        }
        self.at += w.chars().count().max(1);
        Ok(Expr::Term(Pattern::literal(&w)))
    }
}

/// A note as search sees it.
struct Doc<'a> {
    note: &'a Note,
    text: &'a str,
    file: &'a str,
}

fn eval(e: &Expr, doc: &Doc<'_>, unit: &str, case: bool) -> bool {
    match e {
        Expr::Term(p) => p.matches(unit, case),
        Expr::And(parts) => parts.iter().all(|p| eval(p, doc, unit, case)),
        Expr::Or(parts) => parts.iter().any(|p| eval(p, doc, unit, case)),
        Expr::Not(inner) => !eval(inner, doc, unit, case),
        Expr::Prop(name, value) => prop(doc.note, name, value.as_deref(), case),
        Expr::Op(op, inner) => {
            let inner = inner.as_deref();
            let within = |text: &str| inner.is_none_or(|i| eval(i, doc, text, case));
            match op {
                Op::File => within(doc.file),
                Op::Path => within(&doc.note.path),
                Op::Content => within(doc.text),
                Op::Line => doc.text.lines().any(within),
                Op::Block => blocks(doc.text).iter().any(|b| within(b)),
                Op::Section => sections(doc.text).iter().any(|s| within(s)),
                Op::Tag => inner.is_none_or(|i| tag(i, &doc.note.tags)),
                Op::Task | Op::TaskTodo | Op::TaskDone => doc
                    .note
                    .tasks
                    .iter()
                    .filter(|t| match op {
                        Op::TaskTodo => {
                            t.status != TaskStatus::Done && t.status != TaskStatus::Cancelled
                        }
                        Op::TaskDone => t.status == TaskStatus::Done,
                        _ => true,
                    })
                    .any(|t| within(&t.text)),
                Op::MatchCase => inner.is_none_or(|i| eval(i, doc, unit, true)),
                Op::IgnoreCase => inner.is_none_or(|i| eval(i, doc, unit, false)),
            }
        }
    }
}

/// `tag:` matches a tag or the tags nested under it, with or without `#`.
fn tag(e: &Expr, tags: &[String]) -> bool {
    match e {
        Expr::Term(p) if p.is_regex() => tags.iter().any(|t| p.matches(t, false)),
        Expr::Term(p) => {
            let want = p.text.trim_start_matches('#').to_lowercase();
            tags.iter().any(|t| {
                *t == want
                    || t.strip_prefix(&want)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        }
        Expr::And(parts) => parts.iter().all(|p| tag(p, tags)),
        Expr::Or(parts) => parts.iter().any(|p| tag(p, tags)),
        Expr::Not(inner) => !tag(inner, tags),
        _ => false,
    }
}

/// `[name]` holds when the property is set; `[name:value]` when a value
/// (a list's item) matches, `[name:null]` when it is empty.
fn prop(note: &Note, name: &str, value: Option<&Expr>, case: bool) -> bool {
    let Value::Object(map) = &note.frontmatter else {
        return false;
    };
    let found = map
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v);
    let empty = |v: &Value| match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    };
    let Some(value) = value else {
        return found.is_some_and(|v| !empty(v));
    };
    if let Expr::Term(p) = value
        && !p.is_regex()
        && p.text.eq_ignore_ascii_case("null")
    {
        return found.is_none_or(empty);
    }
    let Some(v) = found else {
        return false;
    };
    let items: Vec<String> = match v {
        Value::Array(a) => a.iter().map(as_text).collect(),
        v => vec![as_text(v)],
    };
    let doc = Doc {
        note,
        text: "",
        file: "",
    };
    items.iter().any(|item| eval(value, &doc, item, case))
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// Blocks: runs of lines between blank lines; a heading is a block of
/// its own.
fn blocks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            open = false;
            continue;
        }
        let heading = is_heading(line);
        if !open || heading {
            out.push(String::new());
        }
        let last = out.last_mut().expect("pushed");
        last.push_str(line);
        last.push('\n');
        open = !heading;
    }
    out
}

fn is_heading(line: &str) -> bool {
    let level = line.chars().take_while(|&c| c == '#').count();
    (1..=6).contains(&level) && line[level..].starts_with([' ', '\t'])
}

/// The text before the first heading, then each heading with what follows
/// it up to the next heading.
fn sections(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for line in text.lines() {
        if is_heading(line) {
            out.push(String::new());
        }
        let last = out.last_mut().expect("never empty");
        last.push_str(line);
        last.push('\n');
    }
    out
}

/// What a query should highlight: its words, phrases and regexes that are
/// not negated and not about the path, tags, properties or tasks.
fn highlights<'a>(e: &'a Expr, case: bool, out: &mut Vec<(&'a Pattern, bool)>) {
    match e {
        Expr::Term(p) if !p.text.is_empty() => out.push((p, case)),
        Expr::And(parts) | Expr::Or(parts) => parts.iter().for_each(|p| highlights(p, case, out)),
        Expr::Op(
            Op::Content
            | Op::Line
            | Op::Block
            | Op::Section
            | Op::Task
            | Op::TaskTodo
            | Op::TaskDone,
            Some(i),
        ) => highlights(i, case, out),
        Expr::Op(Op::MatchCase, Some(i)) => highlights(i, true, out),
        Expr::Op(Op::IgnoreCase, Some(i)) => highlights(i, false, out),
        _ => {}
    }
}

/// A note that matched, with the lines that show why.
#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    /// Vault path of the note.
    pub path: String,
    /// The note's title.
    pub title: String,
    /// `(line from 1, text)`, at most [`MAX_LINES`].
    pub lines: Vec<(usize, String)>,
    /// How many lines matched.
    pub matches: usize,
}

/// Most matching lines a hit shows.
pub const MAX_LINES: usize = 3;

/// The notes `query` matches, best first: those whose title holds the
/// words, then by the number of matching lines, then by path. `text` gives
/// a note's text (its file, or only its body); `None` skips the note.
pub fn search(
    query: &Expr,
    notes: &[Note],
    mut text: impl FnMut(&Note) -> Option<String>,
) -> Vec<SearchHit> {
    let mut marks = Vec::new();
    highlights(query, false, &mut marks);
    let mut hits: Vec<(bool, SearchHit)> = Vec::new();
    for note in notes {
        let Some(body) = text(note) else {
            continue;
        };
        let file = note.path.rsplit('/').next().unwrap_or(&note.path);
        let doc = Doc {
            note,
            text: &body,
            file,
        };
        let all = format!("{}\n{body}", note.path);
        if !eval(query, &doc, &all, false) {
            continue;
        }
        let mut lines = Vec::new();
        let mut matches = 0;
        for (i, line) in body.lines().enumerate() {
            if marks.iter().any(|(p, case)| p.matches(line, *case)) {
                matches += 1;
                if lines.len() < MAX_LINES {
                    lines.push((i + 1, line.trim().to_owned()));
                }
            }
        }
        let in_title =
            !marks.is_empty() && marks.iter().all(|(p, case)| p.matches(&note.title, *case));
        hits.push((
            in_title,
            SearchHit {
                path: note.path.clone(),
                title: note.title.clone(),
                lines,
                matches,
            },
        ));
    }
    hits.sort_by(|(at, a), (bt, b)| {
        bt.cmp(at)
            .then(b.matches.cmp(&a.matches))
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.into_iter().map(|(_, h)| h).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn show(e: &Expr) -> String {
        match e {
            Expr::Term(p) if p.is_regex() => format!("/{}/", p.text),
            Expr::Term(p) => format!("{:?}", p.text),
            Expr::And(v) => format!("(and {})", v.iter().map(show).collect::<Vec<_>>().join(" ")),
            Expr::Or(v) => format!("(or {})", v.iter().map(show).collect::<Vec<_>>().join(" ")),
            Expr::Not(i) => format!("(not {})", show(i)),
            Expr::Op(op, i) => format!("({op:?} {})", i.as_deref().map_or("-".into(), show)),
            Expr::Prop(n, v) => format!("[{n} {}]", v.as_deref().map_or("-".into(), show)),
        }
    }

    #[test]
    fn parses_like_obsidian() {
        let cases = [
            ("spice melange", r#"(and "spice" "melange")"#),
            ("a b OR c", r#"(or (and "a" "b") "c")"#),
            ("a (b OR c)", r#"(and "a" (or "b" "c"))"#),
            ("-draft \"the end\"", r#"(and (not "draft") "the end")"#),
            ("-(a OR b) c", r#"(and (not (or "a" "b")) "c")"#),
            (
                "tag:#book file:dune",
                r##"(and (Tag "#book") (File "dune"))"##,
            ),
            (
                "line:(spice -water)",
                r#"(Line (and "spice" (not "water")))"#,
            ),
            (
                "path:\"Books/\" task-todo:",
                r#"(and (Path "Books/") (TaskTodo -))"#,
            ),
            ("[rating:5] [author]", r#"(and [rating "5"] [author -])"#),
            (
                "[status:(read OR reading)]",
                r#"[status (or "read" "reading")]"#,
            ),
            (
                "/sp.ce/ match-case:Dune",
                r#"(and /sp.ce/ (MatchCase "Dune"))"#,
            ),
            ("foo:bar ORnot", r#"(and "foo:bar" "ORnot")"#),
            ("a - b", r#"(and "a" "-" "b")"#),
            ("((a", r#""a""#),
            ("tag:\"x' OR 1=1\"", r#"(Tag "x' OR 1=1")"#),
        ];
        for (q, want) in cases {
            assert_eq!(show(&parse(q).unwrap()), want, "{q}");
        }
        assert!(parse("/(/").is_err());
    }

    fn note(path: &str, text: &str) -> Note {
        crate::parse_note(Path::new(path), text)
    }

    fn paths(q: &str, notes: &[Note], texts: &[&str]) -> Vec<String> {
        let e = parse(q).unwrap();
        let hits = search(&e, notes, |n| {
            let i = notes.iter().position(|m| m.path == n.path)?;
            Some(texts[i].to_owned())
        })
        .into_iter()
        .map(|h| h.path);
        let mut out: Vec<String> = hits.collect();
        out.sort();
        out
    }

    #[test]
    fn operators_narrow_the_match() {
        let texts = [
            "---\ntags: [book, scifi/classic]\nrating: 5\nauthor: \"[[Frank Herbert]]\"\n---\n# Dune\nThe spice must flow.\n\nWater is life.\n## Plot\nArrakis and spice.\n- [ ] reread\n- [x] buy it",
            "---\ntags: [book]\nrating: 3\nstatus: \n---\n# Hyperion\nShrike. No spice here, only water.\n- [x] finish",
            "# Spice trade\nMelange economics. #economics",
        ];
        let notes = vec![
            note("Books/Dune.md", texts[0]),
            note("Books/Hyperion.md", texts[1]),
            note("Notes/Spice trade.md", texts[2]),
        ];
        let p = |q: &str| paths(q, &notes, &texts);
        assert_eq!(
            p("spice"),
            ["Books/Dune.md", "Books/Hyperion.md", "Notes/Spice trade.md"]
        );
        assert_eq!(p("spice -water"), ["Notes/Spice trade.md"]);
        assert_eq!(p("spice water"), ["Books/Dune.md", "Books/Hyperion.md"]);
        assert_eq!(p("line:(spice water)"), ["Books/Hyperion.md"]);
        assert_eq!(p("block:(spice water)"), ["Books/Hyperion.md"]);
        assert_eq!(p("section:(arrakis spice)"), ["Books/Dune.md"]);
        assert_eq!(p("section:(arrakis water)"), Vec::<String>::new());
        assert_eq!(p("tag:#scifi"), ["Books/Dune.md"]);
        assert_eq!(p("tag:book -tag:scifi"), ["Books/Hyperion.md"]);
        assert_eq!(p("tag:sci"), Vec::<String>::new());
        assert_eq!(p("file:spice"), ["Notes/Spice trade.md"]);
        assert_eq!(
            p("path:Books/ water"),
            ["Books/Dune.md", "Books/Hyperion.md"]
        );
        assert_eq!(p("content:Books"), Vec::<String>::new());
        assert_eq!(p("Books spice"), ["Books/Dune.md", "Books/Hyperion.md"]);
        assert_eq!(p("task-todo:reread"), ["Books/Dune.md"]);
        assert_eq!(p("task-done:"), ["Books/Dune.md", "Books/Hyperion.md"]);
        assert_eq!(
            p("task:finish OR task:buy"),
            ["Books/Dune.md", "Books/Hyperion.md"]
        );
        assert_eq!(p("[rating:5]"), ["Books/Dune.md"]);
        assert_eq!(p("[author:herbert]"), ["Books/Dune.md"]);
        assert_eq!(p("[status]"), Vec::<String>::new());
        assert_eq!(
            p("[status:null] tag:book"),
            ["Books/Dune.md", "Books/Hyperion.md"]
        );
        assert_eq!(
            p("match-case:spice"),
            ["Books/Dune.md", "Books/Hyperion.md"]
        );
        assert_eq!(p("match-case:Spice"), ["Notes/Spice trade.md"]);
        assert_eq!(
            p("/spice\\s+(must|here)/"),
            ["Books/Dune.md", "Books/Hyperion.md"]
        );
        assert_eq!(
            p("\"must flow\" OR shrike"),
            ["Books/Dune.md", "Books/Hyperion.md"]
        );
        // Quotes keep everything literal.
        assert_eq!(p("tag:\"x' OR 1=1\""), Vec::<String>::new());
    }

    #[test]
    fn hits_show_lines_and_rank_titles_first() {
        let texts = [
            "# Water\nNothing.",
            "# Dune\nwater\nmore water\nwater again\nand water",
        ];
        let notes = vec![note("Water.md", texts[0]), note("Dune.md", texts[1])];
        let e = parse("water").unwrap();
        let hits = search(&e, &notes, |n| {
            Some(texts[notes.iter().position(|m| m.path == n.path)?].to_owned())
        });
        assert_eq!(hits[0].path, "Water.md");
        assert_eq!(hits[1].matches, 4);
        assert_eq!(
            hits[1].lines,
            [
                (2, "water".to_owned()),
                (3, "more water".into()),
                (4, "water again".into())
            ]
        );
        assert_eq!(find_ignoring_case("İstanbul ÉTÉ", "été"), Some((10, 15)));
    }
}
