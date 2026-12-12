---
phase: 4
title: "Extensions from Open VSX"
status: pending
priority: P3
effort: "4d+"
dependencies: [1]
---

# Phase 4: Extensions from Open VSX

## Goal

Add declarative parts of VS Code extensions, as ADR 0027 decided: language
servers by recipe, snippets, colour themes and language settings. No
extension JavaScript runs.

## Current state (audit 2026-12-12)

- **Decided:** ADR 0027 (accepted). Extensions come from Open VSX and are
  used declaratively.
- **Not built:** nothing downloads or reads a `.vsix`.
- **Servers:** known servers come from `monk-lsp/src/servers.rs`, a table
  of programs found on `PATH`.
- **Network:** the app goes online only on request (the theme store is the
  model to copy: an explicit action, then a check, then an install).

## Steps

1. **Settings › Code › Extensions:**
   - Search Open VSX (`/api/-/search`) on request.
   - Install a `.vsix`, checked against the registry's sha256.
   - Unpack to `<data dir>/extensions/<id>-<version>/`.
   - Pre-release switch, update, remove.
2. **Read `package.json` contributions:**
   - `languages` (extensions, comments, brackets);
   - `snippets` (into the completion list);
   - `themes` (colour themes for the code view, mapped onto the stylesheet
     variables).
3. **Language servers by recipe:** a small table that maps an extension id
   to how its server is found or downloaded. rust-analyzer first: the
   extension ships the binary per platform.
4. **TextMate grammars:** last, and only if a TextMate engine is chosen. It
   needs an ADR (next free number) weighing `syntect`'s TextMate support
   against leaving grammars to tree-sitter.
5. **Docs:** `code-editor.md` (Extensions), `app.md`.

## Tests

- Install from a local fixture `.vsix`: the checksum is checked, and a
  wrong one is refused.
- Contributions read from fixture `package.json` files.
- `dioxus-ssr` for the Extensions page.

## Success criteria

- [ ] PLAN.md 4.6 "Extensions from Open VSX" ticked
- [ ] "TextMate grammars" ticked, or kept open with the ADR's answer
