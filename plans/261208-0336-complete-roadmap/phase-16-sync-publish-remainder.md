---
title: "Phase 16: Git in the app, publish additions, large files (PLAN.md phase 5 remainder)"
status: todo
priority: P2
effort: "4d"
dependencies: [2, 6, 12, 14]
---

# Phase 16: Git in the app, publish additions, large files (PLAN.md phase 5 remainder)

## Goal

The app does git sync with the reviewed pull preview. `monk publish` supports
transclusion, tag pages, rendered math/Mermaid and folder include/exclude.
Large files in pulls are caught.

## PLAN.md items covered

- Git in the app: status, sync button with pull preview, auto-commit while the app runs, print a note
- `monk publish`: `![[Note]]` transclusion, tag pages, math and Mermaid, `[publish]` include/exclude
- Git LFS and large attachments: skip or warn over a size limit
- (Pull preview line diff: ticked by phase 2)

## Current state (audit 2026-12-08)

- `monk-app` and `monk-desktop` do not depend on `monk-git`. Auto-commit
  lives in `monk-cli/src/share.rs:120-143`.
- Publish renders only asset embeds (`monk-publish/src/html.rs:197-240`) and
  shows tags as text.
- `PublishConfig` (`config.rs:74-96`) has no include/exclude.
- No size checks in `monk-git`.

## Files

- Move: the auto-commit scheduler from `monk-cli/src/share.rs` to `monk-git` (or `monk-app`), so the CLI and app share it.
- Modify: `crates/monk-app/src/lib.rs` (git facade: status, plan pull, apply pull, commit), `crates/monk-desktop/src/ui/*` (status-bar git state, sync button → preview modal → apply, print via the webview `window.print()` in `bridge.rs`)
- Modify: `crates/monk-publish/src/html.rs`, `lib.rs` (transclusion with depth limit and cycle guard, of published notes only; tag pages; math/Mermaid via phase 12 renderers), `config.rs` (`[publish] include`, `exclude`)
- Modify: `crates/monk-git/src/lib.rs` (pull plan flags blobs over `[git] max_file_mb`; LFS pointer files detected and reported, never written as content)
- Docs: `docs/app.md`, `docs/cli.md`, `docs/configuration.md`

## Steps

1. Share the auto-commit scheduler; the app runs it while open.
2. App git: status, sync → the same `merge-tree` plan → preview with the phase 2 diff → apply via `FileOp`.
3. Print: the export HTML (`monk export` page) rendered and printed through the webview.
4. Publish:
   - Transclusion of a published note's content or section. An unpublished target shows its link text only (CLAUDE.md rule).
   - Tag pages list published notes only.
   - Include/exclude globs.
5. Large files: warn and skip over the limit; report LFS pointers; `--allow-large`.

## Tests

- A transclusion of an unpublished note leaks no content (assert the body text is absent).
- A cycle guard test.
- Tag pages have no unpublished titles.
- No `https://` in output.
- A pull with a big blob → a warning, and the file is not written.
- `dioxus-ssr` test for the git status bar.

## Todo

- [ ] Shared auto-commit scheduler
- [ ] App git status + sync preview + apply
- [ ] Print a note
- [ ] Publish transclusion / tag pages / math+Mermaid / include-exclude
- [ ] Large-file and LFS guard
- [ ] Docs + ticks
