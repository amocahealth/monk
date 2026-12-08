---
title: "Phase 6: Links and content (PLAN.md phase 1.5)"
status: completed
priority: P1
effort: "5d"
dependencies: [2]
---

# Phase 6: Links and content (PLAN.md phase 1.5)

## Goal

The graph knows about:
- blocks, attachments, callouts, footnotes and highlights
- `%%comments%%`, so links inside them are hidden

Unlinked mentions, merge/extract, outline and random work from the CLI.

## PLAN.md items covered

- Block references as `Block` nodes
- Attachments as `File` nodes, attachments folder, orphan report
- Callouts, footnotes, highlights; `%%comments%%` hide the links inside them
- `monk mentions`
- `monk merge`, `monk extract`
- `monk outline`, `monk random`

## Current state (audit 2026-12-08)

| Item | State | Evidence |
|---|---|---|
| Block refs | Not started | `parse.rs:14-16` captures `^id` as a heading string |
| Attachments | Not started | `resolve.rs:75-100` drops attachment links. `FileKind` exists (`monk-vault/src/lib.rs:80-100`) |
| Callouts/footnotes/highlights | Partial | editor only (`monk-editor/src/render.rs`). The vault parser has none |
| `%%` hides links | **Bug:** marked done in `docs/parity.md` but only `monk-publish/src/lib.rs:430` strips comments. The vault parser indexes links inside `%%…%%` |
| Mentions, merge, extract, outline, random | Not started | |

## Files

- Modify:
  - `crates/monk-vault/src/parse.rs` (strip `%%…%%` like code before link extraction; `^id` anchors and `#^id` targets; callout kinds, footnote defs/refs, highlights recorded as note metadata)
  - `resolve.rs` (attachments resolve to files)
  - `schema.rs` + `docs/data-model.md` (`Block {note_id, block_id}` constraint, `HAS_BLOCK`, `LINKS_TO {block}`; `File {path}` constraint, `EMBEDS`/`LINKS_TO` to `File`)
  - `crates/monk-core/src/config.rs` (`[vault] attachments_folder`, reading `.obsidian/app.json` `attachmentFolderPath` when present)
- Create: `crates/monk-vault/src/compose.rs` (merge/extract plans), `crates/monk-vault/src/mentions.rs`
- CLI: `attachments [--orphans]`, `mentions <note> [--link]`, `merge <a> <b>`, `extract <note> <heading>`, `outline <note>`, `random`
- Share the parsing of callouts, footnotes and highlights between `monk-vault` and `monk-editor` where the grammars match (one source), or document why they differ.
- Docs: `docs/vault-format.md`, `docs/cli.md`, README; fix the parity row.

## Steps

1. **Fix `%%` first**, with a regression test: a link inside `%%…%%` (inline and multi-line) is not indexed.
2. Block refs: `^id` at the end of a paragraph or list item → `Block`. `[[Note#^id]]` → `LINKS_TO {block}` → `Block`, with a `Missing` fallback when the id is absent.
3. Attachments: every non-note file → `File`. Embeds and links resolve to it. `monk attachments --orphans` lists files no note references.
4. Callouts, footnotes, highlights: parsed and stored as counts or lists on the note (search operators in phase 7 use them).
5. Mentions: occurrences of the note's title and aliases in other notes' plain text (not in links, code or comments), case-insensitive on word boundaries. `--link` plans patches that turn chosen mentions into `[[links]]`.
6. Merge: append b into a, rewrite every link to b to point at a, trash b — one combined preview. Extract: move a heading section into a new note, leave a link, and rewrite `[[note#heading]]` links.
7. `monk outline` prints the heading tree. `monk random` prints a random note path (`--open` uses the system opener).

## Outcome

- Departure from step 2: a block link stays `LINKS_TO {block}` to the note
  (not a `Missing` fallback), so backlinks and maps keep counting it; a block
  the note lacks shows as `(missing)` in `monk links` (`Note#^id`).
- Extract moves everything up to the next heading of the same or a higher
  level, footnote definitions included, as Obsidian's note composer does.
- Attachments count as used when a property's value is their path
  (`cover: Attachments/dune.svg`), so a `.base` cards view's images are not
  reported as orphans.
- Editor and vault parse callouts, footnotes and highlights separately: the
  editor needs spans and nesting, the vault only what is there (`content.rs`).

## Tests

- `%%` regression test.
- Block ref parse/resolve; a missing block.
- File resolution by name and by path; orphan report.
- Mentions skip links, code and comments.
- Merge/extract link equality: every former link target still resolves to the intended content.

## Todo

- [x] Fix %%comments%% hiding links (regression test)
- [x] Block nodes + block links
- [x] File nodes + attachments folder + orphan report
- [x] Callouts / footnotes / highlights in the vault parser
- [x] monk mentions (+ --link patches)
- [x] monk merge / monk extract
- [x] monk outline / monk random
- [x] Docs, parity fix, ticks
