//! Blocks over Markdown: the units the drag handles move. A block is a
//! top-level element (paragraph, heading, code block, quote, table, rule)
//! or one top-level list item with everything nested under it. The file
//! stays plain Markdown; blocks are only a way of looking at it.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::{Change, minimal_change};

/// What kind of Markdown element a block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockType {
    /// A heading, with its level (1 to 6).
    Heading(u8),
    /// A paragraph.
    Paragraph,
    /// One top-level list item, with what is nested under it.
    ListItem,
    /// A block quote or callout.
    Quote,
    /// A fenced or indented code block.
    Code,
    /// A GFM table.
    Table,
    /// A horizontal rule.
    Rule,
    /// An HTML block, or a top-level `$$` math block.
    Html,
    /// A footnote definition (`[^1]: ...`).
    Footnote,
}

/// One block of a note: a range of whole lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Block {
    /// Start of the block's first line.
    pub from: usize,
    /// End of the block's last line (before its newline).
    pub to: usize,
    /// What element it is.
    pub kind: BlockType,
}

impl Block {
    /// The block's source in `text`, the note it came from.
    pub fn text<'t>(&self, text: &'t str) -> &'t str {
        &text[self.from..self.to]
    }
}

/// Markdown options shared by block splitting and rendering.
pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS
}

/// Where the YAML frontmatter ends (after its closing line and newline),
/// or 0 when the note has none. The note must start with `---`, and a
/// `---` or `...` line closes it; without a closing line there is no
/// frontmatter (the `---` is a rule).
pub fn frontmatter_end(text: &str) -> usize {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    fn bare<'a>(l: &&'a str) -> &'a str {
        l.trim_end_matches(['\n', '\r'])
    }
    if lines.first().map(bare) != Some("---") {
        return 0;
    }
    match lines[1..].split_once(|l| matches!(bare(l), "---" | "...")) {
        Some((inside, _)) => lines[..inside.len() + 2].iter().map(|l| l.len()).sum(),
        None => 0,
    }
}

/// Blocks of a document, in order. Frontmatter is never a block.
pub fn blocks_of(text: &str) -> Vec<Block> {
    let base = frontmatter_end(text);
    let body = &text[base..];
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_list = false;
    for (event, range) in Parser::new_ext(body, options()).into_offset_iter() {
        let (from, to) = (base + range.start, base + range.end);
        match event {
            Event::Start(tag) => {
                let kind = match &tag {
                    Tag::Heading { level, .. } => Some(BlockType::Heading(*level as u8)),
                    Tag::Paragraph => Some(BlockType::Paragraph),
                    Tag::BlockQuote(_) => Some(BlockType::Quote),
                    Tag::CodeBlock(_) => Some(BlockType::Code),
                    Tag::Table(_) => Some(BlockType::Table),
                    Tag::HtmlBlock => Some(BlockType::Html),
                    Tag::FootnoteDefinition(_) => Some(BlockType::Footnote),
                    _ => None,
                };
                match (depth, &tag) {
                    (0, Tag::List(_)) => in_list = true,
                    (1, Tag::Item) if in_list => {
                        push(text, &mut out, from, to, BlockType::ListItem)
                    }
                    (0, _) if let Some(kind) = kind => push(text, &mut out, from, to, kind),
                    _ => {}
                }
                depth += 1;
            }
            Event::End(end) => {
                depth -= 1;
                if depth == 0 && matches!(end, TagEnd::List(_)) {
                    in_list = false;
                }
            }
            Event::Rule if depth == 0 => push(text, &mut out, from, to, BlockType::Rule),
            Event::DisplayMath(_) | Event::Html(_) if depth == 0 => {
                push(text, &mut out, from, to, BlockType::Html)
            }
            _ => {}
        }
    }
    out
}

fn push(text: &str, out: &mut Vec<Block>, from: usize, to: usize, kind: BlockType) {
    // A node's end can sit at the start of the next line; keep its last line.
    let end = from + text[from..to].trim_end_matches(['\n', '\r']).len();
    out.push(Block {
        from: line_start(text, from),
        to: line_end(text, end),
        kind,
    });
}

fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}

/// The result of [`move_block`]: one change, and where the moved block
/// starts afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The edit that moves the block.
    pub change: Change,
    /// Where the block starts once `change` is applied.
    pub new_from: usize,
}

