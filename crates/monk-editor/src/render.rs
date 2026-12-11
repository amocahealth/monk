//! Live preview: a block as a small tree the UI draws. Text stays text: the
//! UI puts every string into text nodes, never into markup.
//!
//! On top of CommonMark (tables, footnotes, strikethrough, tasks, math) this
//! knows Obsidian's `[[wikilinks]]`, `![[embeds]]`, `#tags`, `==highlights==`
//! and `> [!callout]`s.

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd};

use crate::blocks::{Block, options};
use crate::link::{LinkRef, split_link};

/// A block-level element.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A heading.
    Heading {
        /// 1 to 6.
        level: u8,
        /// The heading's text.
        content: Vec<Inline>,
    },
    /// A paragraph.
    Paragraph(Vec<Inline>),
    /// A bulleted or numbered list.
    List {
        /// The first number of a numbered list; `None` for bullets.
        start: Option<u64>,
        /// The list's items.
        items: Vec<Item>,
    },
    /// A block quote, or a callout.
    Quote {
        /// Set when the quote is a `> [!kind]` callout.
        callout: Option<Callout>,
        /// The quote's body (for a callout, without its title line).
        children: Vec<Node>,
    },
    /// A code block.
    Code {
        /// The fence's info string, trimmed; `None` when empty or indented.
        lang: Option<String>,
        /// The code, as written.
        code: String,
    },
    /// A GFM table.
    Table {
        /// The header cells.
        head: Vec<Vec<Inline>>,
        /// The body rows, each a list of cells.
        rows: Vec<Vec<Vec<Inline>>>,
    },
    /// A footnote definition.
    Footnote {
        /// `1` in `[^1]: ...`.
        label: String,
        /// The footnote's text.
        children: Vec<Node>,
    },
    /// A horizontal rule.
    Rule,
    /// HTML blocks, shown as their source.
    Raw(String),
}

/// One list item.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    /// The checkbox, when the item is a task.
    pub task: Option<Task>,
    /// The item's content, nested lists included.
    pub children: Vec<Node>,
}

/// A `- [ ]` box. `bracket` is the byte offset of its `[` in the note, for
/// [`crate::blocks::toggle_task`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    /// `[x]` rather than `[ ]`.
    pub checked: bool,
    /// Offset of the `[`.
    pub bracket: usize,
}

/// `> [!kind]± title`.
#[derive(Debug, Clone, PartialEq)]
pub struct Callout {
    /// Lower-cased: `note`, `warning`, `tip`, ...
    pub kind: String,
    /// The text after the marker on the first line; empty when none.
    pub title: Vec<Inline>,
    /// `Some(true)` for `-` (folded), `Some(false)` for `+`.
    pub folded: Option<bool>,
}

/// Inline content of a block.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// Plain text.
    Text(String),
    /// `` `code` ``.
    Code(String),
    /// `$tex$` or `$$tex$$`.
    Math {
        /// The TeX source.
        tex: String,
        /// `$$`: shown as a block.
        display: bool,
    },
    /// `*emphasis*`.
    Emphasis(Vec<Inline>),
    /// `**strong**`.
    Strong(Vec<Inline>),
    /// `~~strikethrough~~`.
    Strike(Vec<Inline>),
    /// `==highlight==`, its text.
    Highlight(String),
    /// `#tag`, without the `#`.
    Tag(String),
    /// `[[link]]` or `![[embed]]`.
    WikiLink {
        /// The link's parts.
        link: LinkRef,
        /// `![[...]]`.
        embed: bool,
    },
    /// `[content](url)`.
    Link {
        /// The destination, as written.
        url: String,
        /// The link text.
        content: Vec<Inline>,
    },
    /// `![alt](url)`.
    Image {
        /// The source, as written.
        url: String,
        /// The alt text, as plain text.
        alt: String,
    },
    /// `[^label]`.
    FootnoteRef(String),
    /// A Pandoc citation group: `[@key]`, `[see @a, p. 4; @b]`.
    Cite(Vec<CiteItem>),
    /// A line break in the source that joins lines.
    SoftBreak,
    /// A forced line break (two spaces or `\` at the end of a line).
    HardBreak,
}

/// One key of a citation group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteItem {
    /// The citekey, without `@`.
    pub key: String,
    /// Text before the key: `see`.
    pub prefix: Option<String>,
    /// Text after the key: `p. 4`.
    pub locator: Option<String>,
    /// `[-@key]`: the year only.
    pub suppress_author: bool,
}

