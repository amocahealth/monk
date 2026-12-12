# 0031. Data reports: chart views, Report notes, checked citations

- Status: Accepted (2026-12-12, built)
- Date: 2026-12-12

## Context

Monk could query notes (`.base` views evaluated in Rust,
[ADR 0007](0007-base-files-for-database-views.md), and read-only Cypher)
and its agent answered with links to the notes it read, on the Messages API
or through Claude Code ([ADR 0028](0028-claude-code-provider.md)). It could
not *present* data, and it could not *produce* a finished, sourced
document. People coming from Obsidian expect Dataview's live tables in
their notes; people coming from NotebookLM expect a briefing, a study guide
or an FAQ written from a set of sources, each statement linked to where it
came from.

Four questions needed answers that are hard to change later: how a chart
is written in a note, what to do with existing Dataview queries, where a
generated report lives, and how Monk keeps a model from citing things that
are not there.

## Decision

1. **Charts are a base view kind, `type: chart`**, a Monk-only kind like
   `kanban` and `calendar` (Obsidian skips views it does not know). Keys:
   `chart` (bar, stacked, line, area, pie, donut, scatter, stat, timeline),
   `x`, `y` (a property or `count`), `agg`, `series`, `bins`, `sort`,
   `limit`, `label`, `stats`, `title`. A ` ```chart ` block is shorthand
   for a one-view base, or holds `cypher:` and `params:` that run on the
   harness graph through a read-only handle, capped at `[agent]
   query_rows`. One aggregator (`monk_vault::chart::aggregate`) turns rows
   from either source into the chart's data.
2. **Monk draws charts itself** (`monk_view::chart`): deterministic SVG,
   text escaped, a `<title>` and `<desc>`, no script and nothing loaded from
   elsewhere, colours as classes in the SVG's own `<style>`. The app shows
   it as an image; a published site writes it as a file (its CSP allows
   only its own files); an export inlines it as a `data:` image. Every
   chart has its numbers as a table beside it.
3. **No Dataview engine.** Base blocks are Monk's live queries.
   `monk import dataview` (and *Convert Dataview queries* in the app)
   rewrites ` ```dataview ` blocks it can translate (`TABLE`, `LIST`,
   `FROM`, `WHERE`, `SORT`, `GROUP BY`, `LIMIT`, common functions) into
   ` ```base ` blocks, as a reviewed patch with history. `TASK`,
   `CALENDAR`, `FLATTEN` and `dataviewjs` are reported and left alone.
4. **A report is a vault note** in `Reports/` with `type: Report`, `kind`,
   `scope`, `sources` (links), `generated_at` and `generator`. The agent
   proposes it with the `create_report` tool, which builds the
   frontmatter itself; the user approves it like any other write (the
   approval log and the MCP queue are unchanged). `Report` is a built-in
   type: in a vault without `Report.toml` its `sources` are still
   `DERIVED_FROM` edges, and `monk check` accepts it. `generated_at` is
   when the report was asked for: a call queued over MCP is dated by its
   queue entry when it is reviewed, so sources edited meanwhile show as
   changed. A report's notes are a folder, tag, `.base` view, search or
   names; there is no project scope, because Monk's projects are code
   folders (ADR 0026), not groups of notes.
5. **Citations are checked before a report is proposed.** Every
   `[[Note]]`, `[[Note#Heading]]`, `[[Note#^block]]` and `[@citekey]` in
   the body must resolve (`monk_vault::citations`); if one does not, the
   tool call fails and lists them, so the model fixes them and the user
   never reviews a broken report. The same check runs on every chat answer
   (the panel lists its sources and flags the broken ones) and later on a
   saved report, with the sources that changed since `generated_at`.
6. **The numbers in a request come from Monk.** A report request carries a
   digest of the notes in scope (counts by type, tag and folder, property
   ranges and common values) computed in Rust; the agent's `run_view` tool
   returns a view's rows or a chart's numbers, and the system prompt says
   never to state a number no tool returned.

## Consequences

- Charts and reports work in any vault, with no Neo4j and no network.
  A report opens in Obsidian as an ordinary note; its chart blocks show as
  code there.
- A chart is evaluated when it is shown, so it stays true as notes change.
  A published or exported page shows it "as of" the day it was made. A
  site runs views over published notes only and never runs a Cypher chart.
- The chart key set is now part of the vault format. Changing a key's
  meaning breaks notes that use it; new keys may be added.
- A converted Dataview query is a different query language from then on;
  the original can be kept in a `%%` comment with `--keep-original`.
- The citation check is only as good as the resolver: a link to the wrong
  note that exists passes. It catches invented notes, headings, blocks and
  citekeys, not misreadings.
- Reports cost model calls; the evals now score whether `run_view` and
  `create_report` were used. Live scores need credentials.