/// Move `block` so it lands where `dest` starts (the start of another
/// block, or `text.len()` for "at the end"). `dest_kind` is the type of the
/// block at `dest`, if any. List items next to list items stay tight; other
/// blocks are kept apart by one blank line. `None` when nothing moves.
pub fn move_block(
    text: &str,
    block: &Block,
    dest: usize,
    dest_kind: Option<BlockType>,
) -> Option<Moved> {
    if (block.from..=block.to + 1).contains(&dest) {
        return None;
    }
    let body = block.text(text);
    let has_nl = text[block.to..].starts_with('\n');
    let is_item = block.kind == BlockType::ListItem;
    let tight = is_item && dest_kind == Some(BlockType::ListItem);
    let ends_nl = text.ends_with('\n');

    // 1. Take the block out, with its newline and one blank line after it.
    let mut before = &text[..block.from];
    let mut after = &text[block.to + usize::from(has_nl)..];
    if !has_nl {
        before = before.trim_end_matches('\n');
    } else if !is_item {
        after = after.trim_prefix('\n');
    }
    // Nothing left after it: drop the blank line that separated it.
    let rest = if after.trim().is_empty() {
        let kept = before.trim_end_matches('\n');
        let nl = if !before.trim().is_empty() && ends_nl {
            "\n"
        } else {
            ""
        };
        format!("{kept}{nl}")
    } else {
        format!("{before}{after}")
    };
    let removed = text.len() - rest.len();
    let at = if dest <= block.from {
        dest
    } else {
        dest - removed
    };

    // 2. Put it back at the destination.
    let (next, new_from) = if at >= rest.len() {
        let trimmed = rest.trim_end_matches('\n');
        let sep = match trimmed {
            "" => "",
            t if is_item && last_line_is_list_item(t) => "\n",
            _ => "\n\n",
        };
        let nl = if ends_nl { "\n" } else { "" };
        (
            format!("{trimmed}{sep}{body}{nl}"),
            trimmed.len() + sep.len(),
        )
    } else {
        let sep = if tight { "\n" } else { "\n\n" };
        (format!("{}{body}{sep}{}", &rest[..at], &rest[at..]), at)
    };
    Some(Moved {
        change: minimal_change(text, &next),
        new_from,
    })
}

fn last_line_is_list_item(text: &str) -> bool {
    let line = text.rsplit('\n').next().unwrap_or(text);
    list_marker_len(line.trim_start()).is_some()
}

/// Length of a list marker plus the whitespace after it (`- `, `12. `), if
/// `line` starts with one.
pub(crate) fn list_marker_len(line: &str) -> Option<usize> {
    let mut chars = line.char_indices().peekable();
    let marker_end = match chars.next()? {
        (_, '-' | '*' | '+') => 1,
        (_, c) if c.is_ascii_digit() => {
            while chars.next_if(|(_, c)| c.is_ascii_digit()).is_some() {}
            let (i, _) = chars.next_if(|(_, c)| matches!(c, '.' | ')'))?;
            i + 1
        }
        _ => return None,
    };
    let rest = &line[marker_end..];
    let space = rest.len() - rest.trim_start().len();
    (space > 0).then_some(marker_end + space)
}

/// Move the block at `index` one place up (`-1`) or down (`+1`).
pub fn move_by(text: &str, blocks: &[Block], index: usize, up: bool) -> Option<Moved> {
    let block = blocks.get(index)?;
    let target = if up {
        Some(blocks.get(index.checked_sub(1)?)?)
    } else {
        // Down: land before the block after next, or at the end.
        blocks.get(index + 1)?;
        blocks.get(index + 2)
    };
    let dest = target.map_or(text.len(), |b| b.from);
    move_block(text, block, dest, target.map(|b| b.kind))
}

/// A copy of the block right after it, one blank line apart.
pub fn duplicate(text: &str, block: &Block) -> Change {
    Change::new(block.to, block.to, format!("\n\n{}", block.text(text)))
}

/// Remove the block and its newline.
pub fn delete(text: &str, block: &Block) -> Change {
    let to = if text[block.to..].starts_with('\n') {
        block.to + 1
    } else {
        block.to
    };
    Change::new(block.from, to, "")
}

/// Flip the task box whose `[` is at `bracket`: `[ ]` <-> `[x]`.
pub fn toggle_task(text: &str, bracket: usize) -> Option<Change> {
    let mut checked = match text.get(bracket..bracket + 3)? {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    checked.toggle();
    Some(Change::new(
        bracket + 1,
        bracket + 2,
        if checked { "x" } else { " " },
    ))
}

/// What "Turn into" can make of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// Plain text, markers removed.
    Paragraph,
    /// `# ` heading; lines are joined.
    H1,
    /// `## ` heading; lines are joined.
    H2,
    /// `### ` heading; lines are joined.
    H3,
    /// `- ` on each non-blank line.
    Bullet,
    /// `1. `, `2. `, ... on each non-blank line.
    Numbered,
    /// `- [ ] ` on each non-blank line.
    Todo,
    /// `> ` on each line.
    Quote,
    /// A fenced code block.
    Code,
}

