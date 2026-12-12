---
phase: 2
title: "```query blocks in notes"
status: pending
priority: P3
effort: "1.5d"
dependencies: []
---

# Phase 2: ```query blocks in notes

## Goal

Build the embedded searches docs/parity.md promises. A ` ```query ` block
in a note shows live results in the app, as Obsidian's embedded search does.

## Current state (audit 2026-12-12)

- **Docs:** `docs/parity.md` lists "Saved and embedded searches: Bases,
  ` ```query ` blocks". Since 2026-12-12 it marks query blocks as planned.
- **Code:** nothing in `monk-vault/src/parse.rs` or
  `monk-desktop/src/ui/markdown.rs` handles a `query` fence; it renders as
  a code block.
- **What exists:** ` ```base ` blocks are parsed into `Note.base_blocks`
  and drawn by the app, and `monk search` evaluates Obsidian's operators
  over the scan (`monk-vault` search).

## Steps

1. **Parse.** Obsidian's ` ```query ` body is a search string (its
   operators). Optionally allow `cypher:` as a first line for a read-only
   Cypher query. Store the blocks as `Note.query_blocks`, like
   `base_blocks`. The graph property needs a `schema.rs` and
   `data-model.md` change.
2. **Render in the app:**
   - Run the search over the scan, or the Cypher with a read-only handle,
     capped at `row_limit`.
   - Show the matching notes with lines, as the Search pane does, and
     refresh on save.
3. **`monk publish` and `monk export`:** a block renders as its body in a
   `<pre>`, because published pages run no queries. Document this.
4. **Docs:** `vault-format.md` (What Monk reads), `parity.md` (row back to
   done), `app.md`.

## Tests

- The parser finds blocks, but not blocks inside other fences.
- Results equal `monk search` for the same string.
- Cypher in a block cannot write (the read-only handle's error is shown).

## Success criteria

- [ ] `docs/parity.md` "Saved and embedded searches" is done
