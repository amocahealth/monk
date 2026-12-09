---
title: "Phase 16: Git in the app, publish additions, large files (PLAN.md phase 5 remainder)"
status: pending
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

## Current state (audit 2026-12-09)

- Only `monk-cli` depends on `monk-git`; `monk-app` and `monk-desktop` do
  not. The app's Settings already edits `git.auto_commit_minutes`
  (`monk-app/src/settings.rs:123`) but nothing in the app acts on it.
- The auto-commit scheduler is `AutoCommit` in `monk-cli/src/share.rs:122-170`,
  driven by `monk watch`. It warns and gives up when the vault is not a
  repository; it never pulls.
- `monk-publish` renders through the editor's render tree
  (`monk_editor::render`, `html.rs:1-6`). It renders only asset embeds
  (`html.rs:197-240`); a note embed is a link. Tags are a `<span>`
  (`html.rs:195`). Math is escaped TeX in `<code class="math">`
  (`html.rs:183-185`); code blocks are not highlighted.
- The renderers publish needs already exist in `monk-editor`, which
  `monk-publish` depends on: `math::to_mathml` (`math.rs:91`),
  `mermaid::to_svg` and `clean_svg` (`mermaid.rs:47-64`),
  `highlight::highlight` (`highlight.rs:124`). Math and Mermaid in published
  pages are wiring, not new code.
- `PublishConfig` (`monk-core/src/config.rs:204-223`) has `title`, `home` and
  `out`; no include/exclude.
- `monk-git` has no size or LFS checks.
- Print: nothing in `monk-desktop` prints. `bridge.rs` is the only
  JavaScript, so `window.print()` goes there (CLAUDE.md rule).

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
