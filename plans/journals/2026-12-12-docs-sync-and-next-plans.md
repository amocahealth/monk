---
title: Docs synced with the code, and four next plans
date: 2026-12-12
summary: "Audited every doc against the code after Relate-first memory and phase 7's first slice, fixed the drift, and planned the open work of phases 2.5, 4.5/4.6 and 7 plus the app gaps found"
---

# Docs synced with the code, and four next plans

## What happened

Three read-only audits compared the docs with the code:

- CLI docs against `cli.rs`;
- architecture, data and storage docs against the crates and schema;
- unfinished features in the code, and the app and user docs against the UI.

**CLI.** No documented flag was wrong and no default disagreed. The gaps
were omissions:

- `concepts list`;
- `map --limit` in the synopsis;
- defaults not written down;
- the most-used flags missing from `docs/commands.md`;
- stale `--help` text for `doctor` and `tasks` (fixed in `cli.rs`).

**Architecture and data.**

- `monk-lsp` was missing from `crates.svg`.
- The typed relation edges were missing from `harness-schema.svg` and from
  the comment in `schema.rs`.
- `.monk/cache/` and `.monk/research/` were missing from the folder docs
  and `monk-folder.svg`.
- The default of `attachments_folder` was documented as `/`; it is `""`.
- ADR 0026 said "to be built". ADR 0030 was still Proposed, though it is
  built (now Accepted, and its update section supersedes decision items 4
  and 5).

**App and user docs.**

- Button names had changed (**Add by DOI or arXiv...**, **Fill in
  metadata**, **Link its references**).
- The right panel has eleven panes, not ten (Problems).
- Seven parity rows were still marked as planned for phases 3 and 4.
- `install.md` described release assets that do not exist yet.
- `why-monk.md` undersold the providers and network uses.

**PLAN.md.**

- Phase 7's templates item was half done (four templates exist; the lab
  log does not).
- "Templates out of typed results" and the reproducibility check were
  partly done.
- `.bib` export is in the app only.
- The Git settings page edits keys only `monk watch` uses.
- `monk-lsp` announces capabilities it never requests.
- The research-model open question is closed: the pack is offered, never
  the default. A new open question was added: user-defined relation types.

## Found in code, left for the plans

These are not doc fixes:

- the exclude list `monk-git` writes lacks `.monk/cache/` and
  `.monk/sync.lock`;
- ` ```query ` blocks, promised by parity, do not exist;
- audio, video and other files cannot be opened on their own;
- `bridges --apply` needs `--link` and does nothing silently without it;
- `export --open` is ignored with `--bundle`;
- Windows: case-only renames are refused, and `is_program` accepts any
  file;
- `chrono` is unmaintained.

## New plans

- `261212-research-remainder` (phase 7): loose ends, lab data, agent
  research tools, PDF highlights and bibliographies, Zotero.
- `261212-memory-in-the-app` (phase 2.5): keychain, Memory page and
  Promote, scheduled backups and restore from a snapshot, a real Neo4j run.
  `monk-agent` depends on `monk-memory`, so the keychain helpers move down
  into `monk-core` behind a feature.
- `261212-code-editor-remainder` (phases 4.5 and 4.6): LSP features, source
  mode on the code view (Vim on `CodeEditor` first), engine follow-ups,
  Open VSX.
- `261212-app-wiring-and-fixes`: files opened directly, ` ```query `
  blocks, the small fixes above. Git in the app stays in the roadmap's
  phase 16, which already plans it.

## Older plans touched

- The promotion-candidates phase now targets the memory store, not Neo4j.
- The spaced-repetition phase now says "not promoted to the memory store".
- The source-mode-colours phase points at the code-editor plan.
- The roadmap plan lists the new plans and its ADRs' status.
