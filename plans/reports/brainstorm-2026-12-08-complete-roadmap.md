# Brainstorm: complete the Monk roadmap

Date: 2026-12-08. Branch: `phase-5-sync-publish`. Status: accepted, handed to planning.

## Request

Expand the plans, review the existing plans for completeness, and build every
unfinished feature in PLAN.md (user's choice: all of phases 1–6, run
autonomously one phase at a time).

## Contract

**Outcome**
1. PLAN.md matches the code: built features ticked, missing follow-ups added,
   and each phase's exit criteria checkable.
2. `plans/` holds an index plus one phase file per work package (owning crate,
   files, steps, tests, acceptance, risk, rollback).
3. Every unchecked PLAN.md item is built, or written down as blocked with the
   exact missing prerequisite, and every phase's exit criteria are checked as
   written.

**Constraints**
- CLAUDE.md rules are binding:
  - Vault writes only through `monk-vault/src/edit.rs` (reviewed, hash-checked patches; deletes go to `.trash/`).
  - Cypher takes values only through `params!`.
  - A schema change updates both `schema.rs` and `docs/data-model.md`.
  - Pages stay self-contained (no CDN, no `fetch`, no `https://`).
  - App logic lives in `monk-app`/`monk-editor`; libraries use `thiserror`; no `unsafe`.
  - Docs, README and the PLAN.md tick ship in the same change.
- Each item is done only when fmt, clippy `-D warnings` and test pass and an
  end-to-end run on a copy of `examples/vault` has been read.
- An ADR comes before the code for:
  - P2P sync (CRDT, iroh)
  - the plugin runtime (ADR 0011)
  - the embedding provider
  - encryption at rest
  - the Relate transport (phase 4)
  - working-memory storage (phase 3)
- Phase order follows `docs/parity.md` "Order of work": 1 → 1.5 → 2 → 3 → 4 → 5 → 6.
- Heavy builds run through `ak host gate --`. Commits are conventional and
  scoped to one work package, on the current branch (or a branch per phase).
  Nothing is merged to main.

**Non-goals**
- Copying Obsidian or AnyType UI, assets or file formats beyond what their
  documented formats need.
- Any hosted service run by us.
- Merging to main or publishing releases.
- Calling live paid APIs in tests.

**Acceptance criteria**
- Every PLAN.md item is either ticked, with tests and docs, or marked blocked
  with the reason and the command that unblocks it.
- The exit criteria of phases 1, 1.5 and 5 are shown on a copy of the example
  vault. For phases 2, 3, 4 and 6, each criterion is shown, or the external
  prerequisite it needs is recorded.
- CI-equivalent `cargo fmt --check`, `cargo clippy --all-targets -D warnings`
  and `cargo test` are green, with graph tests run against real `relate`
  (not skipped).

## Plan review findings (2026-12-08)

**Drift: built but not ticked**
- `monk base` (table/json/csv) exists. Only `.base` `summaries` are missing.
- `monk daily` exists.
- Template variables `{{title}}`, `{{date:FMT}}`, `{{time}}` exist in
  `monk-app/src/template.rs`. `{{type}}` and prompts are missing.

**Gaps**
- There was no `plans/` folder. Open items have no acceptance criteria,
  owning crate or test strategy.
- Phase 3 items have no mock-server test strategy for running without an API key.
- Phase 6 items have no exit criteria.

**Partial**
- `App::set_property` exists, but the app has no cell editing that uses it.

## Environment evidence

| Dependency | State | Consequence |
|---|---|---|
| `relate` | v1.5.0 on PATH | Graph tests run for real |
| Docker | Available | Phase 2 Neo4j end-to-end runs locally (loopback compose) |
| `ANTHROPIC_API_KEY` / `ant` | Absent | Phase 3 is built and tested against a local mock `/v1/messages` server. Live evals and the "answers with citations" exit check wait for a key |
| Android SDK / Xcode | Absent | Phase 6 mobile can be written but not built or verified here. Recorded as blocked on the toolchain |
| `dx` (Dioxus CLI) | Present | Desktop work is buildable |
| Chromium | Not on PATH | `monk export --pdf` cannot be checked end to end here |

## Risks

- **Size.** 84 items is a multi-week program. Run it phase by phase with a
  durable plan, so any session can resume.
- **ADR-gated items** (P2P, plugins, embeddings, encryption) can change
  shape. Each ADR is written and recorded before its phase file is finalized.
- **The one-writer Relate store** limits app and agent concurrency. The
  transport ADR comes first in phase 4.

## Handoff

Next: the plan skill writes `plans/` (index plus phase files) and reconciles
PLAN.md. Then the cook workflow builds phase by phase, autonomously, stopping
only when a prerequisite is missing.
