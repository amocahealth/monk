//! What the editor does differently in a code file: Enter keeps and
//! grows the indent, brackets and quotes close themselves, Tab indents by
//! the language's unit, Ctrl+/ comments lines, and the selection grows
//! along the syntax tree. Every command works on every cursor.

use super::{Assoc, EditKind, Editor, Edits, Selection, Selections};
use crate::Change;
use crate::lang::Lang;

impl Editor {
    /// The language being edited.
    pub fn lang(&self) -> &'static Lang {
        self.syntax.lang()
    }

    /// Whether the text is a note (Markdown rules) rather than code.
    pub(super) fn is_note(&self) -> bool {
        self.lang().is_markdown()
    }

    /// Enter in code: the line's indent, one level more after an opening
    /// bracket (or Python's `:`), and the closing bracket pushed to a line
    /// of its own when the caret sits between a pair.
    pub(super) fn code_newline(&mut self, now_ms: u64) -> Edits {
        let lang = self.lang();
        let eol = self.buf.eol();
        let mut carets: Vec<usize> = Vec::new();
        let changes: Vec<Change> = self
            .sels
            .as_slice()
            .iter()
            .map(|s| {
                let line = self.buf.line_of(s.from());
                let start = self.buf.line_start(line);
                let before = self.buf.slice(start, s.from());
                let indent: String = before
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                let last = before.trim_end().chars().last();
                let opens = last.is_some_and(|c| {
                    lang.brackets.iter().any(|(o, _)| *o == c) || (c == ':' && lang.id == "python")
                });
                let next = self.buf.char_at(s.to());
                let closes = last
                    .zip(next)
                    .is_some_and(|(o, c)| lang.brackets.iter().any(|&(a, b)| a == o && b == c));
                // Spaces before the caret are not kept at the line's end.
                let from = start + before.trim_end_matches([' ', '\t']).len().max(indent.len());
                let from = from.min(s.from());
                let inner = if opens {
                    format!("{indent}{}", lang.indent)
                } else {
                    indent.clone()
                };
                let insert = if closes {
                    format!("{eol}{inner}{eol}{indent}")
                } else {
                    format!("{eol}{inner}")
                };
                carets.push(eol.len() + inner.len());
                Change::new(from, s.to(), insert)
            })
            .collect();
        let starts: Vec<usize> = changes.iter().map(|c| c.from).collect();
        let primary = self.sels.primary_index();
        self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
            let all = starts
                .iter()
                .zip(&carets)
                .map(|(&from, &k)| Selection::caret(cs.map_pos(from, Assoc::Before) + k))
                .collect();
            Selections::new(all, primary, buf)
        })
    }

    /// Typing one character in code: step over a closing character that
    /// is already there, close an opening one, or wrap a selection in a
    /// pair. `None` when it is plain typing.
    pub(super) fn code_char(&mut self, ch: char, now_ms: u64) -> Option<Edits> {
        let lang = self.lang();
        let sels = self.sels.as_slice().to_vec();
        let all_carets = sels.iter().all(Selection::is_empty);
        // Over the closing half of a pair the caret only moves.
        let closer = lang.auto_close.iter().any(|&(_, c)| c == ch);
        if closer && all_carets && sels.iter().all(|s| self.buf.char_at(s.head) == Some(ch)) {
            let len = ch.len_utf8();
            let moved = sels
                .iter()
                .map(|s| Selection::caret(s.head + len))
                .collect();
            self.set_selections(moved, self.sels.primary_index());
            return Some(Vec::new());
        }
        let &(open, close) = lang.auto_close.iter().find(|(o, _)| *o == ch)?;
        if !all_carets {
            // Wrap each selection, which stays selected inside the pair.
            let changes = sels
                .iter()
                .map(|s| {
                    let inner = self.buf.slice(s.from(), s.to());
                    Change::new(s.from(), s.to(), format!("{open}{inner}{close}"))
                })
                .collect::<Vec<_>>();
            let spans: Vec<(usize, usize)> = sels.iter().map(|s| (s.from(), s.to())).collect();
            let primary = self.sels.primary_index();
            return Some(self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
                let all = spans
                    .iter()
                    .map(|&(f, t)| {
                        let start = cs.map_pos(f, Assoc::Before) + open.len_utf8();
                        Selection::new(start, start + (t - f))
                    })
                    .collect();
                Selections::new(all, primary, buf)
            }));
        }
        // Close only where the pair would not join a word: before space,
        // the end of the line or another closing character, and (for a
        // quote) not after a letter, as in `don't`.
        let closes_here = |s: &Selection| {
            let next_ok = self.buf.char_at(s.head).is_none_or(|c| {
                c.is_whitespace()
                    || lang.auto_close.iter().any(|&(_, b)| b == c && b != open)
                    || ",;:".contains(c)
            });
            let prev_ok = open != close
                || self
                    .buf
                    .char_before(s.head)
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == close));
            next_ok && prev_ok
        };
        if !sels.iter().all(closes_here) {
            return None;
        }
        let changes = sels
            .iter()
            .map(|s| Change::new(s.head, s.head, format!("{open}{close}")))
            .collect::<Vec<_>>();
        let heads: Vec<usize> = sels.iter().map(|s| s.head).collect();
        let primary = self.sels.primary_index();
        Some(self.commit(changes, EditKind::Insert, now_ms, |cs, buf| {
            let all = heads
                .iter()
                .map(|&h| Selection::caret(cs.map_pos(h, Assoc::Before) + open.len_utf8()))
                .collect();
            Selections::new(all, primary, buf)
        }))
    }

    /// Backspace between an empty pair (`(|)`) deletes both halves.
    pub(super) fn code_backspace_pair(&mut self, now_ms: u64) -> Option<Edits> {
        let lang = self.lang();
        let sels = self.sels.as_slice().to_vec();
        let pairs: Option<Vec<Change>> = sels
            .iter()
            .map(|s| {
                if !s.is_empty() {
                    return None;
                }
                let (b, a) = (self.buf.char_before(s.head)?, self.buf.char_at(s.head)?);
                lang.auto_close
                    .iter()
                    .any(|&(o, c)| o == b && c == a)
                    .then(|| Change::new(s.head - b.len_utf8(), s.head + a.len_utf8(), ""))
            })
            .collect();
        let changes = pairs?;
        Some(self.edit_carets_after(changes, EditKind::Delete, now_ms))
    }

    /// Indent (or outdent) the cursors' lines by the language's unit.
    pub(super) fn code_indent(&mut self, more: bool, now_ms: u64) -> Edits {
        let unit = self.lang().indent;
        let width = if unit == "\t" { 4 } else { unit.len() };
        let mut changes = Vec::new();
        for (first, last) in self.line_runs() {
            for line in first..=last {
                let start = self.buf.line_start(line);
                let text = self.buf.line_text(line);
                if more {
                    if !text.trim().is_empty() {
                        changes.push(Change::new(start, start, unit));
                    }
                } else {
                    let n = if text.starts_with('\t') {
                        1
                    } else {
                        text.bytes().take(width).take_while(|b| *b == b' ').count()
                    };
                    if n > 0 {
                        changes.push(Change::new(start, start + n, ""));
                    }
                }
            }
        }
        let before = self.sels.clone();
        self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
            before.map(cs, buf)
        })
    }

    /// Tab in code: indent selected lines, else one unit at each caret.
    pub(super) fn code_tab(&mut self, now_ms: u64) -> Edits {
        let multi = self
            .sels
            .as_slice()
            .iter()
            .any(|s| !s.is_empty() && self.buf.line_of(s.from()) != self.buf.line_of(s.to()));
        if multi {
            self.code_indent(true, now_ms)
        } else {
            let unit = self.lang().indent.to_owned();
            self.insert(&unit, now_ms)
        }
    }

    /// Ctrl+/: comment the cursors' lines, or uncomment them when every
    /// non-blank one is commented. Languages with only block comments
    /// (HTML, CSS) wrap each line.
    pub(super) fn toggle_comment(&mut self, now_ms: u64) -> Edits {
        let lang = self.lang();
        let mut changes = Vec::new();
        for (first, last) in self.line_runs() {
            let lines: Vec<(usize, String)> = (first..=last)
                .map(|l| (self.buf.line_start(l), self.buf.line_text(l)))
                .filter(|(_, t)| !t.trim().is_empty())
                .collect();
            if lines.is_empty() {
                continue;
            }
            let indent_of = |t: &str| t.len() - t.trim_start().len();
            if let Some(token) = lang.line_comment {
                let commented = lines.iter().all(|(_, t)| t.trim_start().starts_with(token));
                if commented {
                    for (start, t) in &lines {
                        let at = start + indent_of(t);
                        let rest = &t[indent_of(t) + token.len()..];
                        let n = token.len() + usize::from(rest.starts_with(' '));
                        changes.push(Change::new(at, at + n, ""));
                    }
                } else {
                    let col = lines.iter().map(|(_, t)| indent_of(t)).min().unwrap_or(0);
                    for (start, _) in &lines {
                        changes.push(Change::new(start + col, start + col, format!("{token} ")));
                    }
                }
            } else if let Some((open, close)) = lang.block_comment {
                let commented = lines.iter().all(|(_, t)| {
                    let t = t.trim();
                    t.starts_with(open) && t.ends_with(close) && t.len() >= open.len() + close.len()
                });
                for (start, t) in &lines {
                    let ind = indent_of(t);
                    let body = t.trim_end();
                    if commented {
                        let inner = &body[ind + open.len()..body.len() - close.len()];
                        let inner = inner.strip_prefix(' ').unwrap_or(inner);
                        let inner = inner.strip_suffix(' ').unwrap_or(inner);
                        changes.push(Change::new(
                            start + ind,
                            start + body.len(),
                            inner.to_owned(),
                        ));
                    } else {
                        let inner = &body[ind..];
                        changes.push(Change::new(
                            start + ind,
                            start + body.len(),
                            format!("{open} {inner} {close}"),
                        ));
                    }
                }
            }
        }
        let before = self.sels.clone();
        self.commit(changes, EditKind::Other, now_ms, |cs, buf| {
            before.map(cs, buf)
        })
    }

    /// Shift+Alt+Right: each selection grows to the syntax node around it.
    pub(super) fn expand_selection(&mut self) {
        let Some(code) = self.syntax.code() else {
            return;
        };
        let before = self.sels.clone();
        let grown = self.sels.map_each(&self.buf, |s| {
            code.grow(s.from(), s.to())
                .map_or(s, |(a, b)| Selection::new(a, b))
        });
        if grown != before {
            self.grown.push(before);
            self.sels = grown;
            self.history.seal();
        }
    }

    /// Shift+Alt+Left: back to the selection before the last expand.
    pub(super) fn shrink_selection(&mut self) {
        if let Some(prev) = self.grown.pop() {
            self.sels = prev;
            self.history.seal();
        }
    }

    /// The caret to the bracket matching the one at (or just before) it.
    pub(super) fn match_bracket(&mut self) {
        let lang = self.lang();
        let moved = self.sels.map_each(&self.buf, |s| {
            let at = s.head;
            let found = [
                self.buf.char_at(at).map(|c| (at, c)),
                self.buf.char_before(at).map(|c| (at - c.len_utf8(), c)),
            ]
            .into_iter()
            .flatten()
            .find_map(|(pos, c)| self.partner(lang, pos, c));
            found.map_or(s, Selection::caret)
        });
        self.sels = moved;
        self.history.seal();
    }

    /// Where the bracket `c` at `pos` is matched, counting nesting.
    fn partner(&self, lang: &Lang, pos: usize, c: char) -> Option<usize> {
        if let Some(&(o, cl)) = lang.brackets.iter().find(|(o, _)| *o == c) {
            let mut depth = 0usize;
            let mut at = pos;
            while let Some(ch) = self.buf.char_at(at) {
                if ch == o {
                    depth += 1;
                } else if ch == cl {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                at += ch.len_utf8();
            }
            return None;
        }
        let &(o, cl) = lang.brackets.iter().find(|(_, cl)| *cl == c)?;
        let mut depth = 0usize;
        let mut at = pos + c.len_utf8();
        while let Some(ch) = self.buf.char_before(at) {
            at -= ch.len_utf8();
            if ch == cl {
                depth += 1;
            } else if ch == o {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
        }
        None
    }

    /// The caret to 1-based `line`, `column` (in characters; clamped).
    pub fn go_to_line(&mut self, line: usize, column: usize) {
        let n = line
            .saturating_sub(1)
            .min(self.buf.line_count().saturating_sub(1));
        let text = self.buf.line_text(n);
        let col: usize = text
            .chars()
            .take(column.saturating_sub(1))
            .map(char::len_utf8)
            .sum();
        self.set_selections(vec![Selection::caret(self.buf.line_start(n) + col)], 0);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Command;
    use super::*;
    use crate::lang;

    /// An editor over `text` in the language of `path`; `|` marks carets
    /// and `[`..`]` would clash with code, so selections use `«`..`»`.
    fn code(path: &str, marked: &str) -> Editor {
        let mut text = String::new();
        let mut sels = Vec::new();
        let mut anchor = None;
        for ch in marked.chars() {
            match ch {
                '|' => sels.push(Selection::caret(text.len())),
                '«' => anchor = Some(text.len()),
                '»' => sels.push(Selection::new(anchor.take().unwrap_or(0), text.len())),
                c => text.push(c),
            }
        }
        let mut e = Editor::with_lang(&text, lang::for_path(path));
        let n = sels.len().saturating_sub(1);
        e.set_selections(sels, n);
        e
    }

    /// The text with `|` at each caret (and `«`..`»` around selections).
    fn shown(e: &Editor) -> String {
        let mut text = e.text();
        let mut marks: Vec<(usize, &str)> = Vec::new();
        for s in e.selections().as_slice() {
            if s.is_empty() {
                marks.push((s.head, "|"));
            } else {
                marks.push((s.from(), "«"));
                marks.push((s.to(), "»"));
            }
        }
        marks.sort_by_key(|m| std::cmp::Reverse(m.0));
        for (at, m) in marks {
            text.insert_str(at, m);
        }
        text
    }

    fn run(e: &mut Editor, cmd: Command) {
        let _ = e.run(cmd, 0);
    }

    #[test]
    fn enter_keeps_and_grows_the_indent() {
        let mut e = code("a.rs", "fn f() {|}\n");
        run(&mut e, Command::Newline);
        assert_eq!(shown(&e), "fn f() {\n    |\n}\n");
        run(&mut e, Command::Insert("x;".into()));
        run(&mut e, Command::Newline);
        assert_eq!(shown(&e), "fn f() {\n    x;\n    |\n}\n");
        let mut py = code("a.py", "def f():|\n");
        run(&mut py, Command::Newline);
        assert_eq!(shown(&py), "def f():\n    |\n");
        let mut go = code("a.go", "func f() {|}\n");
        run(&mut go, Command::Newline);
        assert_eq!(shown(&go), "func f() {\n\t|\n}\n");
    }

    #[test]
    fn markdown_lists_still_continue() {
        let mut e = code("a.md", "- one|\n");
        run(&mut e, Command::Newline);
        assert_eq!(shown(&e), "- one\n- |\n");
    }

    #[test]
    fn pairs_close_step_over_and_wrap() {
        let mut e = code("a.rs", "f|\n");
        run(&mut e, Command::Insert("(".into()));
        assert_eq!(shown(&e), "f(|)\n");
        run(&mut e, Command::Insert(")".into()));
        assert_eq!(shown(&e), "f()|\n", "typed over");
        let mut e = code("a.ts", "«x» = 1\n");
        run(&mut e, Command::Insert("[".into()));
        assert_eq!(shown(&e), "[«x»] = 1\n", "wrapped");
        let mut e = code("a.py", "don|\n");
        run(&mut e, Command::Insert("'".into()));
        assert_eq!(shown(&e), "don'|\n", "no pair after a letter");
        let mut e = code("a.rs", "|word\n");
        run(&mut e, Command::Insert("(".into()));
        assert_eq!(shown(&e), "(|word\n", "no pair before a word");
        let mut e = code("a.rs", "f(|)\n");
        run(&mut e, Command::Backspace);
        assert_eq!(shown(&e), "f|\n", "both halves go");
    }

    #[test]
    fn pairs_work_on_every_cursor() {
        let mut e = code("a.js", "a|\nb|\n");
        run(&mut e, Command::Insert("\"".into()));
        // After a letter a quote does not pair.
        assert_eq!(shown(&e), "a\"|\nb\"|\n");
        let mut e = code("a.js", "a |\nb |\n");
        run(&mut e, Command::Insert("{".into()));
        assert_eq!(shown(&e), "a {|}\nb {|}\n");
    }

    #[test]
    fn comments_toggle_by_language() {
        let mut e = code("a.rs", "    «a();\n    b();»\n");
        run(&mut e, Command::ToggleComment);
        assert_eq!(e.text(), "    // a();\n    // b();\n");
        run(&mut e, Command::ToggleComment);
        assert_eq!(e.text(), "    a();\n    b();\n");
        let mut e = code("a.py", "x = 1|\n");
        run(&mut e, Command::ToggleComment);
        assert_eq!(e.text(), "# x = 1\n");
        let mut e = code("a.css", "a { }|\n");
        run(&mut e, Command::ToggleComment);
        assert_eq!(e.text(), "/* a { } */\n");
        run(&mut e, Command::ToggleComment);
        assert_eq!(e.text(), "a { }\n");
    }

    #[test]
    fn tab_indents_by_the_language_unit() {
        let mut e = code("a.ts", "«a\nb»\n");
        run(&mut e, Command::Tab);
        assert_eq!(e.text(), "  a\n  b\n");
        run(&mut e, Command::Outdent);
        assert_eq!(e.text(), "a\nb\n");
        let mut e = code("a.rs", "|x\n");
        run(&mut e, Command::Tab);
        assert_eq!(shown(&e), "    |x\n");
    }

    #[test]
    fn selection_grows_and_shrinks_along_the_tree() {
        let mut e = code("a.rs", "fn f() { g(|1 + 2); }\n");
        run(&mut e, Command::ExpandSelection);
        assert_eq!(shown(&e), "fn f() { g(«1» + 2); }\n");
        run(&mut e, Command::ExpandSelection);
        assert_eq!(shown(&e), "fn f() { g(«1 + 2»); }\n");
        run(&mut e, Command::ShrinkSelection);
        assert_eq!(shown(&e), "fn f() { g(«1» + 2); }\n");
    }

    #[test]
    fn brackets_match_with_nesting() {
        let mut e = code("a.rs", "|f(a(b), c)\n");
        e.go_to_line(1, 2);
        run(&mut e, Command::MatchBracket);
        assert_eq!(shown(&e), "f(a(b), c|)\n");
        run(&mut e, Command::MatchBracket);
        assert_eq!(shown(&e), "f|(a(b), c)\n");
    }

    #[test]
    fn go_to_line_clamps() {
        let mut e = code("a.rs", "a\nbcd\n");
        e.go_to_line(2, 3);
        assert_eq!(shown(&e), "a\nbc|d\n");
        e.go_to_line(99, 1);
        assert_eq!(e.selections().primary().head, e.buffer().len());
    }
}