impl BlockKind {
    /// Every kind with its menu label, in menu order.
    pub const ALL: [(BlockKind, &str); 9] = [
        (BlockKind::Paragraph, "text"),
        (BlockKind::H1, "heading 1"),
        (BlockKind::H2, "heading 2"),
        (BlockKind::H3, "heading 3"),
        (BlockKind::Bullet, "bulleted list"),
        (BlockKind::Numbered, "numbered list"),
        (BlockKind::Todo, "to-do"),
        (BlockKind::Quote, "quote"),
        (BlockKind::Code, "code"),
    ];
}

/// Strip a block marker (`# `, `- [ ] `, `- `, `1. `, `>`) from a line,
/// keeping its indentation.
fn strip_marker(line: &str) -> String {
    let rest = line.trim_start();
    let indent = &line[..line.len() - rest.len()];
    let after_ws = |s: &str| -> Option<String> {
        let t = s.trim_start();
        (t.len() < s.len()).then(|| t.to_owned())
    };
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    let stripped = if (1..=6).contains(&hashes) {
        after_ws(&rest[hashes..])
    } else if let Some(n) = list_marker_len(rest) {
        let after = &rest[n..];
        let task = ["[ ]", "[x]", "[X]"]
            .iter()
            .find_map(|b| after.strip_prefix(b))
            .filter(|_| rest.starts_with(['-', '*', '+']))
            .and_then(after_ws);
        Some(task.unwrap_or_else(|| after.to_owned()))
    } else {
        rest.strip_prefix('>')
            .map(|q| q.trim_prefix(' ').to_owned())
    };
    format!("{indent}{}", stripped.as_deref().unwrap_or(rest))
}

