//! The table editor's model: a GFM table block as a grid of cells. Grid
//! operations (cells, rows, columns, alignment) mark it changed, and only a
//! changed table is written back, padded so its columns line up. An
//! unchanged table gives back its source byte for byte.
//!
//! Cells hold their Markdown source. A cell cannot hold a line break, and
//! a `|` in it is escaped (`\|`), as GFM requires.

use crate::Change;
use crate::blocks::Block;

/// A column's alignment, from the delimiter row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    /// `---`.
    #[default]
    None,
    /// `:---`.
    Left,
    /// `:---:`.
    Center,
    /// `---:`.
    Right,
}

impl Align {
    /// The alignment a toolbar button steps to: none, left, center, right.
    pub fn next(self) -> Align {
        match self {
            Align::None => Align::Left,
            Align::Left => Align::Center,
            Align::Center => Align::Right,
            Align::Right => Align::None,
        }
    }

    /// For a cell's `text-align`.
    pub fn css(self) -> &'static str {
        match self {
            Align::None | Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        }
    }
}

/// A table block as a grid of cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The header cells.
    pub header: Vec<String>,
    /// Each column's alignment.
    pub align: Vec<Align>,
    /// The body rows, each as wide as the header.
    pub rows: Vec<Vec<String>>,
    /// The text the table was read from, returned while nothing changed.
    source: String,
    changed: bool,
    /// The line ending of the source.
    crlf: bool,
    /// The source ends with a line break.
    trailing_newline: bool,
}

/// A cell: `row` `None` is the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// Body row, from 0; `None` for the header.
    pub row: Option<usize>,
    /// Column, from 0.
    pub col: usize,
}

impl Table {
    /// Read a table block (its header line, delimiter line and rows).
    /// `None` when the text is not a GFM table.
    pub fn parse(src: &str) -> Option<Table> {
        let mut lines = src.lines();
        let header = split_row(lines.next()?)?;
        let align = lines.next().and_then(delimiter_row)?;
        if align.len() != header.len() {
            return None;
        }
        let width = header.len();
        let rows = lines
            .take_while(|l| !l.trim().is_empty())
            .map(|l| {
                let mut cells = split_row(l).unwrap_or_else(|| vec![l.trim().to_owned()]);
                cells.resize(width, String::new());
                cells
            })
            .collect();
        Some(Table {
            header,
            align,
            rows,
            source: src.to_owned(),
            changed: false,
            crlf: src.contains("\r\n"),
            trailing_newline: src.ends_with('\n'),
        })
    }

    /// The number of columns.
    pub fn columns(&self) -> usize {
        self.header.len()
    }

    /// Whether a grid operation changed the table since it was read.
    pub fn is_changed(&self) -> bool {
        self.changed
    }

    /// A cell's Markdown source; `None` outside the table.
    pub fn cell(&self, at: Cell) -> Option<&str> {
        match at.row {
            None => self.header.get(at.col),
            Some(r) => self.rows.get(r).and_then(|row| row.get(at.col)),
        }
        .map(String::as_str)
    }

    /// Put `text` in a cell: line breaks become spaces and bare `|` are
    /// escaped. Returns false for a cell outside the table.
    pub fn set_cell(&mut self, at: Cell, text: &str) -> bool {
        let clean = clean_cell(text);
        let slot = match at.row {
            None => self.header.get_mut(at.col),
            Some(r) => self.rows.get_mut(r).and_then(|row| row.get_mut(at.col)),
        };
        match slot {
            Some(s) => {
                if *s != clean {
                    *s = clean;
                    self.changed = true;
                }
                true
            }
            None => false,
        }
    }

