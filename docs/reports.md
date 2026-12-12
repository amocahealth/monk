# Data and reports

Monk turns what your notes hold into charts, live tables, cited answers
and finished reports, without leaving the vault. Everything here works
offline except the agent itself, and nothing is written until you approve
it. The decisions behind it are in [ADR 0031](adr/0031-data-reports.md).

| You want | Use |
|---|---|
| A live table in a note | a ` ```base ` block ([vault-format.md](vault-format.md#database-views-base)) |
| A chart in a note | a ` ```chart ` block, or a base view with `type: chart` ([keys](vault-format.md#charts)) |
| Your Dataview queries to keep working | `monk import dataview`, or *Convert Dataview queries* in the app |
| An answer about your data, with its sources | ask the agent panel, or `monk ask` |
| A briefing, study guide, FAQ, timeline, data report or literature review | *New report* in the app, or `monk report new` |
| A one-page summary to share or print | the report's *Infographic* switch and *Export HTML*/*PDF*, or `monk export --infographic` |

## Charts and tables

A ` ```chart ` block is a small base: filters choose the notes, chart keys
say what to draw.

````markdown
```chart
filters: 'type == "Claim"'
chart: pie
x: confidence
title: Claims by confidence
```

```chart
filters: 'file.inFolder("Experiments")'
chart: line
x: date
bins: month
y: count
```

```chart
filters: 'type == "Source"'
chart: stat
stats:
  - label: Sources
    y: count
  - label: Newest
    y: year
    agg: max
```
````

The app draws charts in the note and under *Show data* lists the numbers.
`monk chart <NOTE> [--block N] [-f table|json|svg] [-o FILE] [--dark]`
prints them in the terminal. `monk base <FILE> -f svg` draws a `.base`
file's chart view. A chart is worked out each time it is shown, so it
follows your notes. A published or exported page shows it as of the day
the page was made.

A ` ```chart ` block may also run Cypher on the harness graph (`cypher:`
and `params:`), for what lives in links rather than properties: evidence
per claim, citations per year. It is read-only and capped at
`[agent] query_rows`. It needs the graph, so `monk publish` shows it as
code.

## From Dataview

```bash
monk import dataview                 # what would change
monk import dataview --apply         # rewrite the blocks (history kept)
monk import dataview --folder Projects --keep-original --apply
```

Each ` ```dataview ` block Monk can translate becomes a ` ```base ` block
that gives the same rows. Anything else (`TASK`, `CALENDAR`, `FLATTEN`,
`dataviewjs`, functions Monk does not have) is listed with its line and
left as it is.

## Asking about your data

The agent has two tools for data. `vault_schema` lists the note types,
their properties (value types, how many notes fill each, ranges and
common values), tags and folders. `run_view` runs a base or chart and
returns its rows or numbers, or the error, so the agent can fix it. For a
question about counts or trends the agent checks with `run_view`, then
puts the view in its answer as a ` ```base ` or ` ```chart ` block. The
panel shows that block live.

Under each answer the panel lists the notes it cites, as chips, with the
headings or blocks cited; a chip opens its note at the first heading or
block cited. A citation that leads to no note, heading, block
or citekey is flagged, never hidden. An answer's blocks have *Insert into
note*, which adds the block to the end of the open note, and *Save as
.base*, which shows the new file first. The answer itself has *Save as
note*: it goes to `Answers/`, with the question and its sources in the
frontmatter, after you see it.

The same tools reach Claude Code through `monk mcp`
([ADR 0028](adr/0028-claude-code-provider.md)).

## Reports

A report is a note in `Reports/` that the agent writes from a set of
notes, like NotebookLM's briefings and study guides, with every statement
linked to the note it came from.

| Kind | What it is |
|---|---|
| `briefing` | The main points for someone who has not read the notes, then details and open questions |
| `study-guide` | Key concepts, questions with answers, a glossary |
| `faq` | The questions the notes answer, each answered from them |
| `timeline` | Dated events in order, using only the dates the notes give |
| `data-report` | What the numbers say, with live chart and base blocks |
| `literature-review` | What the sources claim, by theme: agreement, disagreement, strength of evidence, gaps |

**Which notes.** A folder, a tag, a `.base` file's view, a search, or
notes by name. Templates and other reports are left out, and at most 40
notes are sent (the report then says which). To report on a group of
notes that is none of these, tag them or make a `.base` view of them.
(Monk's *projects* are code folders, not groups of notes, so they are not
a scope.)

**How.** In the app: *New report* (command palette). Pick the kind and the
notes, see how many notes and what Monk counted in them, and press *Write
report*. The request goes to the agent panel, so it works with the Claude
API and with Claude Code. On the terminal:

```bash
monk report new briefing --folder Claims --title "Sleep: where we are"
monk report new data-report --base Reading.base#Board
monk report new faq --tag ml --dry-run      # print the request, send nothing
```

Monk composes the request: the kind's instructions and outline, the notes,
and a digest of them that Monk counted itself. The agent reads the notes
and calls `create_report`. Before you see anything, Monk checks every
`[[Note]]`, `[[Note#Heading]]`, `[[Note#^block]]` and `[@citekey]` in it.
If one leads nowhere, the agent gets the list and must fix it. The report
you review has only citations that resolve, and Monk wrote its
frontmatter ([vault-format.md](vault-format.md#reports)). A citation of a
note outside `sources` is mentioned in the proposal.

**Your own outline.** Put `Reports/<Kind>.md` in your templates folder
(`Templates/Reports/Briefing.md`, `Templates/Reports/Study guide.md`, ...):
its body replaces Monk's outline for that kind.

**Keeping it true.** A report's banner says how many of its sources
changed since `generated_at`, and whether any citation now leads nowhere.
`generated_at` is when the report was asked for: a report that Claude Code
queued for review is dated when it was queued, so a source edited while it
waited counts as changed.
*Regenerate* asks the agent for an edit to the report, which you review.
On the terminal:

```bash
monk report check "Sleep: where we are"   # exits non-zero if anything is wrong
monk report list
```

The research pack and the small `reports` pack define the `Report` type
(`monk types add reports`), but a vault needs neither: `Report` is built
in.

## Infographic

`monk export <NOTE> --infographic [--pdf] [-o FILE] [--open]` writes a
report as one self-contained page: kind, title and date; a summary (the
`summary:` property, else the Summary section's first paragraph); number
tiles (its `stat` charts, else its source and citation counts); its
charts; its key findings with the notes they cite as chips; and its
sources, with authors, year, citekey and DOI where the notes have them.
In the app, the report banner's **Document | Infographic** switch shows the
same page in place of the report's text: the charts follow the app's light
or dark look, and a citation or a source opens its note. *Export HTML* and
*PDF* write it to `.monk/exports/` and open it. The page loads nothing from
elsewhere.
PDF needs a Chromium-family browser (or `MONK_BROWSER`).