/// Rewrite a block's text as another kind, keeping its words.
pub fn turn_into(body: &str, kind: BlockKind) -> String {
    let unfenced;
    let body = if body.starts_with("```") || body.starts_with("~~~") {
        let lines: Vec<&str> = body.split('\n').collect();
        let closed = lines.len() > 1
            && lines
                .last()
                .is_some_and(|l| l.starts_with("```") || l.starts_with("~~~"));
        let end = if closed { lines.len() - 1 } else { lines.len() };
        unfenced = lines[1..end].join("\n");
        unfenced.as_str()
    } else {
        body
    };
    let lines: Vec<String> = body.split('\n').map(strip_marker).collect();
    let each = |f: &dyn Fn(usize, &str) -> String| -> String {
        lines
            .iter()
            .enumerate()
            .map(|(i, l)| f(i, l))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match kind {
        BlockKind::Paragraph => lines.join("\n"),
        BlockKind::H1 | BlockKind::H2 | BlockKind::H3 => {
            let level = match kind {
                BlockKind::H1 => 1,
                BlockKind::H2 => 2,
                _ => 3,
            };
            format!("{} {}", "#".repeat(level), lines.join(" ").trim())
        }
        BlockKind::Bullet => each(&|_, l| {
            if l.trim().is_empty() {
                l.to_owned()
            } else {
                format!("- {l}")
            }
        }),
        BlockKind::Numbered => each(&|i, l| {
            if l.trim().is_empty() {
                l.to_owned()
            } else {
                format!("{}. {l}", i + 1)
            }
        }),
        BlockKind::Todo => each(&|_, l| {
            if l.trim().is_empty() {
                l.to_owned()
            } else {
                format!("- [ ] {l}")
            }
        }),
        BlockKind::Quote => each(&|_, l| format!("> {l}").trim_end().to_owned()),
        BlockKind::Code => format!("```\n{}\n```", lines.join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;
    use crate::apply_changes;

    fn blocks(t: &str) -> Vec<(BlockType, &str)> {
        blocks_of(t).iter().map(|b| (b.kind, b.text(t))).collect()
    }

    /// Move block `which` before block `to` (or to the end), as a drag does.
    fn mv(t: &str, which: usize, to: Option<usize>) -> String {
        let bs = blocks_of(t);
        let dest = to.map_or(t.len(), |i| bs[i].from);
        match move_block(t, &bs[which], dest, to.map(|i| bs[i].kind)) {
            Some(m) => apply_changes(t, &[m.change]),
            None => t.to_owned(),
        }
    }

    #[test]
    fn frontmatter_is_never_a_block() {
        let t = "---\ntitle: x\ntags: [a]\n---\n# Head\n\nPara one\nstill one\n\n- a\n  - nested\n- b\n";
        assert_eq!(frontmatter_end(t), 27);
        assert_eq!(
            blocks(t),
            [
                (BlockType::Heading(1), "# Head"),
                (BlockType::Paragraph, "Para one\nstill one"),
                (BlockType::ListItem, "- a\n  - nested"),
                (BlockType::ListItem, "- b"),
            ]
        );
        // An unclosed `---` is a rule, not frontmatter.
        assert_eq!(frontmatter_end("---\nno end\n"), 0);
        assert_eq!(blocks("---\n\ntext")[0].0, BlockType::Rule);
    }

    #[test]
    fn every_block_type() {
        let t = "## H\n\n> q\n> more\n\n```rs\nx\n```\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n***\n\n1. one\n2. two\n\nlast";
        let kinds: Vec<BlockType> = blocks(t).into_iter().map(|b| b.0).collect();
        use BlockType::*;
        assert_eq!(
            kinds,
            [
                Heading(2),
                Quote,
                Code,
                Table,
                Rule,
                ListItem,
                ListItem,
                Paragraph
            ]
        );
    }

    #[test]
    fn moving_paragraphs_keeps_them_apart() {
        assert_eq!(mv("A\n\nB\n\nC\n", 2, Some(0)), "C\n\nA\n\nB\n");
        assert_eq!(mv("A\n\nB\n\nC\n", 0, None), "B\n\nC\n\nA\n");
        assert_eq!(mv("A\n\nB\n\nC", 0, Some(2)), "B\n\nA\n\nC");
        assert_eq!(mv("A\n\nB\n\nC", 2, Some(0)), "C\n\nA\n\nB");
    }

    #[test]
    fn moving_list_items_keeps_the_list_tight_with_children() {
        let t = "- a\n  - a1\n- b\n- c\n";
        assert_eq!(mv(t, 0, None), "- b\n- c\n- a\n  - a1\n");
        assert_eq!(mv(t, 2, Some(0)), "- c\n- a\n  - a1\n- b\n");
        assert_eq!(mv(t, 1, Some(0)), "- b\n- a\n  - a1\n- c\n");
    }

    #[test]
    fn moving_keeps_utf8_intact() {
        let t = "Ünïcödé\n\n日本語\n";
        assert_eq!(mv(t, 1, Some(0)), "日本語\n\nÜnïcödé\n");
    }

    #[test]
    fn dropping_a_block_onto_itself_does_nothing() {
        let t = "A\n\nB\n";
        let bs = blocks_of(t);
        assert_eq!(move_block(t, &bs[0], bs[0].from, None), None);
        assert_eq!(move_block(t, &bs[0], bs[0].to + 1, None), None);
    }

    #[test]
    fn move_up_and_down() {
        let t = "A\n\nB\n\nC\n";
        let bs = blocks_of(t);
        let up = move_by(t, &bs, 1, true).unwrap();
        assert_eq!(up.change.apply(t), "B\n\nA\n\nC\n");
        let down = move_by(t, &bs, 1, false).unwrap();
        assert_eq!(down.change.apply(t), "A\n\nC\n\nB\n");
        assert_matches!(move_by(t, &bs, 0, true), None);
        assert_matches!(move_by(t, &bs, 2, false), None);
    }

    #[test]
    fn duplicate_delete_toggle() {
        let t = "A\n\nB\n";
        let bs = blocks_of(t);
        assert_eq!(duplicate(t, &bs[0]).apply(t), "A\n\nA\n\nB\n");
        assert_eq!(delete(t, &bs[1]).apply(t), "A\n\n");
        let t = "- [ ] a\n- [x] b";
        assert_eq!(toggle_task(t, 2).unwrap().apply(t), "- [x] a\n- [x] b");
        assert_eq!(toggle_task(t, 10).unwrap().apply(t), "- [ ] a\n- [ ] b");
        assert_matches!(toggle_task(t, 0), None);
    }

    #[test]
    fn turn_into_keeps_the_words() {
        assert_eq!(turn_into("# Title", BlockKind::Todo), "- [ ] Title");
        assert_eq!(
            turn_into("- [x] done thing", BlockKind::H2),
            "## done thing"
        );
        assert_eq!(turn_into("one\ntwo", BlockKind::Numbered), "1. one\n2. two");
        assert_eq!(turn_into("> quoted", BlockKind::Paragraph), "quoted");
        assert_eq!(turn_into("```\ncode\n```", BlockKind::Quote), "> code");
        assert_eq!(turn_into("text", BlockKind::Code), "```\ntext\n```");
        assert_eq!(turn_into("#tag stays", BlockKind::Bullet), "- #tag stays");
        assert_eq!(turn_into("  - nested", BlockKind::Paragraph), "  nested");
    }
}
