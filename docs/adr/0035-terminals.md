# 0035. Terminals: a Rust emulator over a PTY, drawn by Dioxus; agent profiles reviewed or full; worktrees outside the repository

- Status: Accepted
- Date: 2026-12-13

## Context

Users want a terminal panel like VS Code's inside Monk, with several
terminals at once, so that several AI agents (Claude Code, Codex, Gemini
CLI, …) can work on different tasks side by side.

Three rules constrain how it is drawn and what it may do:

- The desktop app's only JavaScript is `monk-desktop/src/bridge.rs`, and
  its stylesheet is compiled in. A JavaScript terminal (xterm.js) would
  break both.
- Nothing writes a vault's files except a change the user approved
  ([ADR 0005](0005-vault-edits-are-reviewed-patches.md)). A terminal runs
  any program, so this cannot be enforced on a shell. It can be kept for an
  agent that is given only Monk's tools.
- In a project, agents that edit the same working tree at once overwrite
  each other's changes.

## Decision

- **Emulation is Rust** (`monk-term`, no GUI): `alacritty_terminal` parses
  the byte stream and keeps the grid and its scrollback (10,000 lines).
  Its `tty` module runs the program on a pseudo-terminal (ConPTY on
  Windows), and its event loop reads it on a thread of its own. The
  emulator answers what programs ask of a terminal itself (cursor position,
  colours, size).
  - `portable-pty`, named in the plan, was not used: alacritty's own tty
    and event loop already do the job and are tested with it.
- **Drawing is Dioxus.** A terminal's screen is a snapshot: rows of runs of
  equally styled text. Each run is drawn as a span, with the theme's 16
  ANSI colours as classes; xterm's 256 colours and true colours are inline.
  - A view redraws only when the reader thread reports a change, at most
    30 times a second. A hidden terminal keeps running but is not drawn.
  - Keys, pasted text and input-method text go into a hidden, uncontrolled
    textarea. Composition (Vietnamese Telex, Chinese, Japanese input) is
    committed once it ends.
  - `bridge.rs` gains small scripts only: measure the cell size and the
    terminal's size, focus the textarea, copy to the clipboard.
- **Profiles say what a terminal runs.**
  - Built in: the user's shell, Claude Code (full), Claude Code (reviewed),
    `monk chat`, and Codex, Gemini CLI, Aider or OpenCode when installed.
  - **Claude Code (reviewed)**, offered only in a vault, runs `claude` with
    Monk's MCP server alone: `--strict-mcp-config`, `--tools ""`,
    `--allowedTools mcp__monk`. These are the arguments of the chat
    provider ([ADR 0028](0028-claude-code-provider.md)), shared through
    `monk_agent::claude_code::reviewed_args`. Its writes become proposals,
    reviewed as for any MCP client.
  - Every other profile, including a shell, is unrestricted. It is labelled
    as such where it is offered.
  - The user's own profiles live in `terminal.toml` in the user's config
    folder, never in a vault. A cloned vault or project therefore never
    runs a command just by being opened.
- **Worktrees, projects only.** "New agent in a worktree" runs `git
  worktree add` on a new branch `monk/<name>` into
  `<data dir>/worktrees/<hash of the repository>/<name>`. The worktree is
  outside the repository, so it is never committed or indexed. Removing it
  uses `git worktree remove`, which refuses while there are uncommitted
  changes.
- **Attention.** A hidden terminal is marked when it rings the bell, ends,
  or goes quiet for 4 s after printing. That covers an agent that finished
  or waits for an answer.
  - OSC 9 and OSC 777 notifications are not read: alacritty's parser does
    not report them.
- **The list is saved** in the folder's `workspace.json` (names, profiles,
  folders, the panel's height). Processes do not survive a restart: each
  terminal comes back as ended, with **Run again**.

## Consequences

- No new JavaScript and no web dependencies. The terminal follows the
  theme and the app's zoom like any other text.
- Drawing is spans in a webview, not a GPU grid. A full-screen redraw of a
  large terminal costs a few milliseconds. A flood of output is parsed off
  the window's thread, and a 20 MB stream is tested to keep snapshots
  under 250 ms.
- Ligatures, double-width cells and images (sixel, kitty) are not drawn
  specially. Wide characters take the width the font gives them.
- After a program exits, alacritty's event loop reads what is left on the
  PTY once (at most 64 KB) and stops. A program that floods output and
  exits in the same instant can lose its last lines. The exit is shown only
  after that last read, so the screen never says "ended" before the
  output it did read.
- A shell or a full agent can change a vault's files without review.
  Monk's watcher then sees the change like any other edit made outside it.
  The panel says so where the profile is chosen.
- Splitting is done with the editor area's panes: a terminal can move to
  an editor tab, and panes put several side by side. The panel itself
  shows one terminal at a time, with a list beside it.
