//! The syntax of a code file: one tree-sitter tree for the whole buffer,
//! edited in place before each change and parsed again incrementally
//! (only what the change touched is re-read), and coloured by the
//! grammar's highlights query over the range being drawn.

use tree_sitter::{InputEdit, Node, Parser, Point, QueryCursor, StreamingIterator, Tree};

use super::buffer::Buffer;
use super::change::ChangeSet;
use super::syntax::Run;
use crate::highlight::Class;
use crate::lang::Lang;

/// Files bigger than this are edited as plain text: a parse would stall
/// typing.
pub const MAX_PARSED: usize = 2 * 1024 * 1024;

/// Lines per drawing chunk.
pub const CHUNK_LINES: usize = 32;

/// A code file's syntax tree, kept in step with its buffer.
pub struct CodeSyntax {
    lang: &'static Lang,
    parser: Parser,
    tree: Option<Tree>,
}

impl std::fmt::Debug for CodeSyntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeSyntax")
            .field("lang", &self.lang.id)
            .finish()
    }
}

impl Clone for CodeSyntax {
    fn clone(&self) -> CodeSyntax {
        let mut parser = Parser::new();
        if let Some(g) = self.lang.grammar() {
            let _ = parser.set_language(&g.language);
        }
        CodeSyntax {
            lang: self.lang,
            parser,
            tree: self.tree.clone(),
        }
    }
}

/// Where `pos` is as a tree-sitter point: row, and byte column.
fn point(buf: &Buffer, pos: usize) -> Point {
    let row = buf.line_of(pos);
    Point::new(row, pos - buf.line_start(row))
}

/// The point after `text` inserted at `start`.
fn point_after(start: Point, text: &str) -> Point {
    match text.rfind('\n') {
        Some(nl) => Point::new(
            start.row + text.bytes().filter(|b| *b == b'\n').count(),
            text.len() - nl - 1,
        ),
        None => Point::new(start.row, start.column + text.len()),
    }
}

fn parse(parser: &mut Parser, buf: &Buffer, old: Option<&Tree>) -> Option<Tree> {
    let rope = buf.rope();
    let len = buf.len();
    let mut read = |byte: usize, _: Point| -> &[u8] {
        if byte >= len {
            return &[];
        }
        let (chunk, start, _, _) = rope.chunk_at_byte(byte);
        &chunk.as_bytes()[byte - start..]
    };
    parser.parse_with_options(&mut read, old, None)
}

impl CodeSyntax {
    /// The syntax of `buf` in `lang`: `None` when the language has no
    /// grammar or the file is too big to parse.
    pub fn new(lang: &'static Lang, buf: &Buffer) -> Option<CodeSyntax> {
        let grammar = lang.grammar()?;
        if buf.len() > MAX_PARSED {
            return None;
        }
        let mut parser = Parser::new();
        parser.set_language(&grammar.language).ok()?;
        let tree = parse(&mut parser, buf, None);
        Some(CodeSyntax { lang, parser, tree })
    }

