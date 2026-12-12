---
phase: 3
title: "Agent research tools"
status: pending
priority: P1
effort: "4d"
dependencies: [1]
---

# Phase 3: Agent research tools

## Goal

The agent works with the research model, not just with text. It can find
evidence, map literature, list contradictions and open questions, and draft
a literature review or related-work section. Every claim is cited, and the
draft is a reviewed proposal.

## Current state (audit 2026-12-12)

- **Agent tools** (`monk-agent/src/tools.rs:87`):
  - `search_notes`, `semantic_search`, `read_note`, `note_links`,
    `graph_query` and `recall`;
  - writes: `propose_edit`, `create_note`, `remember`.
  - `monk mcp` serves the same tools.
- **Dependencies:** `monk-agent` depends on `monk-graph`, `monk-vault` and
  `monk-memory`, not on `monk-research`.
- **App buttons:** "Ask the agent..." in the Bridges and Claims tabs only
  fills the agent box (`monk-desktop/src/ui/bridges.rs:23`).
- **Open question:** PLAN.md asks whether users may define relation types.
  Tools that list relations need that answer.

## Steps

1. **Close the open question.** Recommended: keep the relation list closed
   for now (tools, views and queries rely on it), and allow `see_also`-style
   untyped links for everything else. Record the answer in PLAN.md's table.
   An open list needs an ADR.
2. **`monk-agent` depends on `monk-research`.** Four read tools, `strict`
   schemas, results capped like `graph_query`:
   - `find_evidence {claim}`: for and against, with strength and source;
   - `literature_map {topic|source}`: sources, what they cite, co-citation;
   - `contradictions {}`: the same list as `monk contradictions`;
   - `open_questions {field?}`: open questions and what partly answers them.
3. **MCP:** the same tools in `monk mcp` and `monk-app --mcp`, so Claude Code
   as the provider (ADR 0028) gets them too.
4. **Literature review:** a system-prompt section and an eval. Drafts go
   through `create_note`, so they are reviewed. Each claim sentence carries
   a `[@citekey]`; the scorer checks that every citekey resolves.
5. **Analogy suggestions:** for pairs from `monk bridges`, the agent
   proposes "X in field A is like Y in field B because …" as a `same_as` or
   See also proposal. These are reviewed, never written directly.

## Tests

- Each tool against the research example, offline: rows match
  `monk-research`'s own functions.
- The mock-API test (`crates/monk-agent/tests/mock.rs`) drives
  `find_evidence`, then `create_note`, and checks the approval record.
- The research eval questions (phase 1) use the new tools; live scores are
  pending credentials.

## Success criteria

- [ ] PLAN.md phase 7 "Agent": three items ticked; "Analogy suggestions" ticked
- [ ] The relation-types question is closed in PLAN.md
- [ ] `docs/agent.md` lists the new tools
