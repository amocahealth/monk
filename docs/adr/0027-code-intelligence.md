# 0027. Code editing: tree-sitter in Rust, language servers over LSP, extensions from Open VSX used declaratively

- Status: Accepted (the code editor and language servers are in; extensions are planned in PLAN.md)
- Date: 2026-12-12

## Context

People keep code next to their notes (scripts, snippets, whole projects),
and asked for "the code editor power of Zed" with VS Code's extensions,
such as rust-analyzer. Today Monk shows any file that is not a note,
a view, a board, a PDF or an image as "can't be shown here yet".

Facts that shape the choice:

- Monk's editor engine (ADR 0023) already has a rope, several cursors,
  grouped undo and display chunks, and parses Markdown with tree-sitter.
- Microsoft's Visual Studio Marketplace terms allow its extensions to be
  installed and used only with Microsoft's Visual Studio products. Open VSX
  (open-vsx.org, Eclipse Foundation) is the open registry used by VSCodium,
  Gitpod and Theia. rust-analyzer is published there (`rust-lang.rust-analyzer`,
  verified, with pre-release builds and one VSIX per platform that bundles
  the server binary at `extension/server/rust-analyzer`).
- A VS Code extension is JavaScript run against VS Code's own extension
  API. Running one as is means a Node.js process that implements that API
  (what Theia does): a large project, and code from strangers with the
  user's rights.
- Zed does not run VS Code extensions. It colours with tree-sitter and gets
  completions, diagnostics and navigation from language servers over the
  Language Server Protocol. Most of what a VS Code language extension gives
  is its language server, which can be run the same way.

## Decision

- **Colours come from tree-sitter grammars compiled into Monk**, each with
  the grammar's own highlights query (`monk-editor/src/lang.rs`). Capture
  names map to Monk's token classes, which themes colour through the
  `--code-*` variables (ADR 0025). The tree is kept up to date with
  incremental parsing (`Tree::edit`, then a parse that reuses it). A file
  over 2 MB is edited as plain text.
- **The code editor runs on the editor engine**: the same rope, cursors and
  undo as source mode, drawn by the app from the engine's chunks, with
  input through one hidden textarea so input methods, copy and paste work.
  Only the lines near the view are drawn.
- **Code files are vault files like notes**: read and saved through
  `monk-vault` (hash-checked, atomic, history first). A file is text the
  editor opens by its name (`monk_vault::TEXT_EXTS`, `TEXT_NAMES`), up to
  5 MB and valid UTF-8.
- **Code intelligence comes from language servers over LSP**, run as
  child processes, only in a folder the user trusts (ADR 0026). The client
  is Monk's own (`monk-lsp`), on threads rather than an async runtime, with
  the protocol's types from `lsp-types`. It offers UTF-8 positions and
  falls back to UTF-16, and sends incremental changes when the server takes
  them. Each server runs in its own process group so its children stop
  with it. A server's edits (rename, code actions, its own `applyEdit`)
  are never applied on arrival: they become file changes the user reviews,
  saved hash-checked through `monk-vault`. Monk finds servers on `PATH` or
  where `code.toml` says; it does not download them.
- **Extensions will come from Open VSX, never the Visual Studio
  Marketplace, and are used declaratively.** Monk reads what an extension
  declares (its bundled language server, language settings, snippets,
  colour themes) and never runs its JavaScript. A language server that is
  itself a Node program runs with `node` from `PATH`, and Monk says so.
  Downloads are checked against the sha256 Open VSX publishes. The network
  is used only when the user opens the extensions view or installs or
  updates one.

## Consequences

- Code files open, colour, edit with several cursors and save today, with
  no extension and no network. With a server on `PATH` and a trusted
  folder, they also get problems, completion, hover, navigation, rename and
  formatting.
- A server is a program the user installed, with the user's rights. Trust
  limits where it starts, not what it does once started.
- Each bundled grammar adds to the binary (about 13 grammars), and its
  query decides the colours: TOML's query, for one, colours keys as types.
- Extension features that need VS Code's API (commands, webviews, custom
  views, debuggers) will not work, and the extensions view must say so per
  extension.
- TextMate grammars in extensions are not used until Monk has a TextMate
  engine (syntect cannot read VS Code's JSON grammars).
