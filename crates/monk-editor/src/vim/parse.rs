//! Parsing keys into commands: counts, operators, motions.

use super::Key;

/// How a parsed command reads.
pub(super) enum Parsed {
    /// More keys needed.
    More,
    /// Not a command: dropped.
    Invalid,
    Done(Cmd),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Cmd {
    Move(Motion, usize),
    Op(Op, Target, usize),
    Delete(usize, bool),
    Replace(char, usize),
    Put(bool, usize),
    Join(usize),
    Enter(Entry),
    Visual(bool),
    Undo,
    Repeat(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Delete,
    Change,
    Yank,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Target {
    Motion(Motion),
    /// `dd`, `cc`, `yy`.
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Motion {
    Left,
    Right,
    Down,
    Up,
    WordStart,
    WordBack,
    WordEnd,
    LineStart,
    FirstNonBlank,
    LineEnd,
    /// `gg`, or line N with a count.
    Top,
    /// `G`, or line N with a count.
    Bottom,
}

impl Motion {
    pub(super) fn linewise(self) -> bool {
        matches!(
            self,
            Motion::Down | Motion::Up | Motion::Top | Motion::Bottom
        )
    }
    /// The motion's end character is part of the range (`de`, `d$`).
    pub(super) fn inclusive(self) -> bool {
        matches!(self, Motion::WordEnd | Motion::LineEnd)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Entry {
    Before,
    After,
    LineFirst,
    LineEnd,
    Below,
    Above,
}

/// Read the keys typed so far as a command.
pub(super) fn parse(keys: &[Key], visual: bool) -> Parsed {
    let mut i = 0;
    let count = |i: &mut usize| -> Option<usize> {
        let mut n = None;
        while let Some(Key::Char(c)) = keys.get(*i) {
            let Some(d) = c.to_digit(10) else { break };
            if d == 0 && n.is_none() {
                break;
            }
            n = Some(n.unwrap_or(0) * 10 + d as usize);
            *i += 1;
        }
        n
    };
    let n1 = count(&mut i);
    let Some(&key) = keys.get(i) else {
        return Parsed::More;
    };
    let Key::Char(c) = key else {
        return match key {
            Key::Enter => Parsed::Done(Cmd::Move(Motion::Down, n1.unwrap_or(1))),
            Key::Backspace => Parsed::Done(Cmd::Move(Motion::Left, n1.unwrap_or(1))),
            _ => Parsed::Invalid,
        };
    };
    let n = n1.unwrap_or(1);
    // `G` and `gg` read their count as a line number.
    let line_motion = |m: Motion| match n1 {
        Some(l) => Cmd::Move(m, l),
        None => Cmd::Move(m, 0),
    };
    if let Some(m) = simple_motion(c) {
        return Parsed::Done(Cmd::Move(m, n));
    }
    match c {
        'G' => return Parsed::Done(line_motion(Motion::Bottom)),
        'g' => {
            return match keys.get(i + 1) {
                None => Parsed::More,
                Some(Key::Char('g')) => Parsed::Done(line_motion(Motion::Top)),
                _ => Parsed::Invalid,
            };
        }
        'x' => return Parsed::Done(Cmd::Delete(n, false)),
        'X' => return Parsed::Done(Cmd::Delete(n, true)),
        'p' => return Parsed::Done(Cmd::Put(false, n)),
        'P' => return Parsed::Done(Cmd::Put(true, n)),
        'J' => return Parsed::Done(Cmd::Join(n)),
        'u' => return Parsed::Done(Cmd::Undo),
        '.' => return Parsed::Done(Cmd::Repeat(n)),
        'v' => return Parsed::Done(Cmd::Visual(false)),
        'V' => return Parsed::Done(Cmd::Visual(true)),
        'i' if !visual => return Parsed::Done(Cmd::Enter(Entry::Before)),
        'a' if !visual => return Parsed::Done(Cmd::Enter(Entry::After)),
        'I' if !visual => return Parsed::Done(Cmd::Enter(Entry::LineFirst)),
        'A' if !visual => return Parsed::Done(Cmd::Enter(Entry::LineEnd)),
        'o' if !visual => return Parsed::Done(Cmd::Enter(Entry::Below)),
        'O' if !visual => return Parsed::Done(Cmd::Enter(Entry::Above)),
        'r' => {
            return match keys.get(i + 1) {
                None => Parsed::More,
                Some(Key::Char(r)) => Parsed::Done(Cmd::Replace(*r, n)),
                _ => Parsed::Invalid,
            };
        }
        _ => {}
    }
    let op = match c {
        'd' => Op::Delete,
        'c' => Op::Change,
        'y' => Op::Yank,
        _ => return Parsed::Invalid,
    };
    if visual {
        return Parsed::Done(Cmd::Op(op, Target::Lines, 1));
    }
    let mut j = i + 1;
    let n2 = count(&mut j);
    let total = n * n2.unwrap_or(1);
    let Some(&next) = keys.get(j) else {
        return Parsed::More;
    };
    let Key::Char(m) = next else {
        return Parsed::Invalid;
    };
    if m == c {
        return Parsed::Done(Cmd::Op(op, Target::Lines, total));
    }
    if let Some(motion) = simple_motion(m) {
        return Parsed::Done(Cmd::Op(op, Target::Motion(motion), total));
    }
    match m {
        'G' => Parsed::Done(Cmd::Op(op, Target::Motion(Motion::Bottom), 0)),
        'g' => match keys.get(j + 1) {
            None => Parsed::More,
            Some(Key::Char('g')) => Parsed::Done(Cmd::Op(op, Target::Motion(Motion::Top), 0)),
            _ => Parsed::Invalid,
        },
        _ => Parsed::Invalid,
    }
}

pub(super) fn simple_motion(c: char) -> Option<Motion> {
    Some(match c {
        'h' => Motion::Left,
        'l' | ' ' => Motion::Right,
        'j' => Motion::Down,
        'k' => Motion::Up,
        'w' => Motion::WordStart,
        'b' => Motion::WordBack,
        'e' => Motion::WordEnd,
        '0' => Motion::LineStart,
        '^' => Motion::FirstNonBlank,
        '$' => Motion::LineEnd,
        _ => return None,
    })
}
