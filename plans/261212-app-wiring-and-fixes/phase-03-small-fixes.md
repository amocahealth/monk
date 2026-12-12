---
phase: 3
title: "Small fixes"
status: pending
priority: P2
effort: "1.5d"
dependencies: []
---

# Phase 3: Small fixes

## Goal

Fix the small code defects the 2026-12-12 audit found. Each is its own
commit, with a test.

## Steps

1. **Git exclude list.** `monk_git::EXCLUDES` (`monk-git/src/lib.rs:23-38`)
   lacks `.monk/cache/` and `.monk/sync.lock`, which `.monk/.gitignore` has
   (`monk-app/src/lib.rs:187`). Add both.
   - Test: the two lists agree. Make one constant in `monk-core` that both
     use, so they cannot drift again.
2. **`monk bridges --apply` needs `--link`.** Today it silently does
   nothing (`monk-cli/src/research.rs:304-308`). Add
   `#[arg(requires = "link")]`, as `mentions` does (`cli.rs:103`).
3. **`monk export --open` with `--bundle`/`--json`.** The flag is ignored
   (`main.rs:417-423`). Declare it as conflicting with both, or open the
   folder. Conflicting is simpler.
4. **`memory restore --from-neo4j`.** The flag is required but never read.
   [memory in the app phase 3](../261212-memory-in-the-app/phase-03-scheduled-backups.md)
   makes it one of two sources; until then, leave it.
5. **Windows:**
   - `is_same_file` (`monk-vault/src/edit.rs:693`) always returns false off
     Unix, so a rename that only changes case is refused as "exists".
     Compare canonical paths case-insensitively on Windows and macOS.
   - `is_program` (`monk-lsp/src/servers.rs:190`) only checks that the file
     exists. Check the extension against `PATHEXT`.
   - Test both with `cfg(windows)` unit tests; CI's Windows job runs them.
6. **`chrono` → `jiff`** (RUSTSEC-2026-0543).
   - Replace it across the workspace (dates in tasks, periodic notes,
     history and git).
   - Remove the advisory from `deny.toml`'s ignore list.
   - This is the largest item: do it last, alone, with
     `cargo deny check` green.
7. **`cli.rs` help text** was updated in the docs sync (`doctor`, `tasks`).
   Nothing left.

## Success criteria

- [ ] PLAN.md 4.5 "Replace `chrono`" ticked
- [ ] `cargo deny check` passes with no ignored advisory for chrono
