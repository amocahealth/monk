//! Text input through a hidden textarea. The webview gives no
//! `beforeinput`, so typed text is read from the textarea's value: Rust
//! keeps a copy of what it believes the textarea holds (the shadow) and
//! diffs each `input` against it.
//!
//! The textarea is in one of two states:
//! - **caret**: it holds recent typing, with its caret at the end. A
//!   change is "delete this many characters before each cursor, insert
//!   this text" (autocorrect can rewrite an earlier word).
//! - **mirror**: it holds the selected text, all of it selected, so the
//!   webview's own copy and cut work. Its next change replaces the
//!   selections (typing, cut, paste).
//!
//! Rust never resets the textarea on a guess. It asks the page to reset
//! it *only if it still holds the shadow*; the page answers `ack` (done)
//! or `nack` with what it holds instead, in the same order as the input
//! events, so a keystroke typed meanwhile is never lost or counted twice.
//!
//! While an input method composes, input is shown (as preedit) and not
//! applied; the committed text arrives with `compositionend`.

/// What an input event does to the note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Nothing to do.
    None,
    /// Replace every selection with this text (from mirror mode).
    Replace(String),
    /// Delete `delete` characters before each cursor, then insert.
    Edit {
        /// Characters to delete before each cursor.
        delete: usize,
        /// Text to insert after that.
        insert: String,
    },
}

/// A reset for the page: if the textarea holds `expect`, make it hold
/// `value` (all selected when `select_all`), then report `ack:<gen>`;
/// otherwise report `nack:<gen>` with its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reset {
    /// Echoed back in the answer.
    pub generation: u64,
    /// What the textarea must hold for the reset to happen.
    pub expect: String,
    /// What it holds afterwards.
    pub value: String,
    /// Select all of it (mirror mode).
    pub select_all: bool,
}

/// The textarea grows with typing; past this many bytes it is emptied.
const MAX_SHADOW: usize = 256;

/// Rust's side of the hidden textarea: what it holds, and the reset on
/// its way to it.
#[derive(Debug, Clone, Default)]
pub struct InputSync {
    shadow: String,
    mirror: bool,
    /// The cursors moved since the textarea last took typing: what it
    /// holds was typed somewhere else.
    moved: bool,
    generation: u64,
    pending: Option<Reset>,
    composing: bool,
    preedit: String,
}

impl InputSync {
    /// An empty textarea, in caret mode.
    pub fn new() -> InputSync {
        InputSync::default()
    }

    /// Text being composed, to draw at the primary caret.
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// An input method is composing.
    pub fn composing(&self) -> bool {
        self.composing
    }

    /// The textarea's `input` event: it now holds `value`.
    #[must_use = "the effect is the user's typing"]
    pub fn on_input(&mut self, value: &str) -> Effect {
        if self.composing || value == self.shadow {
            return Effect::None;
        }
        if self.mirror {
            self.mirror = false;
            self.shadow = value.to_owned();
            return Effect::Replace(value.to_owned());
        }
        let c = crate::minimal_change(&self.shadow, value);
        let delete = self.shadow[c.from..].chars().count();
        let insert = value[c.from..].to_owned();
        self.shadow = value.to_owned();
        Effect::Edit { delete, insert }
    }

    /// `compositionstart`: an input method begins.
    pub fn on_composition_start(&mut self) {
        self.composing = true;
        self.preedit.clear();
    }

    /// `compositionupdate`: the text being composed is `data`.
    pub fn on_composition_update(&mut self, data: &str) {
        self.composing = true;
        self.preedit = data.to_owned();
    }

    /// `compositionend`: the input method committed `data`.
    #[must_use = "the effect is the user's typing"]
    pub fn on_composition_end(&mut self, data: &str) -> Effect {
        self.composing = false;
        self.preedit.clear();
        if data.is_empty() {
            return Effect::None;
        }
        if self.mirror {
            self.mirror = false;
            self.shadow = data.to_owned();
            return Effect::Replace(data.to_owned());
        }
        self.shadow.push_str(data);
        Effect::Edit {
            delete: 0,
            insert: data.to_owned(),
        }
    }

    /// The page did reset `generation`.
    pub fn on_ack(&mut self, generation: u64) {
        if let Some(r) = self.pending.take_if(|r| r.generation == generation) {
            self.shadow = r.value;
            self.mirror = r.select_all;
        }
    }

    /// The page did not reset `generation`: the textarea holds `value`.
    #[must_use = "the effect is the user's typing"]
    pub fn on_nack(&mut self, generation: u64, value: &str) -> Effect {
        if self
            .pending
            .take_if(|r| r.generation == generation)
            .is_none()
        {
            return Effect::None;
        }
        self.on_input(value)
    }