/// The visible text of inlines (labels, alt text, titles).
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for i in inlines {
        match i {
            Inline::Text(t) | Inline::Code(t) | Inline::Highlight(t) => out.push_str(t),
            Inline::Math { tex, .. } => out.push_str(tex),
            Inline::Tag(t) => {
                out.push('#');
                out.push_str(t);
            }
            Inline::Emphasis(c)
            | Inline::Strong(c)
            | Inline::Strike(c)
            | Inline::Link { content: c, .. } => {
                out.push_str(&plain_text(c));
            }
            Inline::WikiLink { link, .. } => out.push_str(&link.label()),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::FootnoteRef(r) => out.push_str(&format!("[^{r}]")),
            Inline::Cite(items) => {
                let keys: Vec<String> = items.iter().map(|i| format!("@{}", i.key)).collect();
                out.push_str(&format!("[{}]", keys.join("; ")));
            }
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
    out
}

/// Render one block of `text`.
pub fn render_block(text: &str, block: &Block) -> Vec<Node> {
    render_at(block.text(text), block.from)
}

/// Render a Markdown fragment; task offsets count from `base`.
pub fn render_at(markdown: &str, base: usize) -> Vec<Node> {
    let mut b = Builder {
        stack: vec![Frame::Blocks(Container::Root, Vec::new())],
    };
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        b.event(event, base + range.start);
    }
    while b.stack.len() > 1 {
        b.close();
    }
    match b.stack.pop() {
        Some(Frame::Blocks(_, nodes)) => nodes,
        _ => Vec::new(),
    }
}

enum Container {
    Root,
    Quote,
    Item(Option<Task>),
    Footnote(String),
}

enum Span {
    Emphasis,
    Strong,
    Strike,
    Link(String),
    Image(String),
    Wiki {
        dest: String,
        piped: bool,
        embed: bool,
    },
}

enum Frame {
    Blocks(Container, Vec<Node>),
    List(Option<u64>, Vec<Item>),
    /// `true` when opened implicitly (tight list items have no paragraph).
    Para(Vec<Inline>, bool),
    Heading(u8, Vec<Inline>),
    Span(Span, Vec<Inline>),
    Code(Option<String>, String),
    Html(String),
    Table {
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
        row: Vec<Vec<Inline>>,
    },
    Cell(Vec<Inline>),
}

struct Builder {
    stack: Vec<Frame>,
}

