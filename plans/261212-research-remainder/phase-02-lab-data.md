---
phase: 2
title: "Lab data"
status: pending
priority: P2
effort: "4d"
dependencies: [1]
---

# Phase 2: Lab data

## Goal

Notebooks and data files become first-class in the graph. A changed
dataset flags what depends on it. The reproducibility check covers the
whole vault.

## Current state (audit 2026-12-12)

- **Data files:**
  - Attachments are `File {path, name, ext}` nodes (`schema.rs`), with no
    metadata.
  - Opened from the explorer, `.ipynb`, CSV and Parquet show "can't be
    shown here yet" (`monk-desktop/src/ui/panels.rs:451`).
- **Provenance:**
  - `monk provenance` walks claim → evidence → result → dataset or source.
  - The `no data` flag (`Flag::NoData`, `monk-research/src/discourse.rs:106,136`)
    marks evidence with nothing behind it, one claim at a time.
  - There is no vault-wide report and no `Figure` in the chain.
- **Dataset hashes:** `Dataset` notes have no hash property, and nothing
  compares a file with what a result used.

## Steps

1. **ADR first (next free number):** which data formats are read, and how.
   - CSV and `.ipynb` (JSON) need no new crate.
   - Parquet needs `parquet` or `arrow`, which is heavy. Weigh reading only
     the footer (schema and row count) against leaving Parquet out.
2. **File metadata:**
   - `monk-vault` reads columns and rows (CSV: header and line count;
     Parquet: footer) and notebook cells and outputs (`.ipynb`: counts,
     language, output kinds). It never runs anything.
   - Stored as `File` properties (`columns`, `rows`, `cells`, `kernel`).
   - Update `schema.rs` and `data-model.md`.
3. **In the app:** a read-only view for each format: a CSV table (the
   first 1,000 rows) and notebook cells with their text outputs. It
   replaces the "can't be shown" message for these types. Coordinate with
   [app wiring](../261212-app-wiring-and-fixes/plan.md) phase 1, which
   handles audio and video.
4. **Dataset hashes:**
   - A `Dataset` note's `files` link property plus a `hash` property
     (BLAKE3), written by `monk research hash <DATASET> [--apply]` as a
     reviewed patch.
   - Sync compares the hash with the file's current hash and flags results
     that use a changed dataset (`Flag::StaleData`).
5. **Reproducibility check:**
   - `monk contradictions --repro`, or a `monk repro` command: every claim
     whose evidence has no dataset or protocol, and every result whose data
     changed.
   - Add `Figure` to the provenance walk: data → result → figure → claim.
   - The Claims tab gains a filter for it.

## Tests

- Metadata extraction on small CSV, `.ipynb` and (if accepted) Parquet
  fixtures.
- Changing a dataset file flags its result after `monk index`. Restoring
  the file clears the flag.
- The provenance walk includes a figure.

## Success criteria

- [ ] PLAN.md "Lab notebook and data": three items ticked
- [ ] The ADR is accepted and indexed