    /// The language.
    pub fn lang(&self) -> &'static Lang {
        self.lang
    }

    /// The tree, if the parse succeeded.
    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// `cs` is about to be made to `before`: move the tree's nodes with
    /// it, so the next [`CodeSyntax::update`] re-reads only what changed.
    pub fn will_change(&mut self, before: &Buffer, cs: &ChangeSet) {
        let Some(tree) = self.tree.as_mut() else {
            return;
        };
        // Last change first: the text before each one is still `before`'s.
        for c in cs.changes().iter().rev() {
            let start_position = point(before, c.from);
            tree.edit(&InputEdit {
                start_byte: c.from,
                old_end_byte: c.to,
                new_end_byte: c.from + c.insert.len(),
                start_position,
                old_end_position: point(before, c.to),
                new_end_position: point_after(start_position, &c.insert),
            });
        }
    }

    /// Parse `buf` again, reusing the edited tree.
    pub fn update(&mut self, buf: &Buffer) {
        if buf.len() > MAX_PARSED {
            self.tree = None;
            return;
        }
        let old = self.tree.take();
        self.tree = parse(&mut self.parser, buf, old.as_ref());
    }

    /// The tree as an S-expression (for tests).
    #[cfg(test)]
    pub(crate) fn sexp(&self) -> String {
        self.tree
            .as_ref()
            .map(|t| t.root_node().to_sexp())
            .unwrap_or_default()
    }

    /// Classes over bytes `from..to`, as runs in order. As in
    /// tree-sitter's own highlighter, the innermost node wins, and of
    /// patterns that capture the same node, the first.
    pub fn runs(&self, buf: &Buffer, from: usize, to: usize) -> Vec<Run> {
        let to = to.min(buf.len());
        let (Some(tree), Some(grammar)) = (&self.tree, self.lang.grammar()) else {
            return Vec::new();
        };
        if from >= to {
            return Vec::new();
        }
        let rope = buf.rope();
        let text = |node: Node<'_>| {
            rope.byte_slice(node.byte_range())
                .chunks()
                .map(str::as_bytes)
        };
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(from..to);
        let mut found: Vec<(usize, usize, usize, Option<Class>)> = Vec::new();
        let mut matches = cursor.matches(&grammar.query, tree.root_node(), text);
        while let Some(m) = matches.next() {
            for cap in m.captures() {
                let r = cap.node.byte_range();
                let (a, b) = (r.start.max(from), r.end.min(to));
                if a < b {
                    found.push((a, b, m.pattern_index, grammar.classes[cap.index as usize]));
                }
            }
        }
        // Wide nodes first, so narrower ones paint over them; of equal
        // ranges the first pattern paints last.
        found.sort_by(|x, y| (y.1 - y.0).cmp(&(x.1 - x.0)).then(y.2.cmp(&x.2)));
        let mut classes: Vec<Option<Class>> = vec![None; to - from];
        for (a, b, _, class) in found {
            classes[a - from..b - from].fill(class);
        }
        let mut runs: Vec<Run> = Vec::new();
        for (i, class) in classes.into_iter().enumerate() {
            let Some(class) = class else { continue };
            let at = from + i;
            match runs.last_mut() {
                Some(r) if r.to == at && r.class == class => r.to = at + 1,
                _ => runs.push(Run {
                    from: at,
                    to: at + 1,
                    class,
                }),
            }
        }
        runs
    }

    /// The smallest node around bytes `from..to` that is bigger than
    /// that range: what "expand selection" selects next.
    pub fn grow(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let root = self.tree.as_ref()?.root_node();
        // A caret takes the token after it (or before it, at a line's end).
        let (a, b) = if from == to {
            let after = root.named_descendant_for_byte_range(from, from + 1);
            match after {
                Some(n) if n.start_byte() == from && n.end_byte() > from => {
                    (n.start_byte(), n.end_byte())
                }
                _ => (from.saturating_sub(1), from),
            }
        } else {
            (from, to)
        };
        let mut node = root.named_descendant_for_byte_range(a, b)?;
        if from == to
            && node.start_byte() <= from
            && node.end_byte() >= to
            && node.child_count() == 0
        {
            return Some((node.start_byte(), node.end_byte()));
        }
        while node.start_byte() == from && node.end_byte() == to {
            node = node.parent()?;
        }
        Some((node.start_byte(), node.end_byte()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Change;
    use crate::lang;

    fn classes(path: &str, text: &str) -> Vec<(String, Class)> {
        let buf = Buffer::new(text);
        let s = CodeSyntax::new(lang::for_path(path), &buf).unwrap();
        s.runs(&buf, 0, buf.len())
            .into_iter()
            .map(|r| (text[r.from..r.to].to_owned(), r.class))
            .collect()
    }

    fn has(path: &str, text: &str, part: &str, class: Class) -> bool {
        let got = classes(path, text);
        got.iter().any(|(t, c)| t == part && *c == class)
    }

    #[test]
    fn languages_colour_their_tokens() {
        let rs = "fn main() { let s = \"hi\"; // c\n}\n";
        assert!(has("a.rs", rs, "fn", Class::Keyword));
        assert!(has("a.rs", rs, "main", Class::Function));
        assert!(has("a.rs", rs, "\"hi\"", Class::String));
        assert!(has("a.rs", rs, "// c", Class::Comment));
        assert!(has(
            "a.py",
            "def f():\n    return 1\n",
            "def",
            Class::Keyword
        ));
        assert!(has(
            "a.ts",
            "const x: number = 1;\n",
            "const",
            Class::Keyword
        ));
        assert!(has(
            "a.tsx",
            "const a = <div id=\"x\" />;\n",
            "div",
            Class::Element
        ));
        assert!(has("a.json", "{\"k\": true}\n", "\"k\"", Class::Property));
        // TOML's query colours every bare key as a type.
        assert!(has(
            "a.toml",
            "[package]\nname = \"x\"\n",
            "name",
            Class::Type
        ));
        assert!(has("a.go", "package main\n", "package", Class::Keyword));
        assert!(has(
            "a.css",
            "a { color: red; }\n",
            "color",
            Class::Property
        ));
        assert!(has(
            "a.html",
            "<p class=\"x\">t</p>\n",
            "class",
            Class::Attribute
        ));
    }

    #[test]
    fn a_range_is_coloured_alone() {
        let text = "fn a() {}\nfn b() {}\n";
        let buf = Buffer::new(text);
        let s = CodeSyntax::new(lang::for_path("x.rs"), &buf).unwrap();
        let runs = s.runs(&buf, 10, buf.len());
        assert!(runs.iter().all(|r| r.from >= 10));
        assert!(runs.iter().any(|r| &text[r.from..r.to] == "b"));
    }

    #[test]
    fn expanding_the_selection_climbs_the_tree() {
        let text = "fn f() { g(1 + 2); }\n";
        let buf = Buffer::new(text);
        let s = CodeSyntax::new(lang::for_path("x.rs"), &buf).unwrap();
        let one = text.find('1').unwrap();
        let (a, b) = s.grow(one, one + 1).unwrap();
        assert_eq!(&text[a..b], "1 + 2");
        let (a, b) = s.grow(a, b).unwrap();
        assert_eq!(&text[a..b], "(1 + 2)");
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(200))]

        /// Editing the tree and parsing again gives the tree a fresh parse
        /// gives. Edits keep the code valid (whole statements and lines,
        /// digits in numbers): with syntax errors tree-sitter may recover
        /// differently after an edit than in a fresh parse.
        #[test]
        fn incremental_parses_match_fresh_ones(
            edits in proptest::collection::vec(
                (0usize..40, proptest::sample::select(vec![
                    "    let y = 2;\n", "    // é c\n", "    f(1, \"s\");\n", "    fn g() {}\n",
                    "    /* b */\n", "7", "DELETE",
                ])),
                1..16,
            ),
        ) {
            let start = "fn main() {\n    let x = 1; // one\n    println!(\"{x}\");\n}\n";
            let lang = lang::for_path("x.rs");
            let mut buf = Buffer::new(start);
            let mut s = CodeSyntax::new(lang, &buf).unwrap();
            for (pick, what) in edits {
                // Lines inside the body: 1 ..= last - 1.
                let body = buf.line_count().saturating_sub(3).max(1);
                let line = 1 + pick % body;
                let change = match what {
                    "DELETE" if body > 1 => Change::new(buf.line_start(line), buf.line_start(line + 1), ""),
                    "DELETE" => continue,
                    "7" => {
                        let text = buf.line_text(line);
                        let Some(d) = text.find(|c: char| c.is_ascii_digit()) else { continue };
                        let at = buf.line_start(line) + d;
                        Change::new(at, at, "7")
                    }
                    stmt => Change::new(buf.line_start(line), buf.line_start(line), stmt),
                };
                let cs = ChangeSet::new(vec![change]);
                s.will_change(&buf, &cs);
                buf.apply(&cs);
                s.update(&buf);
            }
            let fresh = CodeSyntax::new(lang, &buf).unwrap();
            proptest::prop_assert!(!fresh.tree().unwrap().root_node().has_error(), "{}", buf.to_string());
            proptest::prop_assert_eq!(s.sexp(), fresh.sexp());
            proptest::prop_assert_eq!(
                s.runs(&buf, 0, buf.len()),
                fresh.runs(&buf, 0, buf.len())
            );
        }
    }

    #[test]
    fn several_changes_at_once_edit_the_tree_right() {
        let start = "fn a() {}\nfn b() {}\nfn c() {}\n";
        let lang = lang::for_path("x.rs");
        let mut buf = Buffer::new(start);
        let mut s = CodeSyntax::new(lang, &buf).unwrap();
        let cs = ChangeSet::new(vec![
            Change::new(3, 4, "alpha"),
            Change::new(13, 14, "beta\n"),
            Change::new(23, 24, "gamma"),
        ]);
        s.will_change(&buf, &cs);
        buf.apply(&cs);
        s.update(&buf);
        assert_eq!(s.sexp(), CodeSyntax::new(lang, &buf).unwrap().sexp());
    }
}
