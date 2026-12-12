# Vault format

A Monk vault is a folder of Markdown files plus a `.monk/` folder. If you
already use Obsidian, your vault works unchanged. Of `.obsidian/`, Monk reads
`types.json` (property types), `app.json` (the attachments folder),
`daily-notes.json` and the Periodic Notes plugin's `data.json` (periodic
notes), `zk-prefixer.json` (unique notes) and `themes/` (in the app). It
writes only `types.json`, to add a property type a note type needs, after
showing the change.

```
my-vault/
├── .monk/
│   ├── config.toml      # Monk settings (safe to commit)
│   ├── types/           # note type definitions, Book.toml, ... (safe to commit)
│   ├── snippets/        # CSS snippets for the app (safe to commit)
│   ├── bookmarks.toml   # the app's bookmarks (safe to commit)
│   ├── agent/           # approvals, remembered facts, sessions, MCP proposals (safe to commit)
│   ├── research/        # dismissed.toml: contradictions and bridges you dismissed (safe to commit)
│   ├── .gitignore       # ignores graph/, views/, history/, site/, exports/, cache/, the lock files, trash.jsonl, *.env, graph.serve.json, *.tmp and workspace.json
│   ├── graph/           # Relate harness graph (derived, git-ignored)
│   ├── graph.serve.json # while the app or `monk watch` runs: the graph server's port and password (0600, git-ignored)
│   ├── views/           # maps written by `monk map` (git-ignored)
│   ├── site/, exports/  # pages from `monk publish` and `monk export` (git-ignored)
│   ├── cache/lookup/    # answers of DOI, PubMed, Wikidata and other lookups (git-ignored, disposable)
│   ├── history/         # earlier note versions (git-ignored, ADR 0008)
│   ├── workspace.json   # the app's tabs and recent notes (git-ignored)
│   ├── trash.jsonl      # where trashed files came from (git-ignored)
│   ├── app.lock         # one app window per vault (git-ignored)
│   ├── sync.lock        # taken while a sync writes the graph (git-ignored)
│   └── neo4j.env        # Neo4j credentials (git-ignored, optional)
├── .trash/              # deleted files, as in Obsidian (`monk rm`)
├── Welcome.md
└── Projects/
    └── Monk.md
```

## What Monk reads