impl Builder {
    fn event(&mut self, event: Event<'_>, at: usize) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(end) => self.end(end),
            Event::Text(t) => match self.stack.last_mut() {
                Some(Frame::Code(_, code)) => code.push_str(&t),
                Some(Frame::Html(html)) => html.push_str(&t),
                _ => self.inline(Inline::Text(t.into_string())),
            },
            Event::Code(c) => self.inline(Inline::Code(c.into_string())),
            Event::InlineMath(m) => self.inline(Inline::Math {
                tex: m.into_string(),
                display: false,
            }),
            Event::DisplayMath(m) => self.inline(Inline::Math {
                tex: m.into_string(),
                display: true,
            }),
            Event::Html(h) | Event::InlineHtml(h) => match self.stack.last_mut() {
                Some(Frame::Html(html)) => html.push_str(&h),
                // Inline HTML shows as its source text.
                _ => self.inline(Inline::Text(h.into_string())),
            },
            Event::FootnoteReference(r) => self.inline(Inline::FootnoteRef(r.into_string())),
            Event::SoftBreak => self.inline(Inline::SoftBreak),
            Event::HardBreak => self.inline(Inline::HardBreak),
            Event::Rule => {
                self.close_implicit();
                self.node(Node::Rule);
            }
            Event::TaskListMarker(checked) => {
                let item = self.stack.iter_mut().rev().find_map(|f| match f {
                    Frame::Blocks(Container::Item(task), _) => Some(task),
                    _ => None,
                });
                if let Some(task) = item {
                    *task = Some(Task {
                        checked,
                        bracket: at,
                    });
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        let frame = match tag {
            Tag::Emphasis => Frame::Span(Span::Emphasis, Vec::new()),
            Tag::Strong => Frame::Span(Span::Strong, Vec::new()),
            Tag::Strikethrough => Frame::Span(Span::Strike, Vec::new()),
            Tag::Link {
                link_type: LinkType::WikiLink { has_pothole },
                dest_url,
                ..
            } => Frame::Span(
                Span::Wiki {
                    dest: dest_url.into_string(),
                    piped: has_pothole,
                    embed: false,
                },
                Vec::new(),
            ),
            Tag::Image {
                link_type: LinkType::WikiLink { has_pothole },
                dest_url,
                ..
            } => Frame::Span(
                Span::Wiki {
                    dest: dest_url.into_string(),
                    piped: has_pothole,
                    embed: true,
                },
                Vec::new(),
            ),
            Tag::Link { dest_url, .. } => {
                Frame::Span(Span::Link(dest_url.into_string()), Vec::new())
            }
            Tag::Image { dest_url, .. } => {
                Frame::Span(Span::Image(dest_url.into_string()), Vec::new())
            }
            Tag::Superscript | Tag::Subscript => return,
            block => {
                self.close_implicit();
                match block {
                    Tag::Paragraph => Frame::Para(Vec::new(), false),
                    Tag::Heading { level, .. } => Frame::Heading(level as u8, Vec::new()),
                    Tag::BlockQuote(_) => Frame::Blocks(Container::Quote, Vec::new()),
                    Tag::CodeBlock(kind) => {
                        let lang = match kind {
                            CodeBlockKind::Fenced(l) if !l.trim().is_empty() => {
                                Some(l.trim().to_owned())
                            }
                            _ => None,
                        };
                        Frame::Code(lang, String::new())
                    }
                    Tag::HtmlBlock | Tag::MetadataBlock(_) => Frame::Html(String::new()),
                    Tag::List(start) => Frame::List(start, Vec::new()),
                    Tag::Item => Frame::Blocks(Container::Item(None), Vec::new()),
                    Tag::FootnoteDefinition(label) => {
                        Frame::Blocks(Container::Footnote(label.into_string()), Vec::new())
                    }
                    Tag::Table(_) => Frame::Table {
                        head: Vec::new(),
                        rows: Vec::new(),
                        row: Vec::new(),
                    },
                    Tag::TableHead | Tag::TableRow => {
                        if let Some(Frame::Table { row, .. }) = self.stack.last_mut() {
                            row.clear();
                        }
                        return;
                    }
                    Tag::TableCell => Frame::Cell(Vec::new()),
                    _ => Frame::Blocks(Container::Quote, Vec::new()),
                }
            }
        };
        self.stack.push(frame);
    }

    fn end(&mut self, end: TagEnd) {
        match end {
            TagEnd::Superscript | TagEnd::Subscript => {}
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(Frame::Table { head, rows, row }) = self.stack.last_mut() {
                    let cells = std::mem::take(row);
                    if matches!(end, TagEnd::TableHead) {
                        *head = cells;
                    } else {
                        rows.push(cells);
                    }
                }
            }
            _ => {
                self.close_implicit();
                self.close();
            }
        }
    }

    /// Close an implicit paragraph before block-level structure.
    fn close_implicit(&mut self) {
        if matches!(self.stack.last(), Some(Frame::Para(_, true))) {
            self.close();
        }
    }

    fn inline(&mut self, inline: Inline) {
        if !matches!(
            self.stack.last(),
            Some(Frame::Para(..) | Frame::Heading(..) | Frame::Span(..) | Frame::Cell(_))
        ) {
            self.stack.push(Frame::Para(Vec::new(), true));
        }
        if let Some(Frame::Para(v, _) | Frame::Heading(_, v) | Frame::Span(_, v) | Frame::Cell(v)) =
            self.stack.last_mut()
        {
            v.push(inline);
        }
    }

    fn node(&mut self, node: Node) {
        match self.stack.last_mut() {
            Some(Frame::Blocks(_, nodes)) => nodes.push(node),
            _ => self.stack.push(Frame::Blocks(Container::Root, vec![node])),
        }
    }

    /// Pop the top frame and attach it to its parent.
    fn close(&mut self) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
        match frame {
            Frame::Para(v, _) => {
                let v = obsidian_inlines(v);
                // A lone `^id` line leaves nothing to show.
                if !v.is_empty() {
                    self.node(Node::Paragraph(v));
                }
            }
            Frame::Heading(level, v) => self.node(Node::Heading {
                level,
                content: obsidian_inlines(v),
            }),
            Frame::Code(lang, code) => self.node(Node::Code {
                lang,
                code: code.trim_suffix('\n').to_owned(),
            }),
            Frame::Html(html) => self.node(Node::Raw(html.trim_end().to_owned())),
            Frame::List(start, items) => self.node(Node::List { start, items }),
            Frame::Table { head, rows, .. } => self.node(Node::Table { head, rows }),
            Frame::Cell(v) => {
                if let Some(Frame::Table { row, .. }) = self.stack.last_mut() {
                    row.push(obsidian_inlines(v));
                }
            }
            Frame::Span(span, children) => {
                let inline = match span {
                    Span::Emphasis => Inline::Emphasis(children),
                    Span::Strong => Inline::Strong(children),
                    Span::Strike => Inline::Strike(children),
                    Span::Link(url) => Inline::Link {
                        url,
                        content: children,
                    },
                    Span::Image(url) => Inline::Image {
                        url,
                        alt: plain_text(&children),
                    },
                    Span::Wiki { dest, piped, embed } => {
                        let mut link = split_link(&dest);
                        if piped {
                            link.alias =
                                Some(plain_text(&children)).filter(|a| !a.trim().is_empty());
                        }
                        Inline::WikiLink { link, embed }
                    }
                };
                self.inline(inline);
            }
            Frame::Blocks(Container::Item(task), children) => {
                if let Some(Frame::List(_, items)) = self.stack.last_mut() {
                    items.push(Item { task, children });
                }
            }
            Frame::Blocks(Container::Quote, children) => {
                let (callout, children) = callout(children);
                self.node(Node::Quote { callout, children });
            }
            Frame::Blocks(Container::Footnote(label), children) => {
                self.node(Node::Footnote { label, children })
            }
            Frame::Blocks(Container::Root, nodes) => {
                for n in nodes {
                    self.node(n);
                }
            }
        }
    }
}