    /// An empty row before row `at` (`rows.len()` appends).
    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.columns()]);
        self.changed = true;
    }

    /// Remove row `at`. False when there is no such row.
    pub fn remove_row(&mut self, at: usize) -> bool {
        if at >= self.rows.len() {
            return false;
        }
        self.rows.remove(at);
        self.changed = true;
        true
    }

    /// Move row `at` one up or down. False when it cannot move.
    pub fn move_row(&mut self, at: usize, up: bool) -> bool {
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        match to.filter(|t| *t < self.rows.len() && at < self.rows.len()) {
            Some(t) => {
                self.rows.swap(at, t);
                self.changed = true;
                true
            }
            None => false,
        }
    }

    /// An empty column before column `at` (`columns()` appends).
    pub fn insert_col(&mut self, at: usize) {
        let at = at.min(self.columns());
        self.header.insert(at, String::new());
        self.align.insert(at, Align::None);
        for r in &mut self.rows {
            r.insert(at, String::new());
        }
        self.changed = true;
    }

    /// Remove column `at`; the last column stays.
    pub fn remove_col(&mut self, at: usize) -> bool {
        if at >= self.columns() || self.columns() == 1 {
            return false;
        }
        self.header.remove(at);
        self.align.remove(at);
        for r in &mut self.rows {
            r.remove(at);
        }
        self.changed = true;
        true
    }

    /// Move column `at` one left or right.
    pub fn move_col(&mut self, at: usize, left: bool) -> bool {
        let to = if left {
            at.checked_sub(1)
        } else {
            Some(at + 1)
        };
        match to.filter(|t| *t < self.columns() && at < self.columns()) {
            Some(t) => {
                self.header.swap(at, t);
                self.align.swap(at, t);
                for r in &mut self.rows {
                    r.swap(at, t);
                }
                self.changed = true;
                true
            }
            None => false,
        }
    }

    /// Set column `col`'s alignment. False when there is no such column.
    pub fn set_align(&mut self, col: usize, align: Align) -> bool {
        match self.align.get_mut(col) {
            Some(a) => {
                if *a != align {
                    *a = align;
                    self.changed = true;
                }
                true
            }
            None => false,
        }
    }

    /// The table as Markdown: its source while unchanged, else padded so
    /// the columns line up.
    pub fn to_markdown(&self) -> String {
        if !self.changed {
            return self.source.clone();
        }
        let width = |c: usize| {
            let cells = std::iter::once(&self.header[c]).chain(self.rows.iter().map(|r| &r[c]));
            cells.map(|s| s.chars().count()).max().unwrap_or(0).max(3)
        };
        let widths: Vec<usize> = (0..self.columns()).map(width).collect();
        let row = |cells: &[String]| {
            let inner: Vec<String> = cells
                .iter()
                .zip(&widths)
                .map(|(c, w)| format!("{c}{}", " ".repeat(w - c.chars().count())))
                .collect();
            format!("| {} |", inner.join(" | "))
        };
        let delim: Vec<String> = self
            .align
            .iter()
            .zip(&widths)
            .map(|(a, w)| match a {
                Align::None => "-".repeat(*w),
                Align::Left => format!(":{}", "-".repeat(w - 1)),
                Align::Right => format!("{}:", "-".repeat(w - 1)),
                Align::Center => format!(":{}:", "-".repeat(w - 2)),
            })
            .collect();
        let mut lines = vec![row(&self.header), format!("| {} |", delim.join(" | "))];
        lines.extend(self.rows.iter().map(|r| row(r)));
        let nl = if self.crlf { "\r\n" } else { "\n" };
        let mut out = lines.join(nl);
        if self.trailing_newline {
            out.push_str(nl);
        }
        out
    }

    /// The change that writes this table over `block` of `text`, or `None`
    /// when nothing changed.
    pub fn change(&self, block: &Block) -> Option<Change> {
        self.changed
            .then(|| Change::new(block.from, block.to, self.to_markdown()))
    }
}

/// A new table with `cols` columns and `rows` empty rows.
pub fn new_table(cols: usize, rows: usize) -> String {
    let cols = cols.max(1);
    Table {
        header: (1..=cols).map(|i| format!("Column {i}")).collect(),
        align: vec![Align::None; cols],
        rows: vec![vec![String::new(); cols]; rows],
        source: String::new(),
        changed: true,
        crlf: false,
        trailing_newline: true,
    }
    .to_markdown()
}

/// The cells of a row, split on bare `|`. Leading and trailing pipes are
/// optional. `None` for a line with no pipe at all.
fn split_row(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    if !t.contains('|') {
        return None;
    }
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for ch in t.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
        } else if ch == '\\' {
            cur.push(ch);
            escaped = true;
        } else if ch == '|' {
            cells.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur);
    if t.starts_with('|') {
        cells.remove(0);
    }
    if t.ends_with('|') && !t.ends_with("\\|") {
        cells.pop();
    }
    Some(cells.into_iter().map(|c| c.trim().to_owned()).collect())
}

fn delimiter_row(line: &str) -> Option<Vec<Align>> {
    split_row(line)?
        .iter()
        .map(|c| {
            let left = c.starts_with(':');
            let right = c.ends_with(':');
            let dashes = c.trim_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                (false, false) => Align::None,
            })
        })
        .collect()
}

