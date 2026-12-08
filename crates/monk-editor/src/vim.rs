//! Vim keys for the source editor, as a state machine over the text and
//! the caret (a byte offset). The UI sends each key; in Normal and Visual
//! mode the machine answers with a caret move or a [`Change`], in Insert
//! mode it lets the key through to the text field until Esc.
//!
//! Covered: counts; motions `h j k l w b e 0 ^ $ gg G`; operators `d c y`
//! with a motion or doubled (`dd cc yy`, linewise); `x X r p P J`;
//! `i a I A o O`; `v` and `V` with `d x y c`; `u` undo; `.` repeat, also of
//! a change that typed text (`cw` + text + Esc, then `.`).

use crate::Change;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    /// `anchor` is where the selection started; `line` for `V`.
    Visual {
        anchor: usize,
        line: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Esc,
    Enter,
    Backspace,
}

/// What the UI should do with a key.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Insert mode: the text field handles the key itself.
    Pass,
    /// Put the caret at `caret`, after applying `change` if there is one.
    Do {
        change: Option<Change>,
        caret: usize,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Register {
    text: String,
    linewise: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Insert {
    /// The text and caret when Insert mode began (after the command's own
    /// change), to find what was typed.
    text: String,
    /// The command that began it, for `.`.
    keys: Vec<Key>,
}

#[derive(Debug, Clone, Default)]
pub struct Vim {
    pub mode: Mode,
    /// Keys of the command being typed.
    pending: Vec<Key>,
    register: Register,
    /// Texts before each change, with the caret, for `u`.
    undo: Vec<(String, usize)>,
    /// The last change: its keys, and the text it typed in Insert mode.
    last: Option<(Vec<Key>, String)>,
    insert: Option<Insert>,
    /// Column `j`/`k` aim for.
    want_col: Option<usize>,
}

/// How a parsed command reads.
enum Parsed {
    /// More keys needed.
    More,
    /// Not a command: dropped.
    Invalid,
    Done(Cmd),
}

#[derive(Debug, Clone, Copy)]
enum Cmd {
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
enum Op {
    Delete,
    Change,
    Yank,
}

#[derive(Debug, Clone, Copy)]
enum Target {
    Motion(Motion),
    /// `dd`, `cc`, `yy`.
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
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
    fn linewise(self) -> bool {
        matches!(
            self,
            Motion::Down | Motion::Up | Motion::Top | Motion::Bottom
        )
    }
    /// The motion's end character is part of the range (`de`, `d$`).
    fn inclusive(self) -> bool {
        matches!(self, Motion::WordEnd | Motion::LineEnd)
    }
}

#[derive(Debug, Clone, Copy)]
enum Entry {
    Before,
    After,
    LineFirst,
    LineEnd,
    Below,
    Above,
}

impl Vim {
    pub fn new() -> Vim {
        Vim::default()
    }

    /// Handle `key` with the field holding `text` and the caret at `caret`.
    pub fn key(&mut self, text: &str, caret: usize, key: Key) -> Step {
        let caret = caret.min(text.len());
        match self.mode {
            Mode::Insert => {
                if key != Key::Esc {
                    return Step::Pass;
                }
                if let Some(ins) = self.insert.take() {
                    let typed = typed(&ins.text, text);
                    if ins.keys.is_empty() {
                        self.last = None;
                    } else {
                        self.last = Some((ins.keys, typed));
                    }
                }
                self.mode = Mode::Normal;
                let at = if caret > line_start(text, caret) {
                    prev_char(text, caret)
                } else {
                    caret
                };
                Step::Do {
                    change: None,
                    caret: at,
                }
            }
            Mode::Normal | Mode::Visual { .. } => {
                if key == Key::Esc {
                    self.pending.clear();
                    self.mode = Mode::Normal;
                    return still(caret);
                }
                self.pending.push(key);
                match parse(&self.pending, matches!(self.mode, Mode::Visual { .. })) {
                    Parsed::More => still(caret),
                    Parsed::Invalid => {
                        self.pending.clear();
                        still(caret)
                    }
                    Parsed::Done(cmd) => {
                        let keys = std::mem::take(&mut self.pending);
                        self.run(text, caret, cmd, keys)
                    }
                }
            }
        }
    }

    fn run(&mut self, text: &str, caret: usize, cmd: Cmd, keys: Vec<Key>) -> Step {
        if let Mode::Visual { anchor, line } = self.mode {
            return self.visual(text, caret, anchor, line, cmd, keys);
        }
        if !matches!(cmd, Cmd::Move(Motion::Down | Motion::Up, _)) {
            self.want_col = None;
        }
        match cmd {
            Cmd::Move(m, n) => {
                let to = self.motion(text, caret, m, n);
                still(clamp_normal(text, to))
            }
            Cmd::Undo => match self.undo.pop() {
                Some((old, at)) => Step::Do {
                    change: Some(Change::new(0, text.len(), old)),
                    caret: at,
                },
                None => still(caret),
            },
            Cmd::Repeat(n) => self.repeat(text, caret, n),
            Cmd::Visual(line) => {
                self.mode = Mode::Visual {
                    anchor: caret,
                    line,
                };
                still(caret)
            }
            Cmd::Enter(entry) => {
                let (change, at) = entry_change(text, caret, entry);
                self.begin_insert(text, caret, change.as_ref(), keys);
                Step::Do { change, caret: at }
            }
            Cmd::Op(op, target, n) => {
                let (from, to, linewise) = match target {
                    Target::Lines => {
                        let (f, t) = lines_range(text, caret, n);
                        (f, t, true)
                    }
                    Target::Motion(m) => {
                        // `cw` changes to the end of the word, as in Vim.
                        let m = if op == Op::Change && m == Motion::WordStart {
                            Motion::WordEnd
                        } else {
                            m
                        };
                        let to = self.motion(text, caret, m, n);
                        if m.linewise() {
                            let (a, b) = (caret.min(to), caret.max(to));
                            let (f, _) = lines_range(text, a, 1);
                            let (_, t) = lines_range(text, b, 1);
                            (f, t, true)
                        } else {
                            let (a, mut b) = (caret.min(to), caret.max(to));
                            if m.inclusive() && b < text.len() && !text[b..].starts_with('\n') {
                                b = next_char(text, b);
                            }
                            // `dw` over the last word of a line stops at the
                            // line's end, as in Vim.
                            if m == Motion::WordStart
                                && let Some(nl) = text[a..b].rfind('\n')
                                && nl > 0
                                && text[a + nl..b].trim().is_empty()
                            {
                                b = a + nl;
                            }
                            (a, b, false)
                        }
                    }
                };
                self.operate(text, caret, op, from, to, linewise, keys)
            }
            Cmd::Delete(n, before) => {
                let (from, to) = if before {
                    let start = line_start(text, caret);
                    let mut f = caret;
                    for _ in 0..n {
                        if f > start {
                            f = prev_char(text, f);
                        }
                    }
                    (f, caret)
                } else {
                    let end = line_end(text, caret);
                    let mut t = caret;
                    for _ in 0..n {
                        if t < end {
                            t = next_char(text, t);
                        }
                    }
                    (caret, t)
                };
                if from == to {
                    return still(caret);
                }
                self.operate(text, caret, Op::Delete, from, to, false, keys)
            }
            Cmd::Replace(c, n) => {
                let end = line_end(text, caret);
                let mut to = caret;
                for _ in 0..n {
                    if to >= end {
                        return still(caret);
                    }
                    to = next_char(text, to);
                }
                let insert: String = std::iter::repeat_n(c, n).collect();
                let at = caret + insert.len() - c.len_utf8();
                self.change(text, caret, Change::new(caret, to, insert), at, keys)
            }
            Cmd::Put(before, n) => {
                if self.register.text.is_empty() {
                    return still(caret);
                }
                let body = self.register.text.repeat(n);
                if self.register.linewise {
                    let at = if before {
                        line_start(text, caret)
                    } else {
                        let e = line_end(text, caret);
                        if e < text.len() { e + 1 } else { e }
                    };
                    let insert = if at == text.len() && !text.ends_with('\n') && !text.is_empty() {
                        format!("\n{}", body.trim_end_matches('\n'))
                    } else {
                        body
                    };
                    let caret_at = if at == text.len() && insert.starts_with('\n') {
                        at + 1
                    } else {
                        at
                    };
                    self.change(text, caret, Change::new(at, at, insert), caret_at, keys)
                } else {
                    let at = if before || text.is_empty() || text[caret..].starts_with('\n') {
                        caret
                    } else {
                        next_char(text, caret)
                    };
                    let end = at + body.len();
                    let caret_at = prev_char(&format!("{}{body}", &text[..at]), end);
                    self.change(text, caret, Change::new(at, at, body), caret_at, keys)
                }
            }
            Cmd::Join(n) => {
                let mut cur = text.to_owned();
                let mut at = caret;
                for _ in 0..n.max(1) {
                    let e = line_end(&cur, at);
                    if e >= cur.len() {
                        break;
                    }
                    let next_start = e + 1;
                    let rest = &cur[next_start..];
                    let skip = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                    cur.replace_range(e..next_start + skip, " ");
                    at = e;
                }
                if cur == text {
                    return still(caret);
                }
                let (from, to, ins) = diff(text, &cur);
                self.change(text, caret, Change::new(from, to, ins), at, keys)
            }
        }
    }

    fn visual(
        &mut self,
        text: &str,
        caret: usize,
        anchor: usize,
        line: bool,
        cmd: Cmd,
        _keys: Vec<Key>,
    ) -> Step {
        let (a, b) = (anchor.min(caret), anchor.max(caret));
        let (from, to) = if line {
            (lines_range(text, a, 1).0, lines_range(text, b, 1).1)
        } else {
            (
                a,
                if b < text.len() {
                    next_char(text, b)
                } else {
                    b
                },
            )
        };
        let op = match cmd {
            Cmd::Move(m, n) => {
                let to = self.motion(text, caret, m, n);
                return still(clamp_normal(text, to));
            }
            Cmd::Delete(..) | Cmd::Op(Op::Delete, ..) => Op::Delete,
            Cmd::Op(Op::Yank, ..) => Op::Yank,
            Cmd::Op(Op::Change, ..) => Op::Change,
            Cmd::Visual(l) => {
                self.mode = if l == line {
                    Mode::Normal
                } else {
                    Mode::Visual { anchor, line: l }
                };
                return still(caret);
            }
            _ => return still(caret),
        };
        self.mode = Mode::Normal;
        // Visual changes are not repeated by `.`.
        self.operate(text, caret, op, from, to, line, Vec::new())
    }

    #[allow(clippy::too_many_arguments)]
    fn operate(
        &mut self,
        text: &str,
        caret: usize,
        op: Op,
        from: usize,
        to: usize,
        linewise: bool,
        keys: Vec<Key>,
    ) -> Step {
        if from == to && op != Op::Change {
            return still(caret);
        }
        self.register = Register {
            text: text[from..to].to_owned(),
            linewise,
        };
        if linewise && !self.register.text.ends_with('\n') {
            self.register.text.push('\n');
        }
        match op {
            Op::Yank => still(from.min(caret)),
            Op::Delete => {
                // Deleting the last line takes the line break before it.
                let (f, t) = if linewise
                    && to == text.len()
                    && from > 0
                    && !text[from..to].ends_with('\n')
                {
                    (from - 1, to)
                } else {
                    (from, to)
                };
                let after = format!("{}{}", &text[..f], &text[t..]);
                let at = if linewise {
                    first_non_blank(&after, line_start(&after, f.min(after.len())))
                } else {
                    clamp_normal(&after, f)
                };
                self.change(text, caret, Change::new(f, t, ""), at, keys)
            }
            Op::Change => {
                // `cc` keeps the line itself.
                let (f, t) = if linewise {
                    let t = if text[from..to].ends_with('\n') {
                        to - 1
                    } else {
                        to
                    };
                    (from, t)
                } else {
                    (from, to)
                };
                let change = Change::new(f, t, "");
                self.undo.push((text.to_owned(), caret));
                let after = change.apply(text);
                self.mode = Mode::Insert;
                self.insert = Some(Insert { text: after, keys });
                Step::Do {
                    change: Some(change),
                    caret: f,
                }
            }
        }
    }

    fn change(
        &mut self,
        text: &str,
        caret: usize,
        change: Change,
        at: usize,
        keys: Vec<Key>,
    ) -> Step {
        self.undo.push((text.to_owned(), caret));
        if !keys.is_empty() {
            self.last = Some((keys, String::new()));
        }
        Step::Do {
            change: Some(change),
            caret: at,
        }
    }

    fn begin_insert(&mut self, text: &str, caret: usize, change: Option<&Change>, keys: Vec<Key>) {
        self.undo.push((text.to_owned(), caret));
        let after = change.map_or_else(|| text.to_owned(), |c| c.apply(text));
        self.mode = Mode::Insert;
        self.insert = Some(Insert { text: after, keys });
    }

    /// `.`: the last change again, `n` times; one undo step.
    fn repeat(&mut self, text: &str, caret: usize, n: usize) -> Step {
        let Some((keys, typed)) = self.last.clone() else {
            return still(caret);
        };
        let saved_undo = self.undo.len();
        let mut cur = text.to_owned();
        let mut at = caret;
        for _ in 0..n.max(1) {
            for k in &keys {
                if let Step::Do { change, caret } = self.key(&cur, at, *k) {
                    if let Some(c) = change {
                        cur = c.apply(&cur);
                    }
                    at = caret;
                }
            }
            if self.mode == Mode::Insert {
                cur.insert_str(at, &typed);
                at += typed.len();
                if let Step::Do { caret, .. } = self.key(&cur, at, Key::Esc) {
                    at = caret;
                }
            }
        }
        self.undo.truncate(saved_undo);
        self.last = Some((keys, typed));
        if cur == text {
            return still(at);
        }
        self.undo.push((text.to_owned(), caret));
        Step::Do {
            change: Some(Change::new(0, text.len(), cur)),
            caret: at,
        }
    }

    /// Where motion `m` leads, `n` times. For `gg` and `G`, `n` is the line
    /// number, 0 when none was typed.
    fn motion(&mut self, text: &str, caret: usize, m: Motion, n: usize) -> usize {
        let line_count = n;
        let n = n.max(1);
        let mut at = caret;
        match m {
            Motion::Left => {
                let start = line_start(text, caret);
                for _ in 0..n {
                    if at > start {
                        at = prev_char(text, at);
                    }
                }
            }
            Motion::Right => {
                let end = line_end(text, caret);
                for _ in 0..n {
                    if at < end {
                        at = next_char(text, at);
                    }
                }
            }
            Motion::Down | Motion::Up => {
                let col = *self
                    .want_col
                    .get_or_insert_with(|| text[line_start(text, caret)..caret].chars().count());
                for _ in 0..n {
                    at = if m == Motion::Down {
                        let e = line_end(text, at);
                        if e >= text.len() {
                            break;
                        }
                        e + 1
                    } else {
                        let s = line_start(text, at);
                        if s == 0 {
                            break;
                        }
                        line_start(text, s - 1)
                    };
                }
                let start = line_start(text, at);
                let end = line_end(text, at);
                at = text[start..end]
                    .char_indices()
                    .nth(col)
                    .map_or(end, |(i, _)| start + i);
                at = clamp_normal(text, at);
            }
            Motion::WordStart => {
                for _ in 0..n {
                    at = word_start(text, at);
                }
            }
            Motion::WordBack => {
                for _ in 0..n {
                    at = word_back(text, at);
                }
            }
            Motion::WordEnd => {
                for _ in 0..n {
                    at = word_end(text, at);
                }
            }
            Motion::LineStart => at = line_start(text, caret),
            Motion::FirstNonBlank => at = first_non_blank(text, line_start(text, caret)),
            Motion::LineEnd => {
                for _ in 1..n {
                    let e = line_end(text, at);
                    if e < text.len() {
                        at = e + 1;
                    }
                }
                at = line_end(text, at);
            }
            Motion::Top | Motion::Bottom => {
                let line = if line_count > 0 {
                    line_count
                } else if m == Motion::Top {
                    1
                } else {
                    text.lines().count().max(1)
                };
                at = line_offset(text, line);
                at = first_non_blank(text, at);
            }
        }
        at
    }
}

fn still(caret: usize) -> Step {
    Step::Do {
        change: None,
        caret,
    }
}

/// Read the keys typed so far as a command.
fn parse(keys: &[Key], visual: bool) -> Parsed {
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

fn simple_motion(c: char) -> Option<Motion> {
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

/// The change an Insert entry makes, and where typing starts.
fn entry_change(text: &str, caret: usize, entry: Entry) -> (Option<Change>, usize) {
    match entry {
        Entry::Before => (None, caret),
        Entry::After => {
            let end = line_end(text, caret);
            (
                None,
                if caret < end {
                    next_char(text, caret)
                } else {
                    caret
                },
            )
        }
        Entry::LineFirst => (None, first_non_blank(text, line_start(text, caret))),
        Entry::LineEnd => (None, line_end(text, caret)),
        Entry::Below => {
            let e = line_end(text, caret);
            (Some(Change::new(e, e, "\n")), e + 1)
        }
        Entry::Above => {
            let s = line_start(text, caret);
            (Some(Change::new(s, s, "\n")), s)
        }
    }
}

/// What was typed: `now` is `before` with one run of text inserted.
fn typed(before: &str, now: &str) -> String {
    diff(before, now).2
}

/// The smallest `from..to` of `a` that, replaced by the returned text,
/// gives `b`.
fn diff(a: &str, b: &str) -> (usize, usize, String) {
    let prefix = a
        .char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((i, _), _)| i);
    let max_suffix = (a.len() - prefix).min(b.len() - prefix);
    let suffix = a[prefix..]
        .chars()
        .rev()
        .zip(b[prefix..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .scan(0, |acc, l| {
            *acc += l;
            Some(*acc)
        })
        .take_while(|s| *s <= max_suffix)
        .last()
        .unwrap_or(0);
    (
        prefix,
        a.len() - suffix,
        b[prefix..b.len() - suffix].to_owned(),
    )
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// The offset of the line break ending the line (or the text's end).
fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i)
}

/// Line `n` (from 1), clamped to the last.
fn line_offset(text: &str, n: usize) -> usize {
    let mut at = 0;
    for _ in 1..n.max(1) {
        let e = line_end(text, at);
        if e >= text.len() {
            break;
        }
        at = e + 1;
    }
    at
}

fn first_non_blank(text: &str, start: usize) -> usize {
    let end = line_end(text, start);
    text[start..end]
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map_or(start, |(i, _)| start + i)
}

/// `n` lines from the caret's line, with the last line break.
fn lines_range(text: &str, caret: usize, n: usize) -> (usize, usize) {
    let from = line_start(text, caret);
    let mut to = from;
    for _ in 0..n.max(1) {
        let e = line_end(text, to);
        to = if e < text.len() { e + 1 } else { e };
        if e >= text.len() {
            break;
        }
    }
    (from, to)
}

fn next_char(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

fn prev_char(text: &str, at: usize) -> usize {
    text[..at]
        .chars()
        .next_back()
        .map_or(at, |c| at - c.len_utf8())
}

/// In Normal mode the caret sits on a character, not after the last one.
fn clamp_normal(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    let end = line_end(text, at);
    if at == end && at > line_start(text, at) {
        prev_char(text, at)
    } else {
        at
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

fn char_at(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

fn word_start(text: &str, at: usize) -> usize {
    let Some(c) = char_at(text, at) else {
        return at;
    };
    let mut i = at;
    let k = class(c);
    if k != Class::Space {
        while let Some(c) = char_at(text, i) {
            if class(c) != k {
                break;
            }
            i = next_char(text, i);
        }
    }
    // An empty line is a word.
    while let Some(c) = char_at(text, i) {
        if class(c) != Class::Space {
            break;
        }
        if c == '\n' && char_at(text, next_char(text, i)) == Some('\n') {
            return next_char(text, i);
        }
        i = next_char(text, i);
    }
    i.min(text.len())
}

fn word_back(text: &str, at: usize) -> usize {
    let mut i = at;
    while i > 0 {
        let p = prev_char(text, i);
        if class(char_at(text, p).unwrap_or(' ')) != Class::Space {
            break;
        }
        i = p;
    }
    if i == 0 {
        return 0;
    }
    let k = class(char_at(text, prev_char(text, i)).unwrap_or(' '));
    while i > 0 {
        let p = prev_char(text, i);
        if class(char_at(text, p).unwrap_or(' ')) != k {
            break;
        }
        i = p;
    }
    i
}

fn word_end(text: &str, at: usize) -> usize {
    let mut i = next_char(text, at);
    while let Some(c) = char_at(text, i) {
        if class(c) != Class::Space {
            break;
        }
        i = next_char(text, i);
    }
    let Some(c) = char_at(text, i) else {
        return prev_char(text, text.len()).max(at);
    };
    let k = class(c);
    loop {
        let n = next_char(text, i);
        match char_at(text, n) {
            Some(c) if class(c) == k => i = n,
            _ => return i,
        }
    }
}

/// What Visual mode shows selected, as a byte range: `anchor` to `caret`
/// with the caret's character, or whole lines for `V`.
pub fn selection(text: &str, anchor: usize, caret: usize, line: bool) -> (usize, usize) {
    let (a, b) = (
        anchor.min(caret).min(text.len()),
        anchor.max(caret).min(text.len()),
    );
    if line {
        let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
        let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
        (start, end)
    } else {
        let end = text[b..].chars().next().map_or(b, |c| b + c.len_utf8());
        (a, end)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn visual_selections() {
        let text = "one\ntwo\nthree";
        assert_eq!(selection(text, 5, 1, false), (1, 6));
        assert_eq!(selection(text, 1, 5, true), (0, 7));
        assert_eq!(selection("aé", 1, 1, false), (1, 3));
    }

    use super::*;

    /// Run `keys` (Vim notation: `<Esc>`, `<CR>`) over `text` with the caret
    /// at `caret`; returns the text, the caret and the machine.
    fn run(text: &str, caret: usize, keys: &str) -> (String, usize, Vim) {
        let mut vim = Vim::new();
        let (t, c) = run_with(&mut vim, text, caret, keys);
        (t, c, vim)
    }

    fn run_with(vim: &mut Vim, text: &str, caret: usize, keys: &str) -> (String, usize) {
        let mut text = text.to_owned();
        let mut caret = caret;
        let mut rest = keys;
        while !rest.is_empty() {
            let (key, len) = if let Some(r) = rest.strip_prefix("<Esc>") {
                (Key::Esc, rest.len() - r.len())
            } else if let Some(r) = rest.strip_prefix("<CR>") {
                (Key::Enter, rest.len() - r.len())
            } else {
                let c = rest.chars().next().unwrap();
                (Key::Char(c), c.len_utf8())
            };
            rest = &rest[len..];
            match vim.key(&text, caret, key) {
                Step::Pass => {
                    // The field types the character.
                    let Key::Char(c) = key else { continue };
                    text.insert(caret, c);
                    caret += c.len_utf8();
                }
                Step::Do { change, caret: at } => {
                    if let Some(ch) = change {
                        text = ch.apply(&text);
                    }
                    caret = at;
                }
            }
        }
        (text, caret)
    }

    const T: &str = "one two three\nfour five\n\nsix\n";

    #[test]
    fn motions() {
        let at = |keys: &str| run(T, 0, keys).1;
        assert_eq!(at("w"), 4);
        assert_eq!(at("2w"), 8);
        assert_eq!(at("e"), 2);
        assert_eq!(at("$"), 12);
        assert_eq!(at("$0"), 0);
        assert_eq!(at("j"), 14);
        assert_eq!(at("wwj"), 22, "the column is kept, clamped to the line");
        assert_eq!(at("G"), 25, "the last line");
        assert_eq!(at("2G"), 14);
        assert_eq!(run(T, 25, "1G").1, 0);
        assert_eq!(at("Ggg"), 0);
        assert_eq!(at("lll"), 3);
        assert_eq!(at("100l"), 12, "never past the line");
        assert_eq!(at("wb"), 0);
        assert_eq!(run(T, 8, "b").1, 4);
        assert_eq!(at("3w"), 14, "words go on over lines");
        // Unicode stays on char boundaries.
        assert_eq!(run("héllo wörld", 0, "ll").1, 3);
        assert_eq!(run("héllo wörld", 0, "e").1, 5);
    }

    #[test]
    fn operators_and_registers() {
        let (t, c, _) = run(T, 0, "dw");
        assert_eq!((t.as_str(), c), ("two three\nfour five\n\nsix\n", 0));
        assert_eq!(run(T, 0, "de").0, " two three\nfour five\n\nsix\n");
        assert_eq!(run(T, 4, "d$").0, "one \nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "dd").0, "four five\n\nsix\n");
        assert_eq!(run(T, 0, "2dd").0, "\nsix\n");
        assert_eq!(run(T, 0, "dj").0, "\nsix\n");
        assert_eq!(run(T, 0, "3x").0, " two three\nfour five\n\nsix\n");
        assert_eq!(run(T, 3, "X").0, "on two three\nfour five\n\nsix\n");
        // Yank and put, by characters and by lines.
        assert_eq!(run(T, 0, "ywP").0, "one one two three\nfour five\n\nsix\n");
        assert_eq!(
            run(T, 0, "yyjp").0,
            "one two three\nfour five\none two three\n\nsix\n"
        );
        assert_eq!(run(T, 0, "ddp").0, "four five\none two three\n\nsix\n");
        assert_eq!(run(T, 0, "xp").0, "noe two three\nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "rX").0, "Xne two three\nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "J").0, "one two three four five\n\nsix\n");
        // The last line takes the line break before it.
        assert_eq!(run("a\nb", 2, "dd").0, "a");
    }

    #[test]
    fn insert_and_change() {
        let (t, c, v) = run(T, 0, "cwONE<Esc>");
        assert_eq!(t, "ONE two three\nfour five\n\nsix\n");
        assert_eq!((c, v.mode), (2, Mode::Normal));
        assert_eq!(
            run(T, 0, "Aend<Esc>").0,
            "one two threeend\nfour five\n\nsix\n"
        );
        assert_eq!(run(T, 4, "Ix<Esc>").0, "xone two three\nfour five\n\nsix\n");
        assert_eq!(
            run(T, 0, "onew<Esc>").0,
            "one two three\nnew\nfour five\n\nsix\n"
        );
        assert_eq!(
            run(T, 14, "Onew<Esc>").0,
            "one two three\nnew\nfour five\n\nsix\n"
        );
        assert_eq!(run(T, 0, "ccall<Esc>").0, "all\nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "c$x<Esc>").0, "x\nfour five\n\nsix\n");
        // In Insert mode every key but Esc belongs to the field.
        let mut vim = Vim::new();
        vim.key(T, 0, Key::Char('i'));
        assert_eq!(vim.key(T, 0, Key::Char('d')), Step::Pass);
        assert_eq!(vim.key(T, 0, Key::Enter), Step::Pass);
    }

    #[test]
    fn visual_mode() {
        assert_eq!(run(T, 0, "vld").0, "e two three\nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "vey$p").0, "one two threeone\nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "Vjd").0, "\nsix\n");
        assert_eq!(run(T, 0, "vecX<Esc>").0, "X two three\nfour five\n\nsix\n");
        let (_, _, v) = run(T, 0, "vv");
        assert_eq!(v.mode, Mode::Normal);
    }

    #[test]
    fn undo_and_repeat() {
        assert_eq!(run(T, 0, "dwu").0, T);
        assert_eq!(run(T, 0, "dwdwuu").0, T);
        assert_eq!(
            run(T, 0, "cwX<Esc>u").0,
            T,
            "a change and what it typed: one undo"
        );
        assert_eq!(run(T, 0, "dw.").0, "three\nfour five\n\nsix\n");
        assert_eq!(run(T, 0, "dw2.").0, "\nfour five\n\nsix\n");
        assert_eq!(
            run(T, 0, "cwX<Esc>w.").0,
            "X X three\nfour five\n\nsix\n",
            "the typed text is repeated"
        );
        assert_eq!(
            run(T, 0, "dw.u").0,
            "two three\nfour five\n\nsix\n",
            ". is one undo step"
        );
        assert_eq!(run(T, 0, "u").0, T, "nothing to undo");
        assert_eq!(run(T, 0, ".").0, T, "nothing to repeat");
    }

    #[test]
    fn unknown_keys_and_esc_do_nothing() {
        let (t, c, v) = run(T, 4, "zqd<Esc>");
        assert_eq!((t.as_str(), c, v.mode), (T, 4, Mode::Normal));
        assert_eq!(run("", 0, "ddxpwbeJ$G").0, "");
    }
}
