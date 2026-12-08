---
title: "Phase 2: Vault writing completion (PLAN.md phase 1.5, writing)"
status: completed
priority: P1
effort: "3d"
dependencies: [1]
---

# Phase 2: Vault writing completion (PLAN.md phase 1.5, writing)

## Goal

`monk mv` moves attachments and folders. App saves get throttled history
snapshots. Every preview (patch, restore, pull, `--keep both`) shows a real
line diff.

## PLAN.md items covered

- `monk mv` for attachments and folders
- History for app saves, throttled
- `monk restore` and patch previews with a real line diff
- Phase 5's "pull previews and `--keep both` previews": same fix, ticked together

## Current state (audit 2026-12-08)

| Item | State | Evidence |
|---|---|---|
| mv attachments/folders | Not started | `main.rs:762-766` `move_note` resolves notes only |
| App-save history | Partial | `Vault::write_text` (`edit.rs:334-359`) snapshots with reason `save` on every save. No throttle (`history.rs:71` dedupes by hash only) |
| Line diff | Partial | `edit.rs:584-598` `changed_lines` compares by index |

## Files

- Modify: `Cargo.toml` `[workspace.dependencies]` (`similar` for diffs)
- Modify: `crates/monk-vault/src/edit.rs` (diff rendering; folder and attachment `FileOp::Move` plans), `history.rs` (throttle), `fix.rs` (rewrite `![[image.png]]` and `[x](img/a.png)` when the target moves)
- Modify: `crates/monk-cli/src/main.rs` (`mv` accepts any vault file or a folder), `share.rs`/`monk-git` previews if they print their own diff
- Modify: `crates/monk-core/src/config.rs` (`[history] save_interval_secs`, default 300, like Obsidian's file recovery)
- Docs: `docs/cli.md`, `docs/configuration.md`, ADR 0008 note (no decision change)

## Steps

1. Add `similar`. Replace `changed_lines` with a unified diff (context 3, `+`/`-` lines, hunk headers) used by every preview printer. Keep the existing hash checks unchanged.
2. Throttle: `write_text` snapshots only if the newest snapshot of that note is older than `save_interval_secs` or has a different base hash. Patches, moves and trash always snapshot (ADR 0008 unchanged).
3. Attachments: resolve the target as any vault file. Plan the move, plus link fixes for wikilink embeds (by file name: rewrite only if the new name would resolve to a different file, or if the name changed) and for Markdown links (by path).
4. Folders: expand to one `FileOp::Move` per file, plan all link fixes against the post-move resolver, and show one combined preview. Apply them in one transaction-like sequence; on a failure, report what was applied (each op is atomic and history-backed).

## Tests

- Diff: insert, delete, and move-a-block cases render correctly.
- Throttle: two saves within the interval give one snapshot. A save after it gives two.
- `mv img/a.png media/a.png` fixes `![[a.png]]` only when ambiguity requires it, and always fixes `[x](img/a.png)`.
- `mv Projects/ Archive/Projects/` moves every file and keeps every link resolving to the same target (resolve-before == resolve-after test).

## Success criteria

- Every preview command shows hunks.
- Link-resolution equality before and after a folder move on a copy of the example vault.

## Todo

- [x] similar-based unified diff in all previews
- [x] Throttled history for app saves + config
- [x] mv for attachments
- [x] mv for folders
- [x] Docs + PLAN.md ticks (phase 1.5 ×3, phase 5 pull-preview item)