fn clean_cell(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let mut out = String::with_capacity(flat.len());
    let mut escaped = false;
    for ch in flat.trim().chars() {
        if ch == '|' && !escaped {
            out.push('\\');
        }
        escaped = ch == '\\' && !escaped;
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks_of;

    const SRC: &str = "| Book | Rating |\n|:-----|-------:|\n| Dune | 5 |\n| `a|b` \\| x | 4 |\n";

    #[test]
    fn reads_cells_and_alignment() {
        let t = Table::parse(SRC).unwrap();
        assert_eq!(t.header, ["Book", "Rating"]);
        assert_eq!(t.align, [Align::Left, Align::Right]);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[1][0], "`a", "GFM splits on bare pipes, even in code");
        assert!(Table::parse("just text\n").is_none());
        assert!(Table::parse("| a | b |\n| - |\n").is_none(), "column count");
        assert!(Table::parse("| a |\n| x |\n").is_none(), "no delimiter");
        // Short rows are filled, long ones cut.
        let t = Table::parse("a | b\n--|--\n1\n1 | 2 | 3\n").unwrap();
        assert_eq!(t.rows, [vec!["1", ""], vec!["1", "2"]]);
    }

    #[test]
    fn unchanged_tables_round_trip_byte_for_byte() {
        for src in [
            SRC,
            "a|b\n-|-\n1|2",
            "| x |\r\n| --- |\r\n| y |\r\n",
            "|  odd   spacing |b|\n|:-:|---|\n|  1 |2|\n",
        ] {
            let t = Table::parse(src).unwrap();
            assert_eq!(t.to_markdown(), src);
            let mut same = t.clone();
            same.set_cell(Cell { row: None, col: 0 }, &t.header[0].clone());
            assert!(!same.is_changed(), "setting a cell to itself is no change");
        }
    }

    #[test]
    fn grid_edits_line_up_the_columns() {
        let mut t = Table::parse("| Book | Rating |\n|:--|--:|\n| Dune | 5 |\n").unwrap();
        assert!(t.set_cell(
            Cell {
                row: Some(0),
                col: 0
            },
            "Dune\nMessiah | 2"
        ));
        t.insert_row(1);
        t.set_cell(
            Cell {
                row: Some(1),
                col: 0,
            },
            "Hyperion",
        );
        t.insert_col(2);
        t.set_cell(Cell { row: None, col: 2 }, "Year");
        t.set_align(2, Align::Center);
        assert_eq!(
            t.to_markdown(),
            "| Book              | Rating | Year |\n\
             | :---------------- | -----: | :--: |\n\
             | Dune Messiah \\| 2 | 5      |      |\n\
             | Hyperion          |        |      |\n"
        );
        // And it reads back as the same grid.
        let again = Table::parse(&t.to_markdown()).unwrap();
        assert_eq!(
            (again.header, again.rows),
            (t.header.clone(), t.rows.clone())
        );

        assert!(t.move_col(2, true));
        assert_eq!(t.header, ["Book", "Year", "Rating"]);
        assert!(!t.move_col(0, true));
        assert!(t.move_row(1, true));
        assert_eq!(t.rows[0][0], "Hyperion");
        assert!(!t.move_row(1, false));
        assert!(t.remove_row(0) && !t.remove_row(5));
        assert!(t.remove_col(1) && t.remove_col(0));
        assert!(!t.remove_col(0), "the last column stays");
        assert!(!t.set_cell(
            Cell {
                row: Some(9),
                col: 0
            },
            "x"
        ));
    }

    #[test]
    fn a_table_block_is_rewritten_in_place() {
        let text = "# Reading\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter.\n";
        let blocks = blocks_of(text);
        let block = blocks
            .iter()
            .find(|b| b.text(text).starts_with('|'))
            .unwrap();
        let mut t = Table::parse(block.text(text)).unwrap();
        assert_eq!(t.change(block), None);
        t.set_cell(
            Cell {
                row: Some(0),
                col: 1,
            },
            "two",
        );
        let out = t.change(block).unwrap().apply(text);
        assert!(out.starts_with("# Reading\n\n| a   | b   |\n"), "{out}");
        assert!(out.contains("| 1   | two |"), "{out}");
        assert!(out.ends_with("\n\nAfter.\n"), "{out}");
    }

    #[test]
    fn new_tables_are_valid() {
        let src = new_table(2, 1);
        let t = Table::parse(&src).unwrap();
        assert_eq!(t.columns(), 2);
        assert_eq!(t.rows.len(), 1);
        assert_eq!(new_table(0, 0).lines().count(), 2);
    }
}
