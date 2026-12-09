---
name: review-probe-setup
description: How to build out-of-tree probe crates against monk crates during read-only reviews (toolchain, gate stall, clean export)
metadata:
  type: reference
---

Read-only reviews of monk-note often need a scratch probe crate (path deps on crates/*).

- The workspace manifest needs the beta toolchain (`trim-paths`); an out-of-tree crate
  does not pick up rust-toolchain.toml, so build with `cargo +beta`.
- The scratch crate needs its own empty `[workspace]` table.
- `ak host gate -- cargo ...` stalled indefinitely (2026-12-08) while `ak host status`
  flagged /tmp space LOW; running cargo directly worked.
- Other agents may be editing the working tree; to test a specific commit, use
  `git archive <sha> | tar -x -C <scratch>` and build there with CARGO_TARGET_DIR in scratch.
- Simplest probe: drop a `tests/probe.rs` into a crate of the `git archive` export and run
  `cargo test -p <crate> --test probe -- --nocapture` there (plain cargo; the export carries
  rust-toolchain.toml). graph tests take `index_vault` + `relate` in a tempdir.
- `relate` is on PATH; a fresh store without schema returns `IndexDoesNotExist: note_text`
  for fulltext queries.
- 2026-12-08 (phase 14 review): `ak host gate --max-wait 0 -- cargo ...` worked. For the export,
  `CARGO_TARGET_DIR=<repo>/target cargo test/clippy` reuses deps (fast; /tmp is low on space).
- Dioxus 0.7.10 facts useful in UI reviews: `initial_value` sets `defaultValue` (stops repainting once
  the user types); duplicate keys hit a `debug_assert!` in dioxus-core diff/iterator.rs; the desktop
  drag_drop handler blocks HTML5 DnD on Windows unless `with_disable_drag_drop_handler(true)`.