/// Split a quote's `[!kind]± title` first line off into a [`Callout`].
fn callout(mut children: Vec<Node>) -> (Option<Callout>, Vec<Node>) {
    let Some(Node::Paragraph(first)) = children.first_mut() else {
        return (None, children);
    };
    let Some(Inline::Text(t)) = first.first() else {
        return (None, children);
    };
    let Some((kind, rest)) = t.strip_prefix("[!").and_then(|r| r.split_once(']')) else {
        return (None, children);
    };
    if kind.is_empty()
        || !kind
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return (None, children);
    }
    let (folded, rest) = match rest.chars().next() {
        Some('-') => (Some(true), &rest[1..]),
        Some('+') => (Some(false), &rest[1..]),
        _ => (None, rest),
    };
    let kind = kind.to_lowercase();
    let rest = rest.trim_start().to_owned();
    // The title runs to the first line break; the rest is the body.
    first[0] = Inline::Text(rest);
    let split = first
        .iter()
        .position(|i| matches!(i, Inline::SoftBreak | Inline::HardBreak));
    let mut title: Vec<Inline> = match split {
        Some(at) => {
            let body = first.split_off(at + 1);
            first.pop();
            std::mem::replace(first, body)
        }
        None => std::mem::take(first),
    };
    title.retain(|i| !matches!(i, Inline::Text(t) if t.is_empty()));
    if first.is_empty() {
        children.remove(0);
    }
    (
        Some(Callout {
            kind,
            title,
            folded,
        }),
        children,
    )
}

/// Merge adjacent text and find `#tags` and `==highlights==` in it.
fn obsidian_inlines(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut merged: Vec<Inline> = Vec::with_capacity(inlines.len());
    for i in inlines {
        match (merged.last_mut(), i) {
            (Some(Inline::Text(prev)), Inline::Text(t)) => prev.push_str(&t),
            (_, i) => merged.push(i),
        }
    }
    if let Some(Inline::Text(last)) = merged.last_mut() {
        let cut = block_id_start(last);
        last.truncate(cut);
        if last.is_empty() {
            merged.pop();
            while matches!(merged.last(), Some(Inline::SoftBreak | Inline::HardBreak)) {
                merged.pop();
            }
        }
    }
    let mut out = Vec::with_capacity(merged.len());
    let mut after_space = true;
    for i in merged {
        match i {
            Inline::Text(t) => {
                split_cites(&t, after_space, &mut out);
                after_space = t.ends_with(char::is_whitespace) || t.ends_with('(');
            }
            other => {
                after_space = matches!(other, Inline::SoftBreak | Inline::HardBreak);
                out.push(other);
            }
        }
    }
    out
}

