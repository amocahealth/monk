//! Markdown syntax for the editor, from tree-sitter's Markdown grammars.
//!
//! The block grammar does not reuse much of an old tree after an edit, so
//! the note is cut into **regions** that parse the same alone as in the
//! whole note: a region starts after a blank line, at a line that starts
//! in column 0 (it can continue no list and is no indented code), outside
//! frontmatter and fenced code. Each region's tree is kept by its text,
//! so an edit parses only the region it touched, wherever it now is. The
//! inline grammar (emphasis, links, code spans) runs only over the range
//! being drawn. Both become [`Class`] runs. Fenced code is coloured by
//! [`crate::highlight`]; Obsidian syntax the grammar lacks (`[[links]]`,
//! `#tags`, `==highlights==`, `%%comments%%`) is added on top.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};

use tree_sitter::{Language, Node, Parser, Point, Range, Tree};

use super::buffer::Buffer;
use super::change::ChangeSet;
use super::code::CodeSyntax;
use crate::highlight::{self, Class};
use crate::lang::Lang;

/// A run of text with one class: bytes `from..to` of the note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// First byte.
    pub from: usize,
    /// Byte after the last.
    pub to: usize,
    /// How it is coloured.
    pub class: Class,
}

/// Chunks longer than this many lines are cut, so one huge list or code
/// block is not drawn again whole for each keystroke.
const CHUNK_LINES: usize = 64;

/// Part of the note parsed on its own.
#[derive(Clone)]
struct Region {
    /// First line and first byte in the note.
    line: usize,
    start: usize,
    end: usize,
    hash: u64,
    tree: Option<Tree>,
}

/// The syntax of the text being edited: Markdown for a note, a
/// tree-sitter grammar for code, or none.
#[derive(Debug, Clone)]
pub enum Syntax {
    /// A note.
    Markdown(Markdown),
    /// A code file whose language has a grammar.
    Code(CodeSyntax),
    /// Text with no grammar (or too big to parse), in this language.
    Plain(&'static Lang),
}

impl Syntax {
    /// Markdown syntax of `buf`, parsed whole.
    pub fn new(buf: &Buffer) -> Syntax {
        Syntax::Markdown(Markdown::new(buf))
    }

    /// The syntax of `buf` as `lang`: Markdown for notes, the language's
    /// grammar if it has one, plain otherwise.
    pub fn for_lang(lang: &'static Lang, buf: &Buffer) -> Syntax {
        if lang.is_markdown() {
            return Syntax::new(buf);
        }
        CodeSyntax::new(lang, buf).map_or(Syntax::Plain(lang), Syntax::Code)
    }

    /// The language.
    pub fn lang(&self) -> &'static Lang {
        match self {
            Syntax::Markdown(_) => {
                crate::lang::by_id("markdown").unwrap_or_else(crate::lang::plain)
            }
            Syntax::Code(c) => c.lang(),
            Syntax::Plain(l) => l,
        }
    }

    /// The code tree, for a code file.
    pub fn code(&self) -> Option<&CodeSyntax> {
        match self {
            Syntax::Code(c) => Some(c),
            _ => None,
        }
    }

    /// `cs` is about to be made to `before` (code keeps its tree in step).
    pub(crate) fn will_change(&mut self, before: &Buffer, cs: &ChangeSet) {
        if let Syntax::Code(c) = self {
            c.will_change(before, cs);
        }
    }

    /// Follow the text, now `buf`.
    pub fn update(&mut self, buf: &Buffer) {
        match self {
            Syntax::Markdown(m) => m.update(buf),
            Syntax::Code(c) => c.update(buf),
            Syntax::Plain(_) => {}
        }
    }

    /// Lines where a drawing chunk starts; always starts with 0.
    pub fn chunk_starts(&self, buf: &Buffer) -> Vec<usize> {
        match self {
            Syntax::Markdown(m) => m.chunk_starts(buf),
            _ => (0..buf.line_count().max(1))
                .step_by(super::code::CHUNK_LINES)
                .collect(),
        }
    }

