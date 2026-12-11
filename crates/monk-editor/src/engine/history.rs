//! Undo and redo. Each undo step is a group of change sets, with the
//! cursors before and after it. Typing (or deleting) in one place merges
//! into one step until a pause, a cursor move, another kind of edit or
//! [`MAX_GROUP_MS`] of typing; a caller can also hold a group open (Vim's
//! Insert mode is one step).

use std::collections::VecDeque;

use super::change::ChangeSet;
use super::selection::Selections;

/// How an edit groups with the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    /// Typed text: merges with typing just before it.
    Insert,
    /// Backspace or Delete: merges with deleting just before it.
    Delete,
    /// Anything else: always a step of its own.
    Other,
}

/// Typing within this many milliseconds of the last edit is one step.
const MERGE_MS: u64 = 1_000;
/// A step of typing that has gone on this long takes no more: undo never
/// throws away minutes of unbroken typing at once.
pub(crate) const MAX_GROUP_MS: u64 = 5_000;
/// Steps kept.
const LIMIT: usize = 1_000;

#[derive(Debug, Clone)]
struct Step {
    forward: ChangeSet,
    inverse: ChangeSet,
}

#[derive(Debug, Clone)]
struct Group {
    steps: Vec<Step>,
    before: Selections,
    after: Selections,
    kind: EditKind,
    /// When its first and its last edit were made.
    started_ms: u64,
    at_ms: u64,
    /// No more edits join it.
    sealed: bool,
}

/// The undo and redo stacks.
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    undo: VecDeque<Group>,
    redo: Vec<Group>,
    /// Depth of `begin_group` calls not yet ended.
    open: usize,
    /// Whether the open group has its first step yet.
    open_started: bool,
}

/// What undo or redo does: change sets to apply in order, and where the
/// cursors go.
pub(crate) type Replay = (Vec<ChangeSet>, Selections);

impl History {
    /// Record an edit: `forward` turned the text into the new one,
    /// `inverse` turns it back.
    pub(crate) fn record(
        &mut self,
        forward: ChangeSet,
        inverse: ChangeSet,
        before: &Selections,
        after: &Selections,
        kind: EditKind,
        now_ms: u64,
    ) {
        if forward.is_empty() {
            return;
        }
        self.redo.clear();
        let step = Step { forward, inverse };
        let merge = match self.undo.back() {
            Some(top) if self.open > 0 => self.open_started && !top.sealed,
            Some(top) => {
                !top.sealed
                    && kind != EditKind::Other
                    && kind == top.kind
                    && now_ms.saturating_sub(top.at_ms) < MERGE_MS
                    && now_ms.saturating_sub(top.started_ms) < MAX_GROUP_MS
                    && top.after == *before
            }
            None => false,
        };
        if merge && let Some(top) = self.undo.back_mut() {
            top.steps.push(step);
            top.after = after.clone();
            top.at_ms = now_ms;
            return;
        }
        if self.open > 0 {
            self.open_started = true;
        }
        self.undo.push_back(Group {
            steps: vec![step],
            before: before.clone(),
            after: after.clone(),
            kind,
            started_ms: now_ms,
            at_ms: now_ms,
            sealed: false,
        });
        if self.undo.len() > LIMIT {
            self.undo.pop_front();
        }
    }

    /// The next edit starts a new step (the cursor moved, say).
    pub(crate) fn seal(&mut self) {
        if self.open == 0 {
            self.seal_top();
        }
    }

    fn seal_top(&mut self) {
        if let Some(top) = self.undo.back_mut() {
            top.sealed = true;
        }
    }

    /// Edits until the matching [`History::end_group`] are one step.
    pub(crate) fn begin_group(&mut self) {
        if self.open == 0 {
            self.seal();
            self.open_started = false;
        }
        self.open += 1;
    }

    /// Close the group [`History::begin_group`] opened.
    pub(crate) fn end_group(&mut self) {
        if self.open == 0 {
            return;
        }
        self.open -= 1;
        if self.open == 0 {
            self.seal();
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Take back the last step. The step now on top takes no more edits,
    /// and inside an open group the next edit starts a step of its own.
    pub(crate) fn undo(&mut self) -> Option<Replay> {
        let mut group = self.undo.pop_back()?;
        group.sealed = true;
        self.seal_top();
        self.open_started = false;
        let sets = group
            .steps
            .iter()
            .rev()
            .map(|s| s.inverse.clone())
            .collect();
        let sels = group.before.clone();
        self.redo.push(group);
        Some((sets, sels))
    }

    /// Make the last undone step again.
    pub(crate) fn redo(&mut self) -> Option<Replay> {
        let group = self.redo.pop()?;
        let sets = group.steps.iter().map(|s| s.forward.clone()).collect();
        let sels = group.after.clone();
        self.seal_top();
        self.undo.push_back(group);
        self.open_started = false;
        Some((sets, sels))
    }
}