/// Where a trailing block id (` ^abc-1`, or a lone `^abc-1`) starts in
/// `text`, with the spaces before it; `text.len()` when there is none.
/// Reading view hides it, as Obsidian does.
fn block_id_start(text: &str) -> usize {
    let t = text.trim_end();
    let id_len = t
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    let caret = t.len() - id_len;
    if id_len == 0 || caret == 0 || &t[caret - 1..caret] != "^" {
        return text.len();
    }
    let before = &t[..caret - 1];
    if before.is_empty() || before.ends_with(char::is_whitespace) {
        before.trim_end().len()
    } else {
        text.len()
    }
}

/// Pull Pandoc citation groups out of `text`, then tags and highlights
/// out of what is left.
fn split_cites(text: &str, after_space: bool, out: &mut Vec<Inline>) {
    let found = monk_vault::cite::citations(text);
    if found.is_empty() {
        split_text(text, after_space, out);
        return;
    }
    let mut at = 0;
    let mut i = 0;
    while i < found.len() {
        let group = found[i].group.clone();
        if group.start > at {
            let before = &text[at..group.start];
            let space = if at == 0 {
                after_space
            } else {
                text[..at].ends_with(char::is_whitespace)
            };
            split_text(before, space, out);
        }
        let mut items = Vec::new();
        while i < found.len() && found[i].group == group {
            let c = &found[i];
            items.push(CiteItem {
                key: c.key.clone(),
                prefix: c.prefix.clone(),
                locator: c.locator.clone(),
                suppress_author: c.suppress_author,
            });
            i += 1;
        }
        out.push(Inline::Cite(items));
        at = group.end;
    }
    if at < text.len() {
        split_text(&text[at..], false, out);
    }
}

fn split_text(text: &str, mut after_space: bool, out: &mut Vec<Inline>) {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '#' && after_space {
            let body_len: usize = rest[1..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '/' | '-'))
                .map(char::len_utf8)
                .sum();
            let body = &rest[1..1 + body_len];
            if !body.is_empty() && !body.chars().all(|c| c.is_ascii_digit()) {
                flush(&mut plain, out);
                out.push(Inline::Tag(body.to_owned()));
                rest = &rest[1 + body_len..];
                after_space = false;
                continue;
            }
        }
        if let Some(inner) = rest.strip_prefix("==")
            && let Some(end) = inner.find("==")
            && end > 0
            && !inner[..end].contains('\n')
        {
            flush(&mut plain, out);
            out.push(Inline::Highlight(inner[..end].to_owned()));
            rest = &inner[end + 2..];
            after_space = false;
            continue;
        }
        plain.push(c);
        after_space = c.is_whitespace() || c == '(';
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut plain, out);
}