    /// Classes over bytes `from..to`, as runs in order.
    pub fn runs(&self, buf: &Buffer, from: usize, to: usize) -> Vec<Run> {
        match self {
            Syntax::Markdown(m) => m.runs(buf, from, to),
            Syntax::Code(c) => c.runs(buf, from, to),
            Syntax::Plain(_) => Vec::new(),
        }
    }

    /// Whether a chunk's colours depend only on its own text (Markdown's
    /// regions), so a chunk can be cached by its text alone.
    pub fn local(&self) -> bool {
        !matches!(self, Syntax::Code(_))
    }

    /// The tree(s) as S-expressions (for tests).
    #[cfg(test)]
    pub(crate) fn sexp(&self) -> String {
        match self {
            Syntax::Markdown(m) => m.sexp(),
            Syntax::Code(c) => c.sexp(),
            Syntax::Plain(_) => String::new(),
        }
    }
}

/// A note's Markdown syntax, kept up to date region by region.
pub struct Markdown {
    parser: Parser,
    regions: Vec<Region>,
}

impl std::fmt::Debug for Markdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Markdown")
            .field("regions", &self.regions.len())
            .finish()
    }
}

impl Clone for Markdown {
    fn clone(&self) -> Markdown {
        Markdown {
            parser: parser(&tree_sitter_md::LANGUAGE.into()),
            regions: self.regions.clone(),
        }
    }
}

thread_local! {
    /// The inline grammar's parser, made once.
    static INLINE: std::cell::RefCell<Parser> =
        std::cell::RefCell::new(parser(&tree_sitter_md::INLINE_LANGUAGE.into()));
}

fn parser(language: &Language) -> Parser {
    let mut p = Parser::new();
    p.set_language(language)
        .expect("the bundled Markdown grammar matches tree-sitter");
    p
}

/// Parse bytes `base..end` of `buf` as a document of their own. Text that
/// does not end with a line break is read with one after it: the block
/// grammar fails on a last line without one (`# Heading` at the end of a
/// note is an `ERROR`). Nodes may then reach one byte past `end`; painting
/// clamps them.
fn parse_at(parser: &mut Parser, buf: &Buffer, base: usize, end: usize) -> Option<Tree> {
    let rope = buf.rope();
    let open_end = end > base && rope.byte(end - 1) != b'\n';
    let mut read = |byte: usize, _: Point| -> &[u8] {
        let at = base + byte;
        if at >= end {
            return if at == end && open_end { b"\n" } else { &[] };
        }
        let (chunk, start, _, _) = rope.chunk_at_byte(at);
        let bytes = &chunk.as_bytes()[at - start..];
        &bytes[..bytes.len().min(end - at)]
    };
    parser.parse_with_options(&mut read, None, None)
}

/// An HTML block the parser is inside, and what ends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Html {
    /// CommonMark kinds 1-5: the line holding this text (lowercase), over
    /// blank lines.
    Until(&'static str),
    /// Kinds 6 and 7: the next blank line. Fences inside are not fences.
    UntilBlank,
}