| Syntax | Meaning in the graph |
|---|---|
| `[[Note]]` | `LINKS_TO {kind: 'link'}` |
| `[[Folder/Note]]` | Link by full or partial path |
| `[[Note#Heading]]` | Link with `heading` |
| `[[Note#^block-id]]` | Link with `block` (to the note; the block is a `Block` node) |
| `[[Note\|shown text]]` | Link with `alias`; inside a Markdown table write `[[Note\\|shown text]]` (the `\` escapes the table's `\|`) |
| `![[Note]]` | `LINKS_TO {kind: 'embed'}` |
| `[@key]`, `[see @key, p. 4]` | A Pandoc citation: `LINKS_TO {kind: 'cite'}` and a `CITES` edge to the note whose `citekey` is `key` (see [Citations](#citations)) |
| `![[image.png]]`, `[[report.pdf]]`, `![](img/a.png)` | `LINKS_TO` a `File` node: any file that is not a note. A path relative to the note (`./a.png`, `../img/a.png`) is tried first |
| `[text](Folder/Note.md)` | Link (relative `.md` paths only; anything with a scheme, such as `https://` or `mailto:`, is skipped). Spaces as `%20` (`[t](My%20Note.md#Some%20Part)`) or inside angle brackets (`[t](<My Note.md#Some Part>)`) |
| `#tag`, `#area/health` | `TAGGED`; nested tags are kept as written, lower-cased |
| `#123` | Not a tag (numbers only) |
| frontmatter `tags: [a, b]` or `tags: a, b` | `TAGGED` |
| frontmatter `aliases: [...]` | Other names `[[links]]` can use to reach this note |
| frontmatter `title:` | Overrides the title |
| `[[links]]` inside frontmatter values | Links with `via` (the property) and, in a list, `order` (`related: ["[[Other]]"]`) |
| frontmatter `type: Book` | The note's type: `OF_TYPE` to `(:Type {name: 'Book'})` |
| any other frontmatter property | A typed value on the note, `p_<name>` (see below) |

Links and tags inside fenced code blocks (```` ``` ```` / `~~~`), inline
`` `code` `` and `%%comments%%` (inline or over several lines; an unclosed
`%%` hides the rest of the note) are ignored.

The note also records, for `.base` views and the graph:

| Syntax | Recorded as |
|---|---|
| `text ^block-id` at the end of a line, or `^block-id` alone under a paragraph | A `Block` (`id`, line, text) that `[[Note#^block-id]]` reaches |
| `> [!tip] Title` | The callout's kind in `callouts` |
| `[^1]: text` | The footnote's name in `footnotes` |
| `==text==` | The text in `highlights` |

## Canvases

`.canvas` files (JSON Canvas 1.0, as Obsidian writes them) are read into the
graph on every index: the notes and files on a canvas, the `[[links]]` in
its text cards, and the edges between its file cards (`monk canvas`). Monk
keeps every key it does not know when it reads a canvas. Edges from or to a
text card, link card or group are drawn but not stored in the graph. `monk
mv` does not rewrite the paths inside canvases; a canvas showing a moved
note shows it as missing until the path is fixed.

## Attachments

Every file in the vault that is not a note, a `.base` or a `.canvas` is an
attachment. `monk attachments` lists them with the notes that use them,
through a link, an embed or a property whose value is the file's path
(`cover: Attachments/dune.svg`); `--orphans` shows the unused ones. New
attachments (pasted in the app) go where Obsidian's "Default location for new
attachments" says (`attachmentFolderPath` in `.obsidian/app.json`), else
`[vault] attachments_folder`: `/` is the vault root, `./` the note's folder,
`./assets` a folder inside it, anything else one folder for the vault.

## Properties and types

Frontmatter properties are typed as in Obsidian ([ADR 0006](adr/0006-types-and-property-types.md)).
A property's type comes from, in order:

1. `.obsidian/types.json`, the vault-wide types Obsidian keeps
   (`{"types": {"rating": "number"}}`);
2. the note type's definition (below), which may also narrow `text` or
   `multitext` to `link`;
3. the value itself: `true` is a checkbox, `5` a number, `2026-11-28` a
   date, `2026-11-28T09:30` a datetime, a list is `multitext`, a value made
   only of `[[links]]` is a link, anything else text.

Types: `text`, `number`, `checkbox`, `date`, `datetime`, `multitext` (also
written `list`), `tags`, `aliases`, and Monk's `link` (Obsidian stores a link
property as `text`, or `multitext` for several). A value that does not fit its
type is kept as written and reported by `monk check`.

A note's type is its `type:` value (`type: Book`, or `type: "[[Book]]"`). A
type may be defined in `.monk/types/<Type>.toml`; an undefined type is still a
type, just without a schema:

```toml
# .monk/types/Book.toml
folder = "Books"                 # where `monk new Book` creates notes
template = "Templates/Book.md"   # what they start from
icon = "book"

[properties]
author = { type = "link", required = true }
status = { type = "text", required = true }
rating = "number"
genres = "multitext"
items = { type = "link", multiple = true }  # a list of links
cites = { type = "link", multiple = true, relation = "CITES" }
```

A link property may carry a **relation**, what a link in it means:
`SUPPORTS`, `OPPOSES`, `ANSWERS`, `CITES`, `USES`, `PRODUCED`,
`DERIVED_FROM`, `SAME_AS` or `IN_FIELD` (case and `-`/`_` ignored;
[ADR 0030](adr/0030-research-knowledge-model.md)). The link itself stays an
ordinary link in the note. `monk check` reports an unknown relation, or one
on a property that is not a link. The research pack
([research.md](research.md)) uses them throughout; the graph holds each
such link also as an edge named by its relation
([data-model.md](data-model.md#typed-relations)).

A **collection** is a note of type `Collection` whose `items:` lists links;
like every list-valued link property it keeps its order
(`LINKS_TO {via: 'items', order: 0, 1, ...}`), and `monk links` shows it.
The example vault's `Reading list.md` is one.

### Citations

Pandoc citations in the body are links to sources: `[@walker2017]`,
`[@walker2017; @tononi2014]`, `[see @walker2017, p. 4]` and
`[-@walker2017]` (the year only). A key resolves to the note whose
`citekey` property is that key; one no note has is a missing link named
`@key`. Citations in code, in `%%comments%%` and in a link
(`[@x](https://...)`) are text. Since the note keeps Pandoc's syntax, a
`.bib` exported from Monk (or Zotero) still builds the document with
`pandoc --citeproc`. A link target that starts with `@` is never an
attachment.

### Identifiers

Seven properties hold scholarly and ontology identifiers: `doi`, `arxiv`,
`pmid`, `isbn`, `orcid`, `wikidata` and `mesh`. Write them in any usual
spelling (`https://doi.org/10.1038/NATURE04286`, `arXiv:2101.00001v2`,
`PMID: 123`, an ISBN-10 with dashes); Monk compares them in one normalised
form (`10.1038/nature04286`, `2101.00001` without its version, an ISBN as
ISBN-13), so the same paper written twice, by hand or by an import, is one.
The note keeps what you wrote.

In long-term memory a note's entity key is its `entity_key` property if it
has one, else its first identifier in the order above (`doi:10.1038/nature04286`),
else `<type>:<title>`; so the same paper or concept merges across vaults
([data-model.md](data-model.md#long-term-memory-the-memory-store-mirrored-to-neo4j)).

## Database views (`.base`)

Monk reads Obsidian's `.base` files (YAML) and ` ```base ` blocks in notes,
with Obsidian's semantics ([syntax](https://help.obsidian.md/bases/syntax),
[functions](https://help.obsidian.md/bases/functions); [ADR
0007](adr/0007-base-files-for-database-views.md)). `monk base` prints a view;
the app shows it.

- **Filters, formulas, sort, `limit`** as in Obsidian. A sort puts notes
  without the value last in either direction, then orders by path.
- **`this`** is the note a ` ```base ` block sits in, or the `.base` file
  itself. `this.born`, `this.file.name`, `author == this` (a link property
  naming the note), `file.hasLink(this.file)`.
- **List functions**: `filter`, `map` and `reduce` (with `value`, `index` and
  `acc`), `flat`, `reverse`, `slice`, `sort`, `unique`, `join`, `contains*`,
  plus `sum`, `mean`, `median`, `min` and `max`, and the global `max()` and
  `min()`. `isType("number")` checks a value's type.
- **Summaries**: a view's `summaries:` maps a property to a summary name:
  `Average`, `Min`, `Max`, `Sum`, `Range`, `Median`, `Stddev` (population),
  `Earliest`, `Latest`, `Checked`, `Unchecked`, `Empty`, `Filled`, `Unique`
  (distinct non-empty values), or the name of a formula in the base's
  top-level `summaries:`, where `values` is the column's values. Numbers
  written as text count as numbers. A date `Range` is `N days`. Summaries
  cover the shown rows, and each group's rows when grouped.
- **Groups**: `groupBy` orders groups by value in its direction, with notes
  without a value last in a `None` group. `groupOrder` lists the groups to
  show, in order (Obsidian's manual group order): other groups are hidden,
  and a listed group with no notes still shows (an empty kanban column).
  A `kanban` view's columns are its groups (Obsidian 1.14 has kanban views
  too).
- **Calendar**: a view with `date: <property>` (Monk's key; Obsidian skips
  it) puts each note on the day of that property; notes without a date are
  listed apart.
- **Charts**: a view with `type: chart` (Monk's kind; Obsidian skips it)
  draws its rows as a chart ([ADR 0031](adr/0031-data-reports.md)). The
  keys are in the next section.

### Charts

A chart is a base view with `type: chart`, or a ` ```chart ` block in a
note. The block is a one-view base: its own `filters` and `formulas`, plus
the chart keys.

````markdown
```chart
filters: 'type == "Source"'
chart: bar
x: year
title: Sources by year
```
````

| Key | Value |
|---|---|
| `chart` | `bar` (default), `stacked`, `line`, `area`, `pie`, `donut`, `scatter`, `stat`, `timeline` |
| `x` | The property along the axis, or the pie's slices. A list value counts once per item. |
| `y` | A number property, or `count` (the default) to count notes |
| `agg` | `count`, `sum` (the default with a `y`), `avg`, `min`, `max` |
| `series` | A property that splits the bars or lines (at most 8 series) |
| `bins` | For a date `x`: `day`, `week` (from Monday), `month`, `year`. Empty bins in between are drawn. |
| `sort` | `x` (along the axis; the default for dates and numbers) or `value` (largest first) |
| `limit` | Categories at most. Sorted by value, the rest merge into `Other` for counts and sums. |
| `label` | For `timeline` and `scatter`: the text on each point (default the note's name) |
| `stats` | For `stat`: a list of tiles, each `label`, `y` and `agg` |
| `title` | A heading over the chart |

A ` ```chart ` block may instead hold `cypher:` (and `params:`): a
statement run on the harness graph through a read-only handle, its rows
charted with the same keys. It needs the graph, so it does not draw in
Obsidian or on a published page, and a statement that writes is refused.

````markdown
```chart
cypher: |
  MATCH (c:Note {type: 'Claim'})<-[:SUPPORTS]-(e:Note) RETURN c.title AS claim, count(e) AS n
x: claim
y: n
chart: bar
```
````

Monk draws charts itself, as SVG with the numbers in a table beside them.
Pages made by `monk publish` and `monk export` show them as of the day the
page was made. `monk chart <NOTE>` prints a note's chart as a table, JSON
or SVG.

### Dataview queries

Monk does not run Dataview queries. `monk import dataview` (or *Convert
Dataview queries* in the app) rewrites the ones it can into ` ```base `
blocks, shown first and written only with `--apply`: `TABLE` and `LIST`
(with `WITHOUT ID` and `AS`), `FROM` tags, folders and links with `and`,
`or` and `-`, `WHERE`, `SORT`, `GROUP BY`, `LIMIT`, and the common
functions (`date(today)`, `contains`, `length`, `default`, ...). `TASK`,
`CALENDAR`, `FLATTEN` and `dataviewjs` blocks are listed and left as they
are. `--keep-original` keeps each old block in a `%%` comment.

## Reports

A report is a note the agent wrote from other notes and you approved
([reports.md](reports.md)). Monk writes its frontmatter:

```yaml
type: Report
kind: briefing          # study-guide, faq, timeline, data-report, literature-review
generated_at: 2026-12-12T10:30:00
generator: monk agent
scope: "folder: Claims"
sources:                # DERIVED_FROM edges in the graph
  - "[[Claims/Sleep consolidates declarative memory]]"
```

`Report` is a built-in type: a vault needs no `Report.toml` for its
`sources` to become `DERIVED_FROM` edges or for `monk check` to accept it.

## Templates

Notes in the templates folder (`[app] templates`) are filled in when a note
is made from them (`monk new`, `monk daily`, the app). Placeholders, as in
Obsidian's Templates, Daily notes and Periodic Notes:

| Placeholder | Becomes |
|---|---|
| `{{title}}` | The new note's name |
| `{{date}}`, `{{date:FORMAT}}` | The date (`YYYY-MM-DD`); in a periodic note, the first day of its period |
| `{{time}}`, `{{time:FORMAT}}` | The time (`HH:mm`) |
| `{{type}}` | The note type, for a note made from a type |
| `{{prompt:Question}}` | An answer asked for when the note is made (`--var "Question=answer"`) |
| `{{sunday:FORMAT}}` … `{{saturday:FORMAT}}` | That day of the note's week (weeks start on Sunday) |

FORMAT uses moment.js tokens: `YYYY YY`, `Q`, `MMMM MMM MM M`, `DDDD DDD DD
D Do`, `dddd ddd dd d E e`, Sunday-first weeks `gggg gg ww w`, ISO weeks
`GGGG GG WW W`, `HH H hh h mm ss A a`, and `[literal text]`. Other
`{{…}}` stay as written.

## Periodic notes

Daily, weekly and monthly notes (`monk today`, `daily`, `week`, `month`)
use Obsidian's settings, so both apps open the same file:

1. `.obsidian/plugins/periodic-notes/data.json` (Periodic Notes), for each
   period it enables: `folder`, `format`, `template`;
2. `.obsidian/daily-notes.json` (core Daily notes), for days;
3. Monk's `[app] daily_folder` and `[periodic]`, with `Daily.md`,
   `Weekly.md` and `Monthly.md` in the templates folder.

A note whose path matches the daily folder and format is that day's daily
note. Daily notes, date properties (`finished: 2026-11-28`) and links to a
daily note (`[[2026-12-07]]`) all put a note on that day: `monk day` lists
them, and in the graph they meet on one `(:Date)` node.

## Tasks

A list item with a checkbox is a task, also in a quote or a numbered list,
never inside code. The mark gives its status, and dates are read as the
Tasks and Dataview plugins write them:

| Written | Meaning |
|---|---|
| `- [ ]`, `- [x]`, `- [/]`, `- [-]`, `- [?]` | todo, done, in progress, cancelled, other |
| `📅 2026-12-10` or `[due:: 2026-12-10]` | Due |
| `⏳ 2026-12-09` or `[scheduled:: …]` | Scheduled |
| `🛫 2026-12-08` or `[start:: …]` | Start |
| `✅ 2026-12-01` or `[completion:: …]` | Done on |
| `^block-id` at the end | The task's block id |

`monk tasks` lists them, `monk done` marks one done as a reviewed patch.
Unique notes (`monk new --zettel`) are named `YYYYMMDDHHmm`, as Obsidian's
unique note creator (`.obsidian/zk-prefixer.json`) names them.

## Title

1. frontmatter `title`
2. the first `# H1`
3. the file name

## Link resolution

Case-insensitive, in this order:

1. a note whose full id matches (`[[Projects/Monk]]`);
2. a note whose path ends with the name at a folder boundary: its file name
   (`[[Monk]]`), or its last folders and file name (`[[Projects/Monk]]` reaches
   `Work/Projects/Monk.md`), as Obsidian matches partial paths;
3. a note that lists the name in `aliases`.

If several notes share a name, the one with the shortest path wins, which is
the one closest to the vault root, as in Obsidian. A link that matches nothing
points to a `Missing` node. `monk stats` counts these as `missing_links`.

## Publishing and sync

- `publish: true` in a note's properties puts it on the site `monk publish`
  builds; `publish: false` keeps it off even with `--all`. Obsidian Publish
  reads the same key.
- `%%comments%%` never reach a published page or an export.
- Conflict copies are recognized by name: `Note.sync-conflict-YYYYMMDD-HHMMSS-ID.md`
  (Syncthing) and `Note (… conflicted copy …).md` (Dropbox, Nextcloud,
  Obsidian, `monk git pull`). They are ordinary notes until `monk conflicts
  resolve` settles them.

## What Monk never does to your files

- It never rewrites a file during indexing or watching.
- It never adds frontmatter on its own.
- `monk fix-links` changes only link targets that use a renamed note's old
  name, shows each line first, and writes only with `--apply`.
- The agent (phase 3) changes files only through a diff you approve, and it
  keeps your formatting.
- It never commits to git unless you ran `monk git init` for the vault, and
  a pull changes notes only with `--apply`, through the same reviewed writes.

## Not yet supported

Running Dataview queries (they can be converted; see above). In `.base` expressions: `file.backlinks`, regular expressions,
`link()`/`asFile()`/`linksTo()`, `duration()`, `html()`, `image()`,
`icon()` and `random()`. `replace()` takes plain text, not a pattern. Type definitions do not yet set an icon in the app. See [PLAN.md](../PLAN.md).
