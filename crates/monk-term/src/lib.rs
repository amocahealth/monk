//! Terminals for Monk (docs/terminal.md, docs/adr/0035), with no GUI.
//!
//! A [`Terminal`] runs a program (a shell, Claude Code, ...) on a PTY
//! (ConPTY on Windows), parses what it prints with Alacritty's terminal
//! emulator on a reader thread, and gives the window a [`Snapshot`] of the
//! screen to draw: rows of styled runs and the cursor. What the user types
//! goes back through [`keys`], which turns a key press as the webview
//! reports it into the bytes a terminal sends. [`Screen`] is the same
//! emulator without a process, for tests.
//!
//! Nothing here draws: `monk-desktop` turns snapshots into rows of spans.

mod events;
pub mod keys;
mod links;
mod screen;
mod session;

pub use events::{Exit, Palette};
pub use keys::{Key, Modes, MouseButton};
pub use links::{Link, link_at};
pub use screen::{Color, Cursor, CursorShape, Row, Run, Screen, Snapshot, Style};
pub use session::{Spawn, Terminal};

/// Why a terminal could not start.
#[derive(Debug, thiserror::Error)]
pub enum TermError {
    /// The PTY could not be opened or the program could not be started.
    #[error("cannot start {program}: {source}")]
    Spawn {
        /// The program, or `the shell`.
        program: String,
        /// The I/O error.
        source: std::io::Error,
    },
}