/// Where regions start: `(line, byte)` pairs, the first `(0, 0)`.
fn region_starts(buf: &Buffer) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 0)];
    let mut fence: Option<(u8, usize)> = None;
    let mut html: Option<Html> = None;
    let mut front = false;
    let mut prev_blank = false;
    // The line before is paragraph text (a kind 7 HTML block cannot
    // interrupt it).
    let mut prev_para = false;
    let mut copy = String::new();
    for (n, line) in buf.rope().lines().enumerate() {
        // A line's first few bytes decide; long lines are not copied.
        let head: &str = match line.chunks().next() {
            Some(c) if c.len() >= 16 || c.len() == line.len_bytes() => c,
            _ => {
                copy.clear();
                copy.extend(line.chars().take(16));
                &copy
            }
        };
        let head = &head[..head.floor_char_boundary(16)];
        let trimmed = head.trim_start();
        let after_para = std::mem::take(&mut prev_para);
        if n == 0 && head.trim_end() == "---" {
            front = true;
            prev_blank = false;
            continue;
        }
        if front {
            if head.trim_end() == "---" || head.trim_end() == "..." {
                front = false;
            }
            prev_blank = false;
            continue;
        }
        let blank = trimmed.trim().is_empty() && line.len_bytes() <= head.len();
        match html {
            Some(Html::Until(end)) => {
                if line.to_string().to_ascii_lowercase().contains(end) {
                    html = None;
                }
                prev_blank = false;
                continue;
            }
            Some(Html::UntilBlank) => {
                if blank {
                    html = None;
                }
                prev_blank = blank;
                continue;
            }
            None => {}
        }
        let ticks = |c: u8| trimmed.bytes().take_while(|b| *b == c).count();
        let (bt, tl) = (ticks(b'`'), ticks(b'~'));
        match fence {
            Some((c, len)) => {
                let k = if c == b'`' { bt } else { tl };
                if k >= len && trimmed[k..].trim().is_empty() {
                    fence = None;
                }
                prev_blank = false;
                continue;
            }
            None if bt >= 3 => fence = Some((b'`', bt)),
            None if tl >= 3 => fence = Some((b'~', tl)),
            None => {}
        }
        let col0 = head.chars().next().is_some_and(|c| !c.is_whitespace());
        // A region starting with `---` would parse as frontmatter.
        let metadata = matches!(head.trim_end(), "---" | "+++");
        if prev_blank && col0 && !metadata && fence.is_none_or(|_| bt >= 3 || tl >= 3) && n > 0 {
            out.push((n, buf.line_start(n)));
        }
        if fence.is_none() && head.len() - trimmed.len() <= 3 && trimmed.starts_with('<') {
            html = html_start(&line.to_string(), !after_para);
        }
        prev_para = !blank
            && fence.is_none()
            && html.is_none()
            && bt < 3
            && tl < 3
            && !metadata
            && !is_atx_heading(trimmed)
            && !is_thematic_break(trimmed);
        prev_blank = blank;
    }
    out
}

/// `# Title`: one to six `#`, then a space or the line's end.
fn is_atx_heading(line: &str) -> bool {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&hashes)
        && line[hashes..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
}

