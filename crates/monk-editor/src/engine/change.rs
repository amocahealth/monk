//! A set of changes made at once (one per cursor), and how positions move
//! through it.

use super::buffer::Buffer;
use crate::Change;

/// Which side of text inserted exactly at a position the position ends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assoc {
    /// Before the inserted text.
    Before,
    /// After it.
    After,
}

/// Changes against one text: sorted, not overlapping, no no-ops.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeSet(Vec<Change>);

impl ChangeSet {
    /// Sort `changes` and drop the ones that change nothing. Changes that
    /// overlap are merged into one: the later one's text is kept after
    /// the earlier one's.
    #[must_use]
    pub fn new(mut changes: Vec<Change>) -> ChangeSet {
        changes.retain(|c| c.from < c.to || !c.insert.is_empty());
        changes.sort_by_key(|c| (c.from, c.to));
        let mut out: Vec<Change> = Vec::with_capacity(changes.len());
        for c in changes {
            match out.last_mut() {
                Some(last) if c.from < last.to => {
                    last.to = last.to.max(c.to);
                    last.insert.push_str(&c.insert);
                }
                _ => out.push(c),
            }
        }
        ChangeSet(out)
    }

    /// Just `change` (none if it changes nothing).
    #[must_use]
    pub fn single(change: Change) -> ChangeSet {
        ChangeSet::new(vec![change])
    }

    /// It changes nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The changes, sorted and apart, against the text before.
    pub fn changes(&self) -> &[Change] {
        &self.0
    }

    /// Where `pos` (in the text before) is in the text after.
    #[must_use]
    pub fn map_pos(&self, pos: usize, assoc: Assoc) -> usize {
        let mut delta: isize = 0;
        for c in &self.0 {
            if pos < c.from || (pos == c.from && c.from == c.to && assoc == Assoc::Before) {
                break;
            }
            let start = c.from.saturating_add_signed(delta);
            if pos == c.from && c.from == c.to {
                return start + c.insert.len();
            }
            if pos < c.to {
                return match assoc {
                    Assoc::Before => start,
                    Assoc::After => start + c.insert.len(),
                };
            }
            if pos == c.to {
                return start + c.insert.len();
            }
            delta += c.insert.len() as isize - (c.to - c.from) as isize;
        }
        pos.saturating_add_signed(delta)
    }

    /// The changes that undo these, against the text after them. `old`
    /// is the text before.
    #[must_use]
    pub fn invert(&self, old: &Buffer) -> ChangeSet {
        let mut delta: isize = 0;
        let mut out = Vec::with_capacity(self.0.len());
        for c in &self.0 {
            let from = c.from.saturating_add_signed(delta);
            out.push(Change::new(
                from,
                from + c.insert.len(),
                old.slice(c.from, c.to),
            ));
            delta += c.insert.len() as isize - (c.to - c.from) as isize;
        }
        ChangeSet(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply_changes;

    #[test]
    fn positions_map_through_changes() {
        // "hello world" -> "HEY world!"
        let cs = ChangeSet::new(vec![Change::new(11, 11, "!"), Change::new(0, 5, "HEY")]);
        assert_eq!(cs.map_pos(0, Assoc::Before), 0);
        assert_eq!(cs.map_pos(2, Assoc::Before), 0);
        assert_eq!(cs.map_pos(2, Assoc::After), 3);
        assert_eq!(cs.map_pos(5, Assoc::Before), 3);
        assert_eq!(cs.map_pos(6, Assoc::Before), 4);
        assert_eq!(cs.map_pos(11, Assoc::Before), 9);
        assert_eq!(cs.map_pos(11, Assoc::After), 10);
    }

    #[test]
    fn inverse_restores_the_text() {
        let text = "one two three";
        let cs = ChangeSet::new(vec![Change::new(4, 7, "2"), Change::new(0, 0, ">")]);
        let after = apply_changes(text, cs.changes());
        assert_eq!(after, ">one 2 three");
        let inv = cs.invert(&Buffer::new(text));
        assert_eq!(apply_changes(&after, inv.changes()), text);
    }

    #[test]
    fn no_ops_drop_and_overlaps_merge() {
        let cs = ChangeSet::new(vec![
            Change::new(3, 3, ""),
            Change::new(0, 2, "a"),
            Change::new(1, 4, "b"),
        ]);
        assert_eq!(cs.changes(), [Change::new(0, 4, "ab")]);
    }
}
