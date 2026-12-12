---
phase: 1
title: "More language-server features"
status: pending
priority: P2
effort: "3d"
dependencies: []
---

# Phase 1: More language-server features

## Goal

Use what the client already tells servers it supports, and add inlay hints
and format on save.

## Current state (audit 2026-12-12)

- `monk-lsp/src/client.rs:443-456` announces these capabilities:
  `signatureHelp`, `typeDefinition`, `implementation`, `documentSymbol`,
  `rangeFormatting` and `rename.prepareSupport`, plus `workspace.symbol`
  (:427).
- `monk-app/src/lsp.rs` requests only completion (and resolve), hover,
  definition, references, rename, formatting and code actions.
- The Outline pane shows Markdown headings for notes; code files have no
  outline.

## Steps

1. **Either use each announced capability or stop announcing it.** This
   step is the first commit, so the client never lies to servers.
2. **Signature help:** asked after `(` and `,` (the server's trigger
   characters), shown above the caret, and closed on `)` or Esc.
3. **Type definition and implementation:** commands and palette entries
   next to Go to definition; several results open the references list.
4. **Document symbols in the Outline** for code files (nested, click to go
   there). **Workspace symbols** on Ctrl/Cmd+T: a quick pick that asks as
   you type.
5. **Range formatting:** "Format selection". **prepareRename:** a rename is
   refused early on a symbol that cannot be renamed.
6. **Inlay hints** (`textDocument/inlayHint`, a new capability): drawn as
   chunks the view skips for caret movement. Off by default; turned on in
   `code.toml`, per language.
7. **Format on save:** per language in `code.toml`. Edits come back as data
   and go through the same hash-checked save.

## Tests

- The fake server in `monk-lsp` (feature `fake`) answers each request.
  `monk-app` tests check the mapped results.
- `dioxus-ssr` tests for the signature popup and the symbol picker.
- Against rust-analyzer (skipped without it): signature help inside a call.

## Success criteria

- [ ] PLAN.md "Language servers, more" ticked
- [ ] The capabilities announced equal the requests sent (a unit test compares the two lists)
