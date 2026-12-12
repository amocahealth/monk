---
title: "Research remainder (PLAN.md phase 7)"
description: "Finish the scientist's second brain after its first slice: loose ends, lab data, the agent's research tools, PDF highlights and bibliographies, and Zotero beyond an import."
status: pending
priority: P1
effort: "16d"
branch: feat/research-remainder
tags: [feature, research, rust]
blockedBy: []
blocks: []
created: 2026-12-12
---

# Research remainder

## Overview

Phase 7's first slice landed on 2026-12-12 (commit 60dfa75, ADR 0030
accepted). It includes:

- the research type pack;
- citations;
- BibTeX, CSL-JSON and Zotero import;
- DOI, arXiv, PubMed and ISBN lookups;
- typed relation edges;
- the evidence balance, contradictions and provenance;
- bridges;
- the Library, Claims and evidence and Bridges tabs;
- the research example vault.

This plan covers the open phase 7 items in PLAN.md, in an order where each
phase ships on its own.

## Phases

| # | Phase | Effort | Status |
|---|-------|--------|--------|
| 1 | [Loose ends](./phase-01-loose-ends.md) | 3d | Pending |
| 2 | [Lab data](./phase-02-lab-data.md) | 4d | Pending |
| 3 | [Agent research tools](./phase-03-agent-research-tools.md) | 4d | Pending |
| 4 | [From PDFs to citations](./phase-04-pdfs-and-bibliographies.md) | 3d | Pending |
| 5 | [Zotero beyond an import](./phase-05-zotero.md) | 2d | Pending |

## Sources

| Open item | Where it is recorded |
|---|---|
| Template notes in typed results; lab-log template; `.base` balance; saved cross-vault queries; research evals; the tabs seen in the running app | PLAN.md phase 7 |
| `.bib` export only in the app | PLAN.md phase 7 (citation graph note); `monk-app/src/research.rs:418` |
| `.ipynb`/CSV/Parquet, dataset hashes, reproducibility check | PLAN.md phase 7, "Lab notebook and data" |
| `find_evidence`, `literature_map`, `contradictions`, `open_questions`; literature reviews; analogies | PLAN.md phase 7, "Agent" and "Cross-domain bridges" |
| PDF highlights → claims; CSL bibliographies | PLAN.md phase 7, "Literature and citations" |
| Zotero annotations and live sync | PLAN.md phase 7 |
| User-defined relation types | PLAN.md open questions (decide before phase 3 here) |

## Rules this plan keeps (CLAUDE.md, ADR 0030)

- Research structure stays ordinary notes. A vault still opens in Obsidian,
  and `[@key]` still builds with Pandoc.
- The network is used only on an explicit command, through
  `monk_research::Fetch`, with `brand::user_agent()`; answers are cached in
  `.monk/cache/`.
- Imports and agent drafts are reviewed file operations. Cross-domain links
  are suggestions.
- A heavy new dependency (Arrow or Parquet, a CSL engine) gets an ADR, with
  the next free number, before its code.

## Done means

- `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test` all green, with graph tests not skipped, and
  `MONK_RELATE_SERVE=1 cargo test -p monk-graph` run too.
- An end-to-end run on a copy of `examples/research-vault`.
- `docs/research.md`, `docs/cli.md`, `docs/commands.md`, `docs/data-model.md`
  (when the schema changes) and PLAN.md ticks change in the same commit.

## Success criteria

- [ ] Every phase 7 item in PLAN.md is ticked, or marked partial with what is left
- [ ] Phase 7's exit criteria are shown on the research example (BibTeX import, one-query provenance, a useful bridge, opens in Obsidian, builds with Pandoc)
