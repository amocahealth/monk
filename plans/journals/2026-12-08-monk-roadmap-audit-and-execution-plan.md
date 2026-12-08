---
title: Monk roadmap audit and execution plan
date: 2026-12-08
summary: "Audited 84 open PLAN.md items against the code, reconciled drift, and wrote a 19-phase plan to finish phases 1-6"
---

# Monk roadmap audit and execution plan

## What happened
- Audited every open PLAN.md item (84 open, 34 done) against the code.
- **Built but unticked:** `monk base` (`crates/monk-cli/src/main.rs:140`). Now ticked.
- **Partial:**
  - templates: `{{type}}` and prompts missing
  - daily notes: no `daily-notes.json`, weekly or monthly notes
  - tasks: editor only
  - app-save history: every save snapshots, no throttle
  - `kanban`/`calendar` views: parsed, but no grouping or day buckets
  - `.base` summaries: missing

  Each is annotated *(partial: …)* in PLAN.md.
- **Real bug:** `%%comments%%` hide links only in `monk publish` (`crates/monk-publish/src/lib.rs:430`). The vault parser still indexes links inside comments, yet `docs/parity.md` marked it done. The parity row is fixed, and the code fix is the first step of plan phase 6.
- **Naming drift:** ADR 0007 and the code say `kanban`; PLAN.md and parity said `board`. The docs now say `kanban`.
- **Rejected scout claim:** "publish client-side search is missing". Evidence it exists: `crates/monk-publish/src/lib.rs:250-263`, `src/search.js`, `tests/site.rs:76`.

## Decision
- User scope: all of phases 1-6, built autonomously one phase at a time.
- Plan: `plans/261208-0336-complete-roadmap/`, 19 work packages, about 104 days. Phases 1-8 are detailed; 9-19 are scoped and start with a scout pass.
- ADRs come before their code:
  - 0011 plugin runtime
  - 0012 embeddings
  - 0013 working memory
  - 0014 Relate transport
  - 0015 P2P sync
  - 0016 encryption at rest
- Phase 6 exit criteria added to PLAN.md.

## Prerequisites missing on this machine
- No `ANTHROPIC_API_KEY`: the agent is tested against a mock `/v1/messages`; live evals are pending.
- No Android SDK or Xcode: the mobile device run is blocked.
- No Chromium: the PDF export end-to-end check can't run.
- Docker, relate v1.5.0 and dx are available.

## Next steps
- Run cook on phase 1: map filters, similarity rename, links with spaces, incremental edges, 10k benchmark.

> Historical work record — not durable authority. Prefer docs/specs/ADRs for current decisions.