    /// The cursors moved without typing (a click, an arrow key). Text
    /// typed before belongs elsewhere now, so an autocorrect of it must
    /// not reach the new place: the next [`InputSync::want`] empties the
    /// textarea.
    pub fn caret_moved(&mut self) {
        self.moved = true;
    }

    /// The page lost the textarea (it was drawn again, the page
    /// reloaded): start over with an empty one, and stop waiting for an
    /// answer to a reset that will never come.
    pub fn restart(&mut self) {
        *self = InputSync {
            generation: self.generation,
            ..InputSync::default()
        };
    }

    /// After a command or a cursor move: the textarea should mirror
    /// `selected` (the selections' text), or be in caret mode when it is
    /// `None`. A reset to send, if one is needed and none is on its way.
    #[must_use = "an unsent reset is waited for forever; see InputSync::restart"]
    pub fn want(&mut self, selected: Option<&str>) -> Option<Reset> {
        if self.composing || self.pending.is_some() {
            return None;
        }
        let needed = match selected {
            Some(t) => !(self.mirror && self.shadow == t),
            None => {
                self.mirror
                    || self.shadow.len() > MAX_SHADOW
                    || (self.moved && !self.shadow.is_empty())
            }
        };
        if !needed {
            return None;
        }
        self.moved = false;
        self.generation += 1;
        let reset = Reset {
            generation: self.generation,
            expect: self.shadow.clone(),
            value: selected.unwrap_or("").to_owned(),
            select_all: selected.is_some(),
        };
        self.pending = Some(reset.clone());
        Some(reset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn typing_appends_and_autocorrect_rewrites() {
        let mut s = InputSync::new();
        assert_eq!(
            s.on_input("a"),
            Effect::Edit {
                delete: 0,
                insert: "a".into()
            }
        );
        assert_eq!(
            s.on_input("ab"),
            Effect::Edit {
                delete: 0,
                insert: "b".into()
            }
        );
        assert_eq!(s.on_input("ab"), Effect::None);
        let mut s = InputSync::new();
        let _ = s.on_input("teh ");
        assert_eq!(
            s.on_input("the "),
            Effect::Edit {
                delete: 3,
                insert: "he ".into()
            }
        );
    }

    #[test]
    fn mirror_mode_replaces_the_selection() {
        let mut s = InputSync::new();
        let r = s.want(Some("xylo")).unwrap();
        assert!(r.select_all);
        assert_eq!(s.want(Some("xylo")), None, "one reset at a time");
        s.on_ack(r.generation);
        assert_eq!(s.want(Some("xylo")), None, "already mirrored");
        // Typing "x" over "xylo" shares a prefix, but replaces it all.
        assert_eq!(s.on_input("x"), Effect::Replace("x".into()));
        let mut s = InputSync::new();
        let r = s.want(Some("cut me")).unwrap();
        s.on_ack(r.generation);
        assert_eq!(s.on_input(""), Effect::Replace(String::new()), "cut");
    }

    #[test]
    fn composition_commits_once_whichever_event_comes_first() {
        // compositionend, then the last input.
        let mut s = InputSync::new();
        s.on_composition_start();
        assert_eq!(s.on_input("ni"), Effect::None);
        s.on_composition_update("ni");
        assert_eq!(s.preedit(), "ni");
        assert_eq!(
            s.on_composition_end("你"),
            Effect::Edit {
                delete: 0,
                insert: "你".into()
            }
        );
        assert_eq!(s.on_input("你"), Effect::None);
        // The last input, then compositionend.
        let mut s = InputSync::new();
        s.on_composition_start();
        assert_eq!(s.on_input("你"), Effect::None);
        assert_eq!(
            s.on_composition_end("你"),
            Effect::Edit {
                delete: 0,
                insert: "你".into()
            }
        );
    }

    #[test]
    fn a_reset_overtaken_by_typing_is_refused_and_retried() {
        let mut s = InputSync::new();
        let long = "x".repeat(MAX_SHADOW + 1);
        let _ = s.on_input(&long);
        let r = s.want(None).unwrap();
        // The page typed "y" before the reset ran: nack with its value.
        let e = s.on_nack(r.generation, &format!("{long}y"));
        assert_eq!(
            e,
            Effect::Edit {
                delete: 0,
                insert: "y".into()
            }
        );
        assert!(s.want(None).is_some(), "asks again");
    }

    /// The page as a model: a textarea value and the events it sends.
    #[derive(Debug, Clone)]
    enum Ev {
        Input(String),
        Ack(u64),
        Nack(u64, String),
        CompStart,
        CompEnd(String),
    }

    #[derive(Debug, Clone)]
    enum Op {
        Type(char),
        Compose(String, bool),
        /// Rust handles its next event.
        Rust,
        /// Rust asks for a reset (caret mode).
        Reset,
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            4 => proptest::char::range('a', 'z').prop_map(Op::Type),
            1 => ("[一-十]{1,3}", any::<bool>()).prop_map(|(s, b)| Op::Compose(s, b)),
            4 => Just(Op::Rust),
            2 => Just(Op::Reset),
        ]
    }

    proptest! {
        /// Whatever the order of typing, resets and composition, every
        /// character reaches the note once.
        #[test]
        fn no_keystroke_is_lost_or_doubled(ops in proptest::collection::vec(op(), 1..80)) {
            let mut sync = InputSync::new();
            let mut doc = String::new();
            let mut expected = String::new();
            let mut value = String::new();
            let mut queue: std::collections::VecDeque<Ev> = Default::default();
            // Resets sent, not yet run by the page.
            let mut evals: std::collections::VecDeque<Reset> = Default::default();
            let mut force = false;
            let apply = |e: Effect, doc: &mut String| match e {
                Effect::None => {}
                Effect::Replace(t) => doc.push_str(&t),
                Effect::Edit { delete, insert } => {
                    for _ in 0..delete { doc.pop(); }
                    doc.push_str(&insert);
                }
            };
            let run_page = |evals: &mut std::collections::VecDeque<Reset>, value: &mut String, queue: &mut std::collections::VecDeque<Ev>| {
                while let Some(r) = evals.pop_front() {
                    if *value == r.expect {
                        *value = r.value.clone();
                        queue.push_back(Ev::Ack(r.generation));
                    } else {
                        queue.push_back(Ev::Nack(r.generation, value.clone()));
                    }
                }
            };
            for op in ops.into_iter().chain(std::iter::repeat_n(Op::Rust, 200)) {
                match op {
                    Op::Type(c) => {
                        run_page(&mut evals, &mut value, &mut queue);
                        value.push(c);
                        expected.push(c);
                        queue.push_back(Ev::Input(value.clone()));
                    }
                    Op::Compose(text, end_first) => {
                        run_page(&mut evals, &mut value, &mut queue);
                        queue.push_back(Ev::CompStart);
                        let before = value.clone();
                        queue.push_back(Ev::Input(format!("{before}pinyin")));
                        value = format!("{before}{text}");
                        expected.push_str(&text);
                        if end_first {
                            queue.push_back(Ev::CompEnd(text));
                            queue.push_back(Ev::Input(value.clone()));
                        } else {
                            queue.push_back(Ev::Input(value.clone()));
                            queue.push_back(Ev::CompEnd(text));
                        }
                    }
                    Op::Reset => force = true,
                    Op::Rust => {
                        let Some(ev) = queue.pop_front() else {
                            run_page(&mut evals, &mut value, &mut queue);
                            continue;
                        };
                        let e = match ev {
                            Ev::Input(v) => sync.on_input(&v),
                            Ev::Ack(g) => { sync.on_ack(g); Effect::None }
                            Ev::Nack(g, v) => sync.on_nack(g, &v),
                            Ev::CompStart => { sync.on_composition_start(); Effect::None }
                            Ev::CompEnd(d) => sync.on_composition_end(&d),
                        };
                        apply(e, &mut doc);
                        if force {
                            // Pretend the shadow is long, as after much typing.
                            if let Some(r) = sync.want_forced() {
                                evals.push_back(r);
                                force = false;
                            }
                        } else if let Some(r) = sync.want(None) {
                            evals.push_back(r);
                        }
                    }
                }
            }
            prop_assert_eq!(doc, expected);
        }
    }

    impl InputSync {
        /// A caret-mode reset now, however short the shadow (tests).
        fn want_forced(&mut self) -> Option<Reset> {
            if self.composing || self.pending.is_some() {
                return None;
            }
            self.mirror = true;
            let r = self.want(None);
            self.mirror = false;
            r
        }
    }

    #[test]
    fn a_caret_move_empties_the_textarea_and_restart_forgets_a_lost_reset() {
        let mut s = InputSync::new();
        let _ = s.on_input("teh");
        assert_eq!(s.want(None), None, "typing stays for autocorrect");
        s.caret_moved();
        let r = s.want(None).expect("typing elsewhere is dropped");
        assert_eq!((r.expect.as_str(), r.value.as_str()), ("teh", ""));
        // The answer never comes (the page reloaded): no reset is sent
        // until the sync restarts.
        s.caret_moved();
        assert_eq!(s.want(Some("x")), None);
        s.restart();
        let r2 = s.want(Some("x")).expect("asks again after a restart");
        assert!(r2.generation > r.generation, "generations never repeat");
        assert_eq!(r2.expect, "");
    }
}
