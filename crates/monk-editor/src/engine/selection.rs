//! Cursors: each one a selection from `anchor` to `head` (equal for a
//! plain caret). There is always at least one; one of them is primary
//! (the one the view scrolls to and the IME follows).

use super::buffer::Buffer;
use super::change::{Assoc, ChangeSet};

/// One cursor: the text from `anchor` to `head`, a caret when they meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Where the selection started; it stays put when the head moves.
    pub anchor: usize,
    /// Where the caret is.
    pub head: usize,
    /// The column (in graphemes) Up and Down aim for, kept while moving
    /// through shorter lines.
    pub goal: Option<usize>,
}

impl Selection {
    /// A caret at `at`, nothing selected.
    pub fn caret(at: usize) -> Selection {
        Selection {
            anchor: at,
            head: at,
            goal: None,
        }
    }

    /// The text from `anchor` to `head`.
    pub fn new(anchor: usize, head: usize) -> Selection {
        Selection {
            anchor,
            head,
            goal: None,
        }
    }

    /// The selection's start, whichever end it is.
    pub fn from(&self) -> usize {
        self.anchor.min(self.head)
    }

    /// The selection's end, whichever end it is.
    pub fn to(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// A caret: nothing selected.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The head before the anchor.
    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// The same selection, aiming Up and Down at column `goal`.
    pub(crate) fn with_goal(mut self, goal: Option<usize>) -> Selection {
        self.goal = goal;
        self
    }

    /// The same range, with the head at `head`'s end.
    fn spanning(from: usize, to: usize, reversed: bool) -> Selection {
        if reversed {
            Selection::new(to, from)
        } else {
            Selection::new(from, to)
        }
    }
}

/// Every cursor: never none, sorted, never overlapping; one is primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selections {
    all: Vec<Selection>,
    primary: usize,
}

impl Selections {
    /// Just `sel`.
    pub fn single(sel: Selection) -> Selections {
        Selections {
            all: vec![sel],
            primary: 0,
        }
    }

    /// `all` (not empty) sorted and merged; `primary` indexes `all`.
    pub fn new(all: Vec<Selection>, primary: usize, buf: &Buffer) -> Selections {
        let mut s = if all.is_empty() {
            Selections::single(Selection::caret(0))
        } else {
            let primary = primary.min(all.len() - 1);
            Selections { all, primary }
        };
        s.normalize(buf);
        s
    }

    /// Every selection, sorted and apart.
    pub fn as_slice(&self) -> &[Selection] {
        &self.all
    }

    /// How many cursors there are (at least one).
    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// Always `false`: there is always a cursor.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// The cursor the view scrolls to and the input method follows.
    pub fn primary(&self) -> Selection {
        self.all[self.primary]
    }

    /// The primary's place in [`Selections::as_slice`].
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// Add `sel` as the new primary.
    pub fn push(&mut self, sel: Selection, buf: &Buffer) {
        self.all.push(sel);
        self.primary = self.all.len() - 1;
        self.normalize(buf);
    }

    /// Change every selection with `f`.
    #[must_use]
    pub fn map_each(&self, buf: &Buffer, mut f: impl FnMut(Selection) -> Selection) -> Selections {
        Selections::new(self.all.iter().map(|s| f(*s)).collect(), self.primary, buf)
    }

    /// Clamped to the text, on caret positions, sorted, and with
    /// overlapping ones (or two carets in one place) merged.
    pub fn normalize(&mut self, buf: &Buffer) {
        for s in &mut self.all {
            let goal = s.goal;
            *s = Selection::new(buf.clamp(s.anchor), buf.clamp(s.head));
            s.goal = goal;
        }
        let mut indexed: Vec<(usize, Selection)> = self.all.iter().copied().enumerate().collect();
        indexed.sort_by_key(|(_, s)| (s.from(), s.to()));
        let mut out: Vec<Selection> = Vec::with_capacity(indexed.len());
        let mut new_primary = 0;
        for (i, s) in indexed {
            if let Some(last) = out.last_mut() {
                let touching = s.from() == last.to() && (s.is_empty() || last.is_empty());
                if s.from() < last.to() || touching {
                    let reversed = last.reversed() || s.reversed();
                    *last = Selection::spanning(last.from(), last.to().max(s.to()), reversed);
                    if i == self.primary {
                        new_primary = out.len() - 1;
                    }
                    continue;
                }
            }
            if i == self.primary {
                new_primary = out.len();
            }
            out.push(s);
        }
        self.all = out;
        self.primary = new_primary;
    }

    /// Where the selections are after `cs` (made by someone else).
    #[must_use]
    pub fn map(&self, cs: &ChangeSet, buf: &Buffer) -> Selections {
        self.map_each(buf, |s| {
            if s.is_empty() {
                Selection::caret(cs.map_pos(s.head, Assoc::After))
            } else {
                let (from, to) = (
                    cs.map_pos(s.from(), Assoc::After),
                    cs.map_pos(s.to(), Assoc::Before),
                );
                Selection::spanning(from, to.max(from), s.reversed())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_selections_merge_and_keep_the_primary() {
        let buf = Buffer::new("0123456789");
        let s = Selections::new(
            vec![
                Selection::new(6, 8),
                Selection::caret(2),
                Selection::new(1, 4),
                Selection::caret(9),
                Selection::caret(9),
            ],
            1,
            &buf,
        );
        assert_eq!(
            s.as_slice(),
            [
                Selection::new(1, 4),
                Selection::new(6, 8),
                Selection::caret(9)
            ]
        );
        assert_eq!(s.primary_index(), 0, "the caret at 2 went into 1..4");
    }

    #[test]
    fn a_caret_touching_a_selection_merges_but_two_selections_do_not() {
        let buf = Buffer::new("0123456789");
        let s = Selections::new(vec![Selection::new(1, 3), Selection::caret(3)], 0, &buf);
        assert_eq!(s.len(), 1);
        let s = Selections::new(vec![Selection::new(1, 3), Selection::new(3, 5)], 0, &buf);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn selections_follow_changes() {
        let buf = Buffer::new("ab cd");
        let s = Selections::new(vec![Selection::caret(1), Selection::new(3, 5)], 0, &buf);
        let cs = ChangeSet::single(crate::Change::new(0, 0, "xx"));
        let after = Buffer::new("xxab cd");
        let m = s.map(&cs, &after);
        assert_eq!(m.as_slice(), [Selection::caret(3), Selection::new(5, 7)]);
    }
}
