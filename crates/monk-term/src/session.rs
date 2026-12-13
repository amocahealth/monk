//! A program running in a terminal: Alacritty's PTY (ConPTY on Windows)
//! and its reader thread, which parses the output into the emulator as it
//! arrives. The window takes a [`Snapshot`] when told something changed.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Term;
use alacritty_terminal::tty::{self, Shell};

use crate::TermError;
use crate::events::{Exit, Listener, Palette};
use crate::keys::{self, Key, Modes, MouseButton};
use crate::screen::{self, Size, Snapshot, modes_of, new_term, window_size};

/// What to run, and where.
#[derive(Debug, Clone, Default)]
pub struct Spawn {
    /// The program; `None` runs the user's shell.
    pub program: Option<String>,
    /// Its arguments.
    pub args: Vec<String>,
    /// The folder it starts in; `None`: the user's home.
    pub cwd: Option<PathBuf>,
    /// Environment variables on top of Monk's own (and of `TERM`,
    /// `COLORTERM` and `TERM_PROGRAM`, which Monk sets).
    pub env: Vec<(String, String)>,
    /// Columns.
    pub cols: u16,
    /// Lines.
    pub rows: u16,
}

/// A running (or finished) program in a terminal.
pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
    sender: EventLoopSender,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("title", &self.listener.title())
            .field("exit", &self.listener.exit())
            .finish_non_exhaustive()
    }
}

impl Terminal {
    /// Start `spec`. `on_change` is called (on the reader thread) whenever
    /// the screen, the title or the program's state changes: the window
    /// wakes and takes a snapshot.
    pub fn spawn(
        spec: Spawn,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Result<Terminal, TermError> {
        let size = window_size(spec.cols, spec.rows, 8, 16);
        let mut env: HashMap<String, String> = [
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("TERM_PROGRAM", "Monk"),
            ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        env.extend(spec.env);
        let program = spec
            .program
            .clone()
            .unwrap_or_else(|| "the shell".to_owned());
        let options = tty::Options {
            shell: spec.program.map(|p| Shell::new(p, spec.args)),
            working_directory: spec.cwd,
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: true,
        };
        let spawn_err = |source| TermError::Spawn {
            program: program.clone(),
            source,
        };
        let pty = tty::new(&options, size, 0).map_err(spawn_err)?;
        let listener = Listener::new(size, Box::new(on_change));
        let term = Arc::new(FairMutex::new(new_term(listener.clone(), size)));
        let event_loop =
            EventLoop::new(term.clone(), listener.clone(), pty, true, false).map_err(spawn_err)?;
        let sender = event_loop.channel();
        listener.connect(sender.clone());
        // The reader thread ends when the program does, or on shutdown.
        drop(event_loop.spawn());
        Ok(Terminal {
            term,
            listener,
            sender,
        })
    }

    /// Send bytes to the program as if typed.
    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.sender.send(Msg::Input(bytes.into()));
        }
    }

    /// The input modes the program set.
    pub fn modes(&self) -> Modes {
        modes_of(*self.term.lock().mode())
    }

    /// Back to the bottom, the selection dropped: what typing does.
    fn typing(&self) {
        let mut term = self.term.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
    }

    /// Send what `key` sends. `false` when it sends nothing (it is the
    /// window's, e.g. Cmd+C).
    pub fn key(&self, key: &Key<'_>) -> bool {
        let Some(bytes) = keys::encode(key, &self.modes()) else {
            return false;
        };
        self.typing();
        self.write(bytes);
        true
    }

    /// Send text from an input method as it is.
    pub fn type_text(&self, text: &str) {
        self.typing();
        self.write(keys::text(text));
    }

    /// Paste `text` (bracketed when the program asked).
    pub fn paste(&self, text: &str) {
        let bytes = keys::paste(text, &self.modes());
        self.typing();
        self.write(bytes);
    }

    /// Tell the program the window gained or lost focus, if it asked.
    pub fn focus(&self, focused: bool) {
        if let Some(b) = keys::focus(focused, &self.modes()) {
            self.write(b);
        }
    }

