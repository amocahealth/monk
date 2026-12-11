//! The completion list under the caret: the items a language server (or a
//! snippet file) offered, filtered fuzzily by what is typed after the place
//! they were asked for, best first, with one selected. What an item
//! inserts is the host's: this keeps only what the list shows.

use crate::fuzzy::fuzzy_score;

/// At most this many items are shown.
pub const SHOWN: usize = 60;

/// One item, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Item {
    /// Its label.
    pub label: String,
    /// More about it (a type, a signature), shown dim.
    pub detail: Option<String>,
    /// Its kind, short (`fn`, `struct`).
    pub kind: Option<&'static str>,
    /// What typing is matched against.
    pub filter: String,
    /// Its place before anything is typed.
    pub sort: String,
    /// Selected first, before anything is typed.
    pub preselect: bool,
    /// Drawn struck through.
    pub deprecated: bool,
}

/// The list.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    items: Vec<Item>,
    /// Where the typed word starts: the query is the text from here to
    /// the caret.
    pub anchor: usize,
    /// The query the list is filtered by.
    pub query: String,
    shown: Vec<usize>,
    selected: usize,
}

impl Popup {
    /// A list of `items` for the word starting at `anchor`, filtered by
    /// `query` (what is typed of it already).
    pub fn new(items: Vec<Item>, anchor: usize, query: &str) -> Popup {
        let mut p = Popup {
            items,
            anchor,
            query: String::new(),
            shown: Vec::new(),
            selected: 0,
        };
        p.filter(query);
        p
    }

    /// Filter by `query`: fuzzy matches, best first; the server's order
    /// when nothing is typed.
    pub fn filter(&mut self, query: &str) {
        self.query = query.to_owned();
        let mut scored: Vec<(f64, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                if query.is_empty() {
                    return Some((0.0, i));
                }
                let s = fuzzy_score(query, &it.filter)?;
                // A label that starts with the query, as typed, first.
                let bonus = if it.filter.starts_with(query) {
                    1.0
                } else {
                    0.0
                };
                Some((s + bonus, i))
            })
            .collect();
        scored.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| self.items[a.1].sort.cmp(&self.items[b.1].sort))
                .then_with(|| {
                    self.items[a.1]
                        .label
                        .len()
                        .cmp(&self.items[b.1].label.len())
                })
        });
        self.shown = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = if query.is_empty() {
            self.shown
                .iter()
                .position(|&i| self.items[i].preselect)
                .unwrap_or(0)
        } else {
            0
        };
    }

    /// Nothing matches.
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The items shown, in order, with their index in the list given.
    pub fn shown(&self) -> impl Iterator<Item = (usize, &Item)> {
        self.shown.iter().take(SHOWN).map(|&i| (i, &self.items[i]))
    }

    /// Where the selected item is among those shown.
    pub fn selected_row(&self) -> usize {
        self.selected
    }

    /// The selected item's index in the list given.
    pub fn selected(&self) -> Option<usize> {
        self.shown.get(self.selected).copied()
    }

    /// Select `by` rows down (up when negative), wrapping around.
    pub fn move_by(&mut self, by: isize) {
        let n = self.shown.len().min(SHOWN);
        if n == 0 {
            return;
        }
        self.selected = (self.selected as isize + by).rem_euclid(n as isize) as usize;
    }

    /// Select row `row` of those shown.
    pub fn select_row(&mut self, row: usize) {
        if row < self.shown.len().min(SHOWN) {
            self.selected = row;
        }
    }
}

/// A piece of a language server's Markdown (hover, documentation), drawn
/// as text: code blocks apart, rules as separators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocBlock {
    /// Code, with its language if the fence named one.
    Code(String),
    /// A paragraph of prose (inline Markdown kept as it is).
    Text(String),
    /// A horizontal rule.
    Rule,
}

/// Split `md` into blocks.
pub fn doc_blocks(md: &str) -> Vec<DocBlock> {
    let mut out = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let mut code: Option<Vec<&str>> = None;
    let flush = |para: &mut Vec<&str>, out: &mut Vec<DocBlock>| {
        if !para.is_empty() {
            out.push(DocBlock::Text(para.join("\n")));
            para.clear();
        }
    };
    for line in md.lines() {
        let fence = line.trim_start().starts_with("```");
        match code.as_mut() {
            Some(lines) if fence => {
                out.push(DocBlock::Code(lines.join("\n")));
                code = None;
            }
            Some(lines) => lines.push(line),
            None if fence => {
                flush(&mut para, &mut out);
                code = Some(Vec::new());
            }
            None if line.trim().is_empty() => flush(&mut para, &mut out),
            None if matches!(line.trim(), "---" | "***" | "___") => {
                flush(&mut para, &mut out);
                out.push(DocBlock::Rule);
            }
            None => para.push(line),
        }
    }
    if let Some(lines) = code {
        out.push(DocBlock::Code(lines.join("\n")));
    }
    flush(&mut para, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, sort: &str) -> Item {
        Item {
            label: label.into(),
            filter: label.into(),
            sort: sort.into(),
            ..Item::default()
        }
    }

    #[test]
    fn typing_filters_fuzzily_and_keeps_the_server_order_otherwise() {
        let items = vec![
            item("to_string", "b"),
            item("as_str", "a"),
            item("trim_start", "c"),
            item("len", "d"),
        ];
        let mut p = Popup::new(items, 10, "");
        let labels = |p: &Popup| p.shown().map(|(_, i)| i.label.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&p), ["as_str", "to_string", "trim_start", "len"]);
        p.filter("ts");
        assert_eq!(labels(&p)[..2], ["to_string", "trim_start"]);
        assert!(!labels(&p).contains(&"len".to_owned()));
        p.filter("len");
        assert_eq!(p.selected(), Some(3));
        p.filter("zzz");
        assert!(p.is_empty());
        assert_eq!(p.selected(), None);
    }

    #[test]
    fn selection_wraps_and_preselect_wins() {
        let mut items = vec![item("a", "1"), item("b", "2"), item("c", "3")];
        items[1].preselect = true;
        let mut p = Popup::new(items, 0, "");
        assert_eq!(p.selected(), Some(1));
        p.move_by(1);
        p.move_by(1);
        assert_eq!(p.selected(), Some(0), "wraps");
        p.move_by(-1);
        assert_eq!(p.selected_row(), 2);
        p.select_row(1);
        assert_eq!(p.selected(), Some(1));
    }

    #[test]
    fn documentation_splits_into_code_prose_and_rules() {
        let md = "```rust\nfn helper() -> u8\n```\n\n---\n\nThe `helper`.\nMore.\n\nNext.\n```\nunclosed";
        assert_eq!(
            doc_blocks(md),
            vec![
                DocBlock::Code("fn helper() -> u8".into()),
                DocBlock::Rule,
                DocBlock::Text("The `helper`.\nMore.".into()),
                DocBlock::Text("Next.".into()),
                DocBlock::Code("unclosed".into()),
            ]
        );
    }
}
