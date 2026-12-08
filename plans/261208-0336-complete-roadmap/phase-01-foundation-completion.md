---
title: "Phase 1: Foundation completion (PLAN.md phase 1)"
status: todo
priority: P1
effort: "4d"
dependencies: []
---

# Phase 1: Foundation completion (PLAN.md phase 1)

## Goal

Close phase 1:
- map filters
- rename detection for a note edited and moved in one step
- `fix-links` for paths with spaces
- incremental edge rebuild
- a 10k-note benchmark that meets the targets

Then check the phase 1 exit criteria.

## PLAN.md items covered

All five open phase 1 items, plus the exit criteria.

## Current state (audit 2026-12-08)

| Item | State | Evidence |
|---|---|---|
| Map filters | Not started | `monk map` args at `crates/monk-cli/src/main.rs:107-130`; `crates/monk-graph/src/map.rs` has no filter |
| Similarity rename | Not started | `crates/monk-graph/src/sync.rs:187` `pair_renames` matches exact hash only |
| Paths with spaces | Not started | `crates/monk-vault/src/parse.rs:19-20` MD_LINK rejects whitespace; `fix.rs` writes raw paths |
| Incremental edges | Not started | `sync.rs:41` `sync_vault` rebuilds every edge |
| Benchmark | Not started | no bench harness |

## Files

- Modify: `crates/monk-graph/src/map.rs`, `crates/monk-cli/src/main.rs` (`map --tag/--folder/--query`), `crates/monk-core/src/config.rs` (`[queries]` saved queries, if not present)
- Modify: `crates/monk-graph/src/sync.rs` (similarity pairing; dirty-set edge rebuild)
- Modify: `crates/monk-vault/src/parse.rs` (`[t](<a b.md>)`, `[t](a%20b.md)`), `crates/monk-vault/src/fix.rs` (write `<...>` or `%20`, matching the link's existing style)
- Create: `crates/monk-graph/benches/` or `crates/monk-cli/tests/bench_10k.rs` (`#[ignore]`) + a synthetic-vault generator under `crates/monk-vault/src/testgen.rs` (test-only, `cfg(any(test, feature = "testgen"))`)
- Docs: `docs/cli.md`, README, `docs/architecture.md` (sync), `docs/vault-format.md` (Markdown links with spaces)

## Steps

1. **Map filters.** `--tag T` (repeatable) and `--folder F` limit the seed set and the nodes. `--query NAME` runs a saved read-only Cypher returning note ids (`Relate::read_only()`, values only through `params!`). Works with `--format html|mermaid|json`.
2. **Similarity rename.**
   - Delete + create pairs in one sync with no exact-hash match are scored by
     the similarity of their bodies (shingled Jaccard or line-diff ratio, using
     the diff crate added in phase 2 if it is already there).
   - A pair at or above `[index] rename_similarity` (default 0.8) is a rename.
     The best pair wins, ties are refused, and file stems must match or the
     folder must be the same.
   - The note keeps its node and `former_ids`. `index` reports
     `renamed (edited)`.
3. **Spaces in paths.** The parser reads `<path with spaces.md>` and percent-decodes `%20`. `fix-links` writes the form the original link used: `<...>` if it had angle brackets, otherwise `%20`. Add an example note in `examples/vault`.
4. **Incremental edge rebuild.**
   - The dirty set is:
     - changed notes
     - notes linking to names whose resolution changed (new, deleted or renamed titles/aliases/paths)
     - notes pointing at `Missing` targets that now resolve
   - Only these notes get their edges rebuilt. Keep a full rebuild behind `monk index --full`.
   - Property test: the incremental result equals the full rebuild over random edit sequences.
5. **Benchmark.**
   - Generate 10k notes (links, tags, aliases, frontmatter), then time `index` from empty, a no-op re-index, and a one-note edit.
   - Targets: under 5 s full and under 1 s no-op (PLAN.md).
   - Record the results in `docs/development.md`. If a target is missed, profile and fix before ticking.
6. **Exit criteria.**
   - A 1k+ real Obsidian vault is needed. Use the user's vault only if they
     give a path. Otherwise use a public sample vault (e.g. the Obsidian help
     vault, cloned into the scratchpad, never committed), and check `links` and
     `search` against what Obsidian's resolver rules predict.
   - Record which vault was used.

## Tests

- Map filter unit tests plus an end-to-end run on the example vault (each format).
- Rename: an edited and moved note keeps its id. A low-similarity pair is not a rename.
- Parser: angle-bracket and `%20` links, including inside a code block (ignored).
- Incremental == full (property test, real `relate`).

## Success criteria

- `cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test` is green, with graph tests not skipped.
- The second `index` reports every note `unchanged`.
- The benchmark numbers are recorded and meet the targets.

## Risks

- False rename pairs. Mitigated by the threshold, tie refusal and the folder/stem guard; `former_ids` keeps old names resolvable.
- The incremental rebuild missing a case. Mitigated by the property test against `--full`.

## Todo

- [ ] Map filters --tag / --folder / --query
- [ ] Similarity rename detection
- [ ] Markdown links with spaces: parse + fix-links
- [ ] Incremental edge rebuild + --full + property test
- [ ] 10k benchmark, targets met, numbers in docs
- [ ] Phase 1 exit criteria on a 1k+ vault
- [ ] Docs + PLAN.md ticks
