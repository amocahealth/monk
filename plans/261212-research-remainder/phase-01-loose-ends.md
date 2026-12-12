---
phase: 1
title: "Loose ends"
status: pending
priority: P1
effort: "3d"
dependencies: []
---

# Phase 1: Loose ends

## Goal

Close the small phase 7 items, which need no new dependency, so the first
slice is complete from the CLI, in the graph and in the app.

## Current state (audit 2026-12-12)

- **Template notes:**
  - The research views leave out notes in the templates folder
    (`monk_research::Corpus::new`, `monk-research/src/corpus.rs:64-74`).
  - The graph does not: `sync_vault` writes their `type:` and properties,
    so a Cypher query over `Question` sees `{{title}}` as an open question.
- **Lab-log template:** the research pack has 13 templates
  (`crates/monk-vault/packs/research/templates/`) but no daily lab-log.
- **`.bib` export:** `MonkApp::plan_bib_export` (`monk-app/src/research.rs:418`)
  is app-only; the BibTeX writer itself should live in `monk-research`
  (`bib.rs`).
- **Evidence balance:** it is computed in Rust (`monk-research/src/discourse.rs`);
  no `.base` formula gives it.
- **Saved queries:** `[queries]` in `config.toml` hold saved queries (used
  by `monk map --query` and promote scopes). None ship for research or
  across vaults.
- **Evals:** `crates/monk-agent/evals/questions.json` covers `examples/vault`
  only.
- **Visual check:** the Library, Claims and evidence and Bridges tabs are
  checked only through `dioxus-ssr` tests (`monk-desktop/src/ui/tests.rs`).

## Steps

1. **Templates out of typed results.**
   - Sync gives a note under the templates folder a `template: true` node
     property and no `OF_TYPE` edge, no typed relation edges and no
     `p_<property>` values. Its links stay, so the folder is still
     navigable.
   - Bump `INDEX_VERSION` to 8.
   - Update `schema.rs` and `docs/data-model.md`.
   - Test: a template `Question` is not in `MATCH (:Type {name:'Question'})<-[:OF_TYPE]-(n)`.
2. **Lab-log template:**
   - `packs/research/templates/Lab log.md`, with date, experiments run,
     observations and next steps;
   - offered by `monk types add research`;
   - documented in `research.md`, with a note on using it as the daily-note
     template.
3. **`monk export --bib FILE [--folder F] [--tag T]`:**
   - Move the writer from `monk-app` into `monk_research::bib`. The app and
     the CLI call the same function.
   - A reviewed write, like the app's.
4. **Evidence balance in bases:**
   - Add a `.base` formula function, or ship a `Claims.base` in the research
     example that computes for and against from the typed links.
   - If formulas cannot see backlinks, record that limit in `research.md`
     and ship the base as `monk base` output only.
5. **Saved queries:** ship research queries in the pack, for example
   "claims with evidence on both sides" and "sources cited in more than one
   vault" (the latter for `monk recall`). List them in `research.md`
   under Queries.
6. **Research evals:** an `examples/research-vault` question set, for
   example "what supports the synaptic downscaling claim, and from which
   source?".
   - `monk eval --set` picks the set.
   - The scorer stays offline-tested.
   - Live scores need credentials: record them as blocked.
7. **Visual check:** open the research example with `/run`, then
   screenshot Library, Claims, Bridges and the Research pane in light and
   dark. Fix what looks wrong. Tick the PLAN item with what was seen.

## Tests

- Graph test: template notes carry no type or typed edges, also through
  `relate serve`.
- `monk export --bib` on the research example equals the app's export,
  byte for byte.
- The eval harness loads the new set offline.

## Success criteria

- [ ] PLAN.md phase 7: templates, lab-log, `.base` balance, saved queries, research evals and the visual check are ticked, with evidence
- [ ] `docs/commands.md` lists `monk export --bib`