    /// Make it `cols` × `rows`, with cells of `cell_w` × `cell_h` pixels.
    /// Nothing happens when the size is the same.
    pub fn resize(&self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) {
        let size = window_size(cols, rows, cell_w, cell_h);
        {
            let mut current = self
                .listener
                .0
                .size
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if (current.num_cols, current.num_lines) == (size.num_cols, size.num_lines) {
                *current = size;
                return;
            }
            *current = size;
        }
        self.term.lock().resize(Size {
            cols: size.num_cols.into(),
            rows: size.num_lines.into(),
        });
        let _ = self.sender.send(Msg::Resize(size));
        self.listener.changed();
    }

    /// Columns and lines.
    pub fn size(&self) -> (u16, u16) {
        let s = *self
            .listener
            .0
            .size
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (s.num_cols, s.num_lines)
    }

    /// What the screen shows now.
    pub fn snapshot(&self) -> Snapshot {
        screen::snapshot(&self.term.lock())
    }

    /// Scroll the history: positive goes back.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
        self.listener.changed();
    }

    /// The wheel turned `lines` (positive: away from the user) over screen
    /// `line`, `col`: to the program if it asked for the mouse (and Shift
    /// is not held), as arrow keys to a full-screen program, else through
    /// the history.
    pub fn wheel(&self, lines: i32, line: u16, col: u16, key: &Key<'_>) {
        let modes = self.modes();
        if modes.mouse() && !key.shift {
            let button = if lines > 0 {
                MouseButton::WheelUp
            } else {
                MouseButton::WheelDown
            };
            for _ in 0..lines.unsigned_abs() {
                if let Some(b) = keys::mouse(button, true, line, col, key, &modes) {
                    self.write(b);
                }
            }
        } else if let Some(b) = keys::wheel_as_keys(lines, &modes) {
            self.write(b);
        } else {
            self.scroll(lines);
        }
    }

    /// A button pressed or released at screen `line`, `col`, sent to the
    /// program if it asked for the mouse and Shift is not held. `false`
    /// when it was not sent, so the click selects text instead.
    pub fn mouse(
        &self,
        button: MouseButton,
        pressed: bool,
        line: u16,
        col: u16,
        key: &Key<'_>,
    ) -> bool {
        if key.shift {
            return false;
        }
        match keys::mouse(button, pressed, line, col, key, &self.modes()) {
            Some(b) => {
                self.write(b);
                true
            }
            None => false,
        }
    }

    /// Start selecting at a screen position (`word`: by words).
    pub fn select_start(&self, line: u16, col: u16, word: bool) {
        screen::select_start(&mut self.term.lock(), line, col, word);
        self.listener.changed();
    }

    /// Extend the selection to a screen position.
    pub fn select_to(&self, line: u16, col: u16) {
        screen::select_to(&mut self.term.lock(), line, col);
        self.listener.changed();
    }

    /// Drop the selection.
    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
        self.listener.changed();
    }

    /// The selected text.
    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string()
    }

    /// The palette Monk answers colour queries with.
    pub fn set_palette(&self, palette: Palette) {
        *self
            .listener
            .0
            .palette
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = palette;
    }

    /// Bumped by every change: equal numbers mean an equal screen.
    pub fn generation(&self) -> u64 {
        self.listener.generation()
    }

    /// The title the program set (OSC 0 or 2).
    pub fn title(&self) -> Option<String> {
        self.listener.title()
    }

    /// How many times the bell rang.
    pub fn bells(&self) -> u64 {
        self.listener.bells()
    }

    /// How the program ended; `None` while it runs.
    pub fn exit(&self) -> Option<Exit> {
        self.listener.exit()
    }

    /// When it last printed something.
    pub fn last_output(&self) -> Option<Instant> {
        self.listener.last_output()
    }

    /// Text the program asked to copy (OSC 52), once.
    pub fn take_clipboard(&self) -> Option<String> {
        self.listener.take_clipboard()
    }

    /// Stop the program (it gets a hang-up) and the reader thread.
    pub fn shutdown(&self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.shutdown();
    }
}
