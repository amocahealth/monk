---
phase: 3
title: "Exit evidence and parity refresh"
status: pending
priority: P1
effort: "1d (plus the user's week of daily use)"
dependencies: [1, 2]
---

# Phase 3: Exit evidence and parity refresh

## Goal

Every exit criterion of PLAN.md phases 1 to 4 is met with recorded evidence,
or recorded as blocked with what unblocks it. docs/parity.md says what the
code does today.

## Current state (audit 2026-12-09)

- Phase 3 exit: the approval half is met (`crates/monk-agent/tests/mock.rs`).
  The citation half and live eval scores wait on credentials.
- Phase 4 exit: every item is built; no daily-use record exists.
- Stale rows in `docs/parity.md`: "Editing cells writes back" (`4`),
  "Ask questions with citations" (`3`), "URI scheme / deep links" (`4`),
  "A Claude agent that reads freely…" (`3`), "Working memory…"
  (`done (identity) / 3`). "Saved and embedded searches" says
  ` ```query ` blocks: no code renders them today; check before changing it.

## Steps

1. **Parity:** set each stale row to `done / <phase>`, as the other
   landed rows read. For ` ```query ` blocks, either mark the row
   `done / 1.5` for bases only and add ` ```query ` blocks as an open item, or
   leave it; decide from the code.
2. **Phase 3 exit** (needs `ANTHROPIC_API_KEY` or `ant auth login`):
   - `cargo test -p monk-agent --test live -- --ignored`
   - `monk eval` on a copy of `examples/vault`; record the score in PLAN.md
     and `docs/agent.md`.
   - `monk ask "What did I decide about X, and where?"`; check each citation
     opens the right note.
   Without credentials, leave the status line as it is and say so.
3. **Phase 4 exit** (needs the user): add
   `plans/261209-0653-close-open-roadmap-items/reports/daily-use-log.md`, a
   table with one row per day (vault, what was done, what was missing,
   Obsidian or AnyType opened? yes/no). After seven days, reopen the vault in
   Obsidian, and record that it opens cleanly. The automated part can run
   now: `monk check` and `monk index` on the vault before and after, with no
   errors.
4. Tick the roadmap plan's success criteria that this closes.

## Success criteria

- No stale parity row.
- PLAN.md phases 3 and 4 each end with a dated status line backed by
  evidence or by the unblock command.

## Todo

- [ ] Parity rows refreshed
- [ ] Phase 3 live run recorded (or blocked on credentials)
- [ ] Daily-use log added; phase 4 exit recorded after a week
- [ ] Roadmap plan success criteria updated
