# The code editor

Code files open in Monk's code editor: Rust, Python, TypeScript, a
`Makefile`, a log. They can be in a vault, or in any folder opened as a
project ([app.md](app.md#projects), [ADR 0026](adr/0026-projects.md)), which
adds a `.gitignore`-aware file tree and search and replace across files.
The editor is built on the same Rust editor engine as source mode
([ADR 0023](adr/0023-rust-editor-engine.md)) and colours code with
tree-sitter ([ADR 0027](adr/0027-code-intelligence.md)). Language servers
(rust-analyzer, gopls, clangd, pyright, ...) add problems, completion,
hover, go to definition, references, rename, formatting and code actions.
Signature help, inlay hints, symbols and extensions from Open VSX are next
([PLAN.md](../PLAN.md), the code editor phase;
[the plan](../plans/261212-code-editor-remainder/plan.md)).

## Which files

A file opens in the code editor when its extension or name says it is text:
source code (`.rs`, `.py`, `.ts`, `.go`, `.c`, ...), configuration (`.toml`,
`.yaml`, `.json`, `.ini`, `.env`), web files, logs and `.txt`, and names such
as `Makefile`, `Dockerfile`, `LICENSE` and `.gitignore`. The full lists are
`TEXT_EXTS` and `TEXT_NAMES` in `crates/monk-vault/src/lib.rs`. A file over
5 MB, or one that is not UTF-8, is not opened.

It is saved like a note: shortly after you stop typing (or with Ctrl/Cmd+S),
only if the file has not changed on disk since it was read, atomically, with
the version it replaces kept in the note history. A change made by another
program reloads the file when there are no unsaved edits, keeping the
cursors where they were; otherwise the top bar offers the disk version or
yours.

## Languages

Colours come from these grammars, built into Monk: Rust, Python, JavaScript
(and JSX), TypeScript (and TSX), JSON, TOML, YAML, Go, C, C++, shell, HTML
and CSS. Every other text file is edited as plain text. The colours are the
theme's code colours (`--code-keyword`, `--code-string`, ... in
[themes.md](themes.md)). A file over 2 MB is edited without colours.

Each language also sets how comments look, which brackets match and close
themselves, and one level of indent (Go: a tab; Python and Rust: four
spaces; most others: two).

## Editing

- **Several cursors.** Alt+click adds a cursor; Ctrl/Cmd+D adds the next
  match of the selection; Ctrl/Cmd+Shift+L puts a cursor on every match;
  Ctrl/Cmd+Alt+Up/Down adds one above or below; Shift+Alt+I splits a
  selection of several lines into one selection per line. Typing, deleting and pasting happen at every
  cursor. Esc goes back to one.
- **Brackets and quotes close themselves** before a space, the end of the
  line or another closing bracket. Typing the closing one steps over it,
  Backspace between an empty pair removes both, and typing a bracket over a
  selection wraps it.
- **Enter keeps the indent**, adds a level after an opening bracket (or a
  Python `:`), and puts the closing bracket on its own line.
- **The selection grows along the code**: Shift+Alt+Right selects the
  word, then the expression around it, the statement, the block;
  Shift+Alt+Left goes back.
- **Find and replace** (Ctrl/Cmd+F, Ctrl/Cmd+H): case, whole word and regular
  expression switches; Enter and Shift+Enter step through the matches,
  Alt+Enter (or **All**) puts a cursor on each. With a regular expression,
  `$1` in the replacement is the first group. **Replace all** is one undo
  step.
- Input methods (Vietnamese Telex, Chinese, Japanese, ...) work: the text
  being composed is shown underlined at the caret, and goes in once.

## Keys

| Key | Does |
|---|---|
| Ctrl/Cmd+D | Select the word, then add the next match as a cursor |
| Ctrl/Cmd+Shift+L | A cursor on every match of the selection |
| Alt+click | Add a cursor (or remove one) |
| Ctrl/Cmd+Alt+Up/Down | Add a cursor above or below |
| Shift+Alt+I | Split a selection of several lines into one per line |
| Alt+Up/Down | Move the lines up or down |
| Shift+Alt+Up/Down | Copy the lines |
| Ctrl/Cmd+Shift+K | Delete the lines |
| Ctrl/Cmd+L | Select the line (again: the next one too) |
| Ctrl/Cmd+/ | Comment or uncomment the lines |
| Tab, Shift+Tab, Ctrl/Cmd+], Ctrl/Cmd+[ | Indent, outdent |
| Shift+Alt+Right/Left | Grow or shrink the selection along the code |
| Ctrl/Cmd+Shift+\\ | Go to the matching bracket |
| Ctrl/Cmd+F, Ctrl/Cmd+H, F3 | Find, replace, next match |
| Ctrl/Cmd+G | Go to a line (`120` or `120:8`) |
| Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y | Undo, redo |

In a code tab these keys go to the editor first: Ctrl/Cmd+D, for one, adds
a cursor there instead of opening today's note. Keys the editor does not use
(Ctrl/Cmd+P, Ctrl/Cmd+O, Ctrl/Cmd+W, ...) still reach the app.

## Language servers

A language server is a program that knows a language: rust-analyzer for
Rust, gopls for Go, and so on. Monk runs one per language and folder as a
child process and talks to it over the Language Server Protocol, as Zed and
VS Code do. Monk does not ship servers: it uses the ones on your `PATH`, or
the command you name in **Settings › Code**.

| Language | Server Monk looks for |
|---|---|
| Rust | `rust-analyzer` |
| Go | `gopls` |
| C, C++ | `clangd` |
| Python | `pyright-langserver`, else `basedpyright-langserver` |
| JavaScript, TypeScript | `typescript-language-server` |
| TOML | `taplo` |
| Shell | `bash-language-server` |
| JSON, YAML, CSS, HTML | `vscode-json-language-server`, `yaml-language-server`, `vscode-css-language-server`, `vscode-html-language-server` |

**Trust first.** A language server runs code from the folder it serves
(build scripts, procedural macros), so Monk starts one only in a folder you
trust ([ADR 0026](adr/0026-projects.md)). The first time a code file opens
in a folder you have not trusted, and a server would serve it, a banner
asks: **Trust folder** starts the server and remembers the folder in
`trust.toml`; **Not now** keeps the folder restricted for this window: the
editor works, and no server starts. Settings › Code lists the trusted
folders and removes them.

Each server serves the nearest folder that is its project: for Rust the
outermost folder with a `Cargo.toml` (the workspace), for Go the nearest
`go.mod`, for Python a `pyproject.toml`, and so on; else the vault or
project. A server that exits on its own is started again after 1, 2 and 4
seconds, at most three times. Servers stop with the window.

What a server gives:

- **Problems**: errors and warnings are underlined, marked in the gutter and
  counted in the status bar; hovering one shows its message. The
  **Problems** pane lists them for every open file; F8 and Shift+F8 step
  through the open file's.
- **Completion** opens as you type a name, or after a character the server
  names (`.` or `::` in Rust), or with Ctrl+Space. The list filters as you
  type; Enter or Tab inserts, Esc closes. The selected item's documentation
  shows beside the list. A snippet (`println!("$1")`) puts the caret in its
  first field; Tab and Shift+Tab move between fields. Imports a completion
  brings are added too, in the same undo step.
- **Hover**: rest the mouse on a name, or press Ctrl/Cmd+K then
  Ctrl/Cmd+I, for its type and documentation.
- **Go to definition** (F12, or Ctrl/Cmd+click) opens the file at the
  definition. **References** (Shift+F12) lists every use in the Search
  pane, each opening at its line.
- **Rename** (F2) asks for the new name, then shows every file's change.
  Nothing is written until you press **Apply to N files**, and then each file is saved
  hash-checked, with its old version in the history, so a file that changed
  in the meantime is left alone. **Code actions** (Ctrl/Cmd+.) and edits a
  server asks for on its own are reviewed the same way.
- **Format** (Shift+Alt+F) formats the file as one undo step.
- While a server works (rust-analyzer indexing), the status bar says so.

| Key | Does |
|---|---|
| Ctrl+Space | Complete |
| F12, Ctrl/Cmd+click | Go to definition |
| Shift+F12 | Find references |
| F2 | Rename |
| Ctrl/Cmd+. | Code actions |
| Shift+Alt+F | Format the file |
| Ctrl/Cmd+K Ctrl/Cmd+I | Hover at the caret |
| F8, Shift+F8 | Next, previous problem |

Not there yet: signature help, inlay hints, symbols (in the Outline and
with Ctrl/Cmd+T), format on save, servers from extensions.

## How it is drawn

Lines are 20 pixels high, so the editor knows which lines are in view from
the scroll position and draws only those (and some around them); the rest
of the file is empty room of the right height. A 50,000-line file scrolls
like a short one. Long lines scroll sideways rather than wrap. The text is
always inserted as text, never as HTML.

## Code

| Where | What |
|---|---|
| `crates/monk-editor/src/lang.rs` | The languages: names, comments, brackets, indent, grammars and their highlights queries |
| `crates/monk-editor/src/engine/code.rs` | A code file's tree: incremental parsing, colours for a range, growing the selection |
| `crates/monk-editor/src/engine/coding.rs` | Code editing: indent, pairs, comments, brackets, go to line |
| `crates/monk-editor/src/find.rs` | Find and replace |
| `crates/monk-editor/src/code.rs` | The code editor's model: keys, the hidden textarea, clicks, find, the window of lines |
| `crates/monk-desktop/src/ui/code.rs`, `actions/code.rs` | The view and its events |
| `crates/monk-vault/src/project.rs` | A project's file list, following `.gitignore`, and the watcher's ignore rules |
| `crates/monk-app/src/project.rs`, `grep.rs` | A project's state folder and workspace trust; search and reviewed replace across files |
| `crates/monk-desktop/src/ui/search.rs`, `actions/search.rs` | A project's Search pane |
| `crates/monk-lsp/` | The LSP client: JSON-RPC over stdio, position encodings (UTF-8, UTF-16), document sync, the known servers and how a server's root is found; a fake server for tests |
| `crates/monk-app/src/lsp.rs`, `code.rs` | The window's servers: trust, start and restart, problems, requests, edits turned into reviewed file changes; `code.toml` |
| `crates/monk-editor/src/complete.rs`, `snippet.rs` | The completion list and snippets with tab stops |
| `crates/monk-desktop/src/actions/lsp.rs` | Asking the servers and drawing their answers |