fn flush(plain: &mut String, out: &mut Vec<Inline>) {
    if !plain.is_empty() {
        out.push(Inline::Text(std::mem::take(plain)));
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;
    use crate::blocks::blocks_of;

    fn para(md: &str) -> Vec<Inline> {
        match render_at(md, 0).into_iter().next() {
            Some(Node::Paragraph(v)) => v,
            other => panic!("not a paragraph: {other:?}"),
        }
    }

    fn text(s: &str) -> Inline {
        Inline::Text(s.into())
    }

    #[test]
    fn block_ids_are_hidden() {
        assert_eq!(para("Some text ^abc-1"), [text("Some text")]);
        assert_eq!(para("x^2 stays"), [text("x^2 stays")]);
        assert_eq!(para("a^b"), [text("a^b")]);
        assert!(
            render_at("| a |\n|---|\n| 1 |\n\n^t1\n", 0)
                .iter()
                .all(|n| !matches!(n, Node::Paragraph(_)))
        );
    }

    #[test]
    fn citations_become_cite_groups() {
        let v = para("As shown [see @walker2017, p. 4; -@stickgold2005] #sleep.");
        assert_eq!(v[0], text("As shown "));
        assert_eq!(
            v[1],
            Inline::Cite(vec![
                CiteItem {
                    key: "walker2017".into(),
                    prefix: Some("see".into()),
                    locator: Some("p. 4".into()),
                    suppress_author: false,
                },
                CiteItem {
                    key: "stickgold2005".into(),
                    prefix: None,
                    locator: None,
                    suppress_author: true,
                },
            ])
        );
        assert_eq!(v[2], text(" "));
        assert_eq!(v[3], Inline::Tag("sleep".into()));
        // A Markdown link whose text starts with `@` is a link, not a citation.
        assert!(
            !para("[@x](https://e.org)")
                .iter()
                .any(|i| matches!(i, Inline::Cite(_)))
        );
        assert!(!para("`[@x]`").iter().any(|i| matches!(i, Inline::Cite(_))));
    }

    #[test]
    fn wikilinks_embeds_tags_and_highlights() {
        let got = para("See [[Note#H|alias]] and ![[img.png]] #tag/sub not#tag #123 ==hi==");
        assert_eq!(got[0], text("See "));
        assert_matches!(&got[1], Inline::WikiLink { link, embed: false }
            if link.target == "Note" && link.heading.as_deref() == Some("H") && link.alias.as_deref() == Some("alias"));
        assert_matches!(&got[3], Inline::WikiLink { link, embed: true } if link.target == "img.png");
        let tags: Vec<&Inline> = got.iter().filter(|i| matches!(i, Inline::Tag(_))).collect();
        assert_eq!(tags, [&Inline::Tag("tag/sub".into())]);
        assert!(got.contains(&Inline::Highlight("hi".into())));
        assert_eq!(
            plain_text(&got),
            "See alias and img.png #tag/sub not#tag #123 hi"
        );
    }

    #[test]
    fn emphasis_code_links() {
        let got = para("**b** *i* ~~s~~ `c` [t](https://x.y) ![a](p.png)");
        assert_matches!(&got[0], Inline::Strong(c) if c == &[text("b")]);
        assert_matches!(&got[2], Inline::Emphasis(_));
        assert_matches!(&got[4], Inline::Strike(_));
        assert_eq!(got[6], Inline::Code("c".into()));
        assert_matches!(&got[8], Inline::Link { url, .. } if url == "https://x.y");
        assert_eq!(
            got[10],
            Inline::Image {
                url: "p.png".into(),
                alt: "a".into()
            }
        );
    }

    #[test]
    fn html_stays_text() {
        let got = para("a <script>alert(1)</script> b");
        assert_eq!(plain_text(&got), "a <script>alert(1)</script> b");
        assert!(got.iter().all(|i| matches!(i, Inline::Text(_))));
    }

    #[test]
    fn tasks_point_at_their_bracket() {
        let note = "Intro\n\n- [ ] one\n  - [x] nested\n";
        let block = blocks_of(note)[1];
        let nodes = render_block(note, &block);
        let Some(Node::List { items, .. }) = nodes.first() else {
            panic!("{nodes:?}")
        };
        let task = items[0].task.unwrap();
        assert_eq!(
            (task.checked, &note[task.bracket..task.bracket + 3]),
            (false, "[ ]")
        );
        let Some(Node::List { items: inner, .. }) = items[0].children.get(1) else {
            panic!("{items:?}")
        };
        let t = inner[0].task.unwrap();
        assert_eq!((t.checked, &note[t.bracket..t.bracket + 3]), (true, "[x]"));
        assert_eq!(items[0].children[0], Node::Paragraph(vec![text("one")]));
    }

    #[test]
    fn callouts() {
        let nodes = render_at("> [!WARNING]- Careful **now**\n> body text", 0);
        let Some(Node::Quote {
            callout: Some(c),
            children,
        }) = nodes.first()
        else {
            panic!("{nodes:?}")
        };
        assert_eq!((c.kind.as_str(), c.folded), ("warning", Some(true)));
        assert_eq!(plain_text(&c.title), "Careful now");
        assert_eq!(children, &[Node::Paragraph(vec![text("body text")])]);

        let nodes = render_at("> plain quote", 0);
        assert_matches!(nodes.first(), Some(Node::Quote { callout: None, .. }));
    }

    #[test]
    fn code_tables_headings_rules() {
        assert_eq!(
            render_at("```rust\nfn x() {}\n```", 0),
            [Node::Code {
                lang: Some("rust".into()),
                code: "fn x() {}".into()
            }]
        );
        let t = render_at("| a | **b** |\n| - | - |\n| 1 | 2 |", 0);
        let Some(Node::Table { head, rows }) = t.first() else {
            panic!("{t:?}")
        };
        assert_eq!(
            (head.len(), rows.len(), plain_text(&head[1])),
            (2, 1, "b".into())
        );
        assert_matches!(render_at("### Three #x", 0).first(), Some(Node::Heading { level: 3, content }) if content.contains(&Inline::Tag("x".into())));
        assert_eq!(render_at("---", 0), [Node::Rule]);
        assert_matches!(render_at("$$\nx^2\n$$", 0).first(), Some(Node::Paragraph(v)) if matches!(v[0], Inline::Math { display: true, .. }));
    }
}