/// `***`, `---`, `___` (spaces allowed between).
fn is_thematic_break(line: &str) -> bool {
    let mut marks = line.bytes().filter(|b| !b.is_ascii_whitespace());
    let Some(first @ (b'*' | b'-' | b'_')) = marks.next() else {
        return false;
    };
    let mut count = 1;
    for b in marks {
        if b != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

/// The HTML block `line` opens, if it opens one that goes on past it.
/// A kind 7 block cannot interrupt a paragraph: it needs `after_blank`
/// (no paragraph text just before).
fn html_start(line: &str, after_blank: bool) -> Option<Html> {
    let line = line.trim();
    let lower = line.to_ascii_lowercase();
    let closed = |open: usize, end: &str| lower.get(open..).is_some_and(|r| r.contains(end));
    let until = [
        ("<!--", "-->"),
        ("<![cdata[", "]]>"),
        ("<?", "?>"),
        ("<script", "</script>"),
        ("<pre", "</pre>"),
        ("<style", "</style>"),
        ("<textarea", "</textarea>"),
    ];
    for (open, end) in until {
        let Some(rest) = lower.strip_prefix(open) else {
            continue;
        };
        let tag = open.as_bytes()[1].is_ascii_alphabetic();
        if tag && !(rest.is_empty() || rest.starts_with(['>', ' ', '\t'])) {
            continue;
        }
        return (!closed(open.len(), end)).then_some(Html::Until(end));
    }
    if lower.starts_with("<!") && lower.as_bytes().get(2).is_some_and(u8::is_ascii_alphabetic) {
        return (!closed(2, ">")).then_some(Html::Until(">"));
    }
    let rest = lower
        .strip_prefix("</")
        .or_else(|| lower.strip_prefix('<'))?;
    let name_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    let (name, after) = rest.split_at(name_len);
    let block_name = BLOCK_TAGS.contains(&name)
        && (after.is_empty() || after.starts_with(['>', ' ', '\t']) || after.starts_with("/>"));
    let complete_tag = name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && line.ends_with('>')
        && !line[1..].contains('<');
    (block_name || (after_blank && complete_tag)).then_some(Html::UntilBlank)
}

/// Tag names that open a kind 6 HTML block (CommonMark 0.31).
const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

impl Markdown {
    /// The syntax of `buf`, parsed whole.
    pub fn new(buf: &Buffer) -> Markdown {
        let mut s = Markdown {
            parser: parser(&tree_sitter_md::LANGUAGE.into()),
            regions: Vec::new(),
        };
        s.update(buf);
        s
    }

    /// Follow the text, now `buf`: regions whose text is unchanged keep
    /// their trees.
    pub fn update(&mut self, buf: &Buffer) {
        // Trees by text, old and new: equal text parses equally, and a
        // tree is shared, not copied.
        let mut trees: HashMap<u64, Option<Tree>> =
            self.regions.drain(..).map(|r| (r.hash, r.tree)).collect();
        let starts = region_starts(buf);
        let mut regions = Vec::with_capacity(starts.len());
        for (i, &(line, start)) in starts.iter().enumerate() {
            let end = starts.get(i + 1).map_or(buf.len(), |s| s.1);
            let mut h = DefaultHasher::new();
            // Bytes, not `str`s: the hash must not depend on how the
            // rope happens to split the text into chunks.
            for chunk in buf.rope().byte_slice(start..end).chunks() {
                h.write(chunk.as_bytes());
            }
            let hash = h.finish();
            let tree = trees
                .entry(hash)
                .or_insert_with(|| parse_at(&mut self.parser, buf, start, end))
                .clone();
            regions.push(Region {
                line,
                start,
                end,
                hash,
                tree,
            });
        }
        self.regions = regions;
    }

    /// Every region's tree as S-expressions (for tests).
    #[cfg(test)]
    pub(crate) fn sexp(&self) -> String {
        self.regions
            .iter()
            .map(|r| {
                r.tree
                    .as_ref()
                    .map(|t| t.root_node().to_sexp())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Lines where a drawing chunk starts: every top-level block (a
    /// paragraph, a list, a code block), and every 64 lines
    /// inside a longer one. Always starts with 0.
    pub fn chunk_starts(&self, buf: &Buffer) -> Vec<usize> {
        let mut starts = vec![0];
        for r in &self.regions {
            starts.push(r.line);
            if let Some(tree) = &r.tree {
                leaf_blocks(tree.root_node(), r.line, &mut starts);
            }
        }
        let lines = buf.line_count();
        starts.retain(|&l| l < lines);
        starts.sort_unstable();
        starts.dedup();
        let mut out = Vec::with_capacity(starts.len());
        for (i, &s) in starts.iter().enumerate() {
            let end = starts.get(i + 1).copied().unwrap_or(lines);
            out.extend((s..end).step_by(CHUNK_LINES));
        }
        out
    }

    /// Classes over bytes `from..to`, as runs in order; unclassed text
    /// has no run.
    pub fn runs(&self, buf: &Buffer, from: usize, to: usize) -> Vec<Run> {
        let to = to.min(buf.len());
        if from >= to {
            return Vec::new();
        }
        let mut paint = Paint {
            from,
            off: 0,
            end: buf.len(),
            classes: vec![None; to - from],
            code: vec![false; to - from],
        };
        INLINE.with_borrow_mut(|inline| {
            let first = self.regions.partition_point(|r| r.end <= from);
            for r in self.regions[first..].iter().take_while(|r| r.start < to) {
                if let Some(tree) = &r.tree {
                    paint.off = r.start;
                    paint.end = r.end;
                    paint_block(inline, tree.root_node(), buf, &mut paint);
                }
            }
        });
        let text = buf.slice(from, to);
        obsidian(&text, &mut paint);
        let mut runs: Vec<Run> = Vec::new();
        for (i, class) in paint.classes.iter().enumerate() {
            let Some(class) = *class else { continue };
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
}

fn leaf_blocks(node: Node<'_>, line: usize, out: &mut Vec<usize>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if matches!(child.kind(), "section" | "document") {
            leaf_blocks(child, line, out);
        } else {
            out.push(line + child.start_position().row);
        }
    }
}

/// Classes painted over a byte range: inner nodes paint over outer ones.
/// Nodes are relative to their region, which starts at `off`.
struct Paint {
    from: usize,
    off: usize,
    /// The region's end.
    end: usize,
    classes: Vec<Option<Class>>,
    /// Code: no Obsidian syntax inside.
    code: Vec<bool>,
}

impl Paint {
    fn to(&self) -> usize {
        self.from + self.classes.len()
    }

    /// The painted range, relative to the region.
    fn local(&self) -> (usize, usize) {
        (
            self.from.saturating_sub(self.off),
            self.to().saturating_sub(self.off),
        )
    }

    fn overlaps(&self, node: &Node<'_>) -> bool {
        node.end_byte() + self.off > self.from && node.start_byte() + self.off < self.to()
    }

    fn range(&self, node: &Node<'_>) -> std::ops::Range<usize> {
        let (from, to) = (node.start_byte() + self.off, node.end_byte() + self.off);
        let a = from.clamp(self.from, self.to()) - self.from;
        let b = to.clamp(self.from, self.to()) - self.from;
        a..b
    }

    fn set(&mut self, node: &Node<'_>, class: Class) {
        let r = self.range(node);
        self.classes[r].fill(Some(class));
    }

    fn mark_code(&mut self, node: &Node<'_>) {
        let r = self.range(node);
        self.code[r].fill(true);
    }

    /// Paint note bytes `from..to`.
    fn fill(&mut self, from: usize, to: usize, class: Class) {
        let a = from.clamp(self.from, self.to()) - self.from;
        let b = to.clamp(self.from, self.to()) - self.from;
        self.classes[a..b].fill(Some(class));
    }
}

fn block_class(kind: &str) -> Option<Class> {
    Some(match kind {
        "atx_heading" | "setext_heading" => Class::Heading,
        "atx_h1_marker"
        | "atx_h2_marker"
        | "atx_h3_marker"
        | "atx_h4_marker"
        | "atx_h5_marker"
        | "atx_h6_marker"
        | "setext_h1_underline"
        | "setext_h2_underline"
        | "list_marker_minus"
        | "list_marker_plus"
        | "list_marker_star"
        | "list_marker_dot"
        | "list_marker_parenthesis"
        | "thematic_break"
        | "block_quote_marker"
        | "fenced_code_block_delimiter"
        | "info_string"
        | "task_list_marker_checked"
        | "task_list_marker_unchecked"
        | "pipe_table_delimiter_row"
        | "|" => Class::Marker,
        "block_quote" => Class::Quote,
        "fenced_code_block" | "indented_code_block" => Class::Code,
        "minus_metadata" | "plus_metadata" => Class::Frontmatter,
        "link_label" => Class::Link,
        "link_destination" => Class::Url,
        "link_title" => Class::String,
        "html_block" | "backslash_escape" => Class::Punctuation,
        _ => return None,
    })
}

fn inline_class(kind: &str, named: bool) -> Option<Class> {
    if !named {
        return matches!(kind, "[" | "]" | "(" | ")" | "!" | "<" | ">").then_some(Class::Marker);
    }
    Some(match kind {
        "emphasis" => Class::Emphasis,
        "strong_emphasis" => Class::Strong,
        "strikethrough" => Class::Strike,
        "emphasis_delimiter" | "code_span_delimiter" => Class::Marker,
        "code_span" => Class::CodeSpan,
        "link_text" | "link_label" | "image_description" => Class::Link,
        "link_destination" | "uri_autolink" | "email_autolink" => Class::Url,
        "link_title" => Class::String,
        "latex_block" => Class::Math,
        "html_tag" | "backslash_escape" | "entity_reference" | "numeric_character_reference" => {
            Class::Punctuation
        }
        _ => return None,
    })
}

/// The children of `node` that reach into the painted range.
fn each_child_in<'t>(node: Node<'t>, (from, to): (usize, usize), mut f: impl FnMut(Node<'t>)) {
    let mut cursor = node.walk();
    if cursor.goto_first_child_for_byte(from).is_none() {
        return;
    }
    loop {
        let child = cursor.node();
        if child.start_byte() >= to {
            break;
        }
        f(child);
        if !cursor.goto_next_sibling() {
            break;
        }
    }
}

/// An `inline` node parsed with the inline grammar: over its text, less
/// its named children (the `>` of a quote on later lines, say), as
/// tree-sitter-md's own parser does.
fn parse_inline(parser: &mut Parser, node: Node<'_>, buf: &Buffer, paint: &Paint) -> Option<Tree> {
    let mut range = node.range();
    let mut ranges = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let r = child.range();
        ranges.push(Range {
            start_byte: range.start_byte,
            start_point: range.start_point,
            end_byte: r.start_byte,
            end_point: r.start_point,
        });
        range.start_byte = r.end_byte;
        range.start_point = r.end_point;
    }
    ranges.push(range);
    parser.set_included_ranges(&ranges).ok()?;
    parse_at(parser, buf, paint.off, paint.end)
}

fn paint_block(inline: &mut Parser, node: Node<'_>, buf: &Buffer, paint: &mut Paint) {
    if !paint.overlaps(&node) {
        return;
    }
    if let Some(class) = block_class(node.kind()) {
        paint.set(&node, class);
    }
    match node.kind() {
        "code_fence_content" => return paint_code(node, buf, paint),
        "indented_code_block" => paint.mark_code(&node),
        "minus_metadata" | "plus_metadata" => return paint.mark_code(&node),
        "inline" | "pipe_table_cell" => {
            if let Some(tree) = parse_inline(inline, node, buf, paint) {
                paint_inline(tree.root_node(), paint);
            }
        }
        _ => {}
    }
    each_child_in(node, paint.local(), |child| {
        paint_block(inline, child, buf, paint)
    });
}

fn paint_inline(node: Node<'_>, paint: &mut Paint) {
    if !paint.overlaps(&node) {
        return;
    }
    if let Some(class) = inline_class(node.kind(), node.is_named()) {
        paint.set(&node, class);
    }
    if matches!(node.kind(), "code_span" | "latex_block") {
        paint.mark_code(&node);
    }
    each_child_in(node, paint.local(), |child| paint_inline(child, paint));
}

/// A fenced code block's text, coloured for its language.
fn paint_code(node: Node<'_>, buf: &Buffer, paint: &mut Paint) {
    paint.mark_code(&node);
    let (from, to) = (node.start_byte() + paint.off, node.end_byte() + paint.off);
    let lang = node
        .parent()
        .and_then(|block| {
            let mut c = block.walk();
            block
                .named_children(&mut c)
                .find(|n| n.kind() == "info_string")
        })
        .map(|info| buf.slice(info.start_byte() + paint.off, info.end_byte() + paint.off))
        .unwrap_or_default();
    let lang = lang.split_whitespace().next().unwrap_or("");
    let code = buf.slice(from, to);
    let Some(tokens) = highlight::highlight(lang, &code) else {
        return;
    };
    let mut at = from;
    for (class, text) in tokens.iter() {
        if *class != Class::Plain {
            let r = at.clamp(paint.from, paint.to()) - paint.from
                ..(at + text.len()).clamp(paint.from, paint.to()) - paint.from;
            paint.classes[r].fill(Some(*class));
        }
        at += text.len();
    }
}
/// Obsidian syntax over `text` (bytes `paint.from..` of the note), outside
/// code.
fn obsidian(text: &str, paint: &mut Paint) {
    let bytes = text.as_bytes();
    let base = paint.from;
    let in_code = |paint: &Paint, i: usize| paint.code.get(i).copied().unwrap_or(false);
    let mut i = 0;
    while i < bytes.len() {
        if in_code(paint, i) {
            i += 1;
            continue;
        }
        let rest = &text[i..];
        let line_end = rest.find('\n').map_or(text.len(), |n| i + n);
        let pair = |open: &str, close: &str| -> Option<usize> {
            let body = rest.strip_prefix(open)?;
            let end = body[..line_end - i - open.len()].find(close)?;
            (end > 0).then_some(i + open.len() + end + close.len())
        };
        if let Some(end) = pair("[[", "]]").or_else(|| pair("![[", "]]")) {
            paint.fill(base + i, base + end, Class::Link);
            i = end;
        } else if let Some(end) = pair("==", "==") {
            paint.fill(base + i, base + end, Class::Mark);
            i = end;
        } else if let Some(end) = pair("%%", "%%") {
            paint.fill(base + i, base + end, Class::Comment);
            i = end;
        } else if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let name_len: usize = rest[1..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
                .map(char::len_utf8)
                .sum();
            let name = &rest[1..1 + name_len];
            if name_len > 0 && !name.chars().all(|c| c.is_ascii_digit()) {
                paint.fill(base + i, base + i + 1 + name_len, Class::Tag);
                i += 1 + name_len;
            } else {
                i += 1;
            }
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Change;

    fn classes(text: &str) -> Vec<(String, Class)> {
        let buf = Buffer::new(text);
        let s = Syntax::new(&buf);
        s.runs(&buf, 0, buf.len())
            .into_iter()
            .map(|r| (text[r.from..r.to].to_owned(), r.class))
            .collect()
    }

    fn has(text: &str, part: &str, class: Class) -> bool {
        classes(text)
            .iter()
            .any(|(t, c)| t.trim() == part.trim() && *c == class)
    }

    #[test]
    fn markdown_classes() {
        assert!(has("# Title\n", "#", Class::Marker));
        assert!(has("# Title\n", " Title", Class::Heading));
        assert!(has("a **b** c\n", "b", Class::Strong));
        assert!(has("a *b* c\n", "b", Class::Emphasis));
        assert!(has("a `x` c\n", "x", Class::CodeSpan));
        assert!(has("- item\n", "-", Class::Marker));
        assert!(has("[t](http://x)\n", "http://x", Class::Url));
        assert!(has(
            "---\na: 1\n---\nbody\n",
            "---\na: 1\n---",
            Class::Frontmatter
        ));
        assert!(has("```rust\nfn x() {}\n```\n", "fn", Class::Keyword));
    }

    #[test]
    fn obsidian_classes_outside_code() {
        assert!(has("see [[Note]] now\n", "[[Note]]", Class::Link));
        assert!(has("a #tag b\n", "#tag", Class::Tag));
        assert!(has("a ==hi== b\n", "==hi==", Class::Mark));
        assert!(has("a %%c%% b\n", "%%c%%", Class::Comment));
        assert!(!has("a #123 b\n", "#123", Class::Tag), "a number is no tag");
        assert!(!has("`[[x]]`\n", "[[x]]", Class::Link), "code is code");
        assert!(!has("```\n#tag\n```\n", "#tag", Class::Tag));
    }

    #[test]
    fn edits_parse_like_a_fresh_parse() {
        let old = Buffer::new("# A\n\n- one\n- two\n\ntext *x*\n");
        let mut s = Syntax::new(&old);
        let mut new = old.clone();
        new.apply(&crate::engine::ChangeSet::new(vec![
            Change::new(6, 9, "first"),
            Change::new(20, 20, "*"),
        ]));
        s.update(&new);
        assert_eq!(s.sexp(), Syntax::new(&new).sexp());
    }

    #[test]
    fn regions_split_where_parsing_alone_is_the_same() {
        let starts = |t: &str| {
            region_starts(&Buffer::new(t))
                .into_iter()
                .map(|(l, _)| l)
                .collect::<Vec<_>>()
        };
        assert_eq!(starts("a\n\nb\n\nc"), [0, 2, 4]);
        assert_eq!(starts("- a\n\n  b\n"), [0], "a list item continued");
        assert_eq!(
            starts("```\nx\n\ny\n```\n\nz"),
            [0, 6],
            "not inside a fence"
        );
        assert_eq!(
            starts("---\na: 1\n\nb: 2\n---\n\nz"),
            [0, 6],
            "not inside frontmatter"
        );
    }

    /// The note parsed as one region, as the regions must parse.
    fn whole(buf: &Buffer) -> Markdown {
        let mut parser = parser(&tree_sitter_md::LANGUAGE.into());
        let tree = parse_at(&mut parser, buf, 0, buf.len());
        Markdown {
            parser,
            regions: vec![Region {
                line: 0,
                start: 0,
                end: buf.len(),
                hash: 0,
                tree,
            }],
        }
    }

    #[test]
    fn html_blocks_over_blank_lines_are_one_region() {
        let starts = |t: &str| {
            region_starts(&Buffer::new(t))
                .into_iter()
                .map(|(l, _)| l)
                .collect::<Vec<_>>()
        };
        assert_eq!(starts("<!--\n\nx\n\n-->\n\nz"), [0, 6]);
        assert_eq!(starts("<pre>\n\ny\n</pre>\n\nz"), [0, 5]);
        assert_eq!(starts("<!-- one line -->\n\nz"), [0, 2], "closed at once");
        assert_eq!(starts("<div>\n\nz"), [0, 2], "kind 6 ends at a blank line");
        let text = "<!--\n\n# not a heading\n\n-->\n\n# Heading\n";
        let buf = Buffer::new(text);
        assert_eq!(
            Syntax::new(&buf).runs(&buf, 0, buf.len()),
            whole(&buf).runs(&buf, 0, buf.len())
        );
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(300))]

        /// Cutting the note into regions colours it as one parse would.
        #[test]
        fn regions_colour_like_one_parse(
            lines in proptest::collection::vec(proptest::sample::select(vec![
                "", "", "text *em* `code`", "# Heading", "- item", "  indented",
                "1. one", "> quote", "```", "~~~", "<!--", "-->", "<pre>",
                "</pre>", "---", "| a | b |", "[[link]] #tag", "<div>",
            ]), 0..24),
        ) {
            let text = lines.join("\n");
            let buf = Buffer::new(&text);
            proptest::prop_assert_eq!(
                Syntax::new(&buf).runs(&buf, 0, buf.len()),
                whole(&buf).runs(&buf, 0, buf.len()),
                "{:?}", text
            );
        }
    }

    #[test]
    fn chunks_follow_blocks() {
        let buf = Buffer::new("# A\npara\n\n- x\n- y\n\n```\ncode\n```\n");
        let s = Syntax::new(&buf);
        let starts = s.chunk_starts(&buf);
        assert_eq!(starts[0], 0);
        assert!(
            starts.contains(&1) && starts.contains(&3) && starts.contains(&6),
            "{starts:?}"
        );
    }
}
