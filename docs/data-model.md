# Data model

The schema lives in code in `crates/monk-graph/src/schema.rs`. This page is
the prose version. **Change both together.**

Monk has two graphs with two schemas, both Relate stores. The harness graph
in `.monk/graph` is one vault's, mostly derived from it; the memory store in
the user's data folder holds what you promote from every vault, and can be
backed up to Neo4j ([below](#long-term-memory-the-memory-store-mirrored-to-neo4j)).

![The harness graph's schema: Note at the centre, linked to Tag, Type, Missing, File, Block, Date, Task and Canvas (the vault projection, with typed relation edges such as SUPPORTS and CITES between notes), Chunk and SUGGESTED_LINK (semantic search), and Entity, Observation and Session (the agent's working memory).](diagrams/harness-schema.svg)

## Identity

A note's id is its vault-relative path, `/`-separated, without `.md`:
`Projects/Monk.md` → `Projects/Monk`. The id is the merge key in both graphs,
so renaming a file changes the id. A sync that sees a note vanish and one with
the same content hash appear (one-to-one) renames the node in place instead:
the node and whatever is attached to it survive, and the old id goes into
`former_ids`. Links that still use the old name are fixed only through
`monk fix-links` (see [cli.md](cli.md#renames)).

## Harness graph: vault projection

```
(:Note)-[:LINKS_TO {kind, heading, block, alias, via, order, line, section}]->(:Note)
(:Note)-[:LINKS_TO {kind, heading, block, alias, via, order, line, section}]->(:Missing)
(:Note)-[:LINKS_TO {kind, ...}]->(:File)
(:Note)-[:SUPPORTS|OPPOSES|ANSWERS|CITES|USES|PRODUCED|DERIVED_FROM|SAME_AS|IN_FIELD {via, locator}]->(:Note)
(:Note)-[:HAS_BLOCK]->(:Block)
(:Note)-[:HAS_HEADING]->(:Heading)-[:PARENT]->(:Heading)
(:Note)-[:REFERS_TO {kind, via, line}]->(:Heading|:Block)
(:Canvas)-[:CONTAINS {node, via}]->(:Note|:File|:Missing)
(:Note|:File|:Missing)-[:CANVAS_EDGE {canvas, id, label}]->(:Note|:File|:Missing)
(:Note)-[:TAGGED]->(:Tag)
(:Note)-[:OF_TYPE]->(:Type)
(:Note)-[:ON_DAY {via}]->(:Date)
(:Note)-[:HAS_TASK]->(:Task)-[:DUE_ON]->(:Date)
```

### `Note`

| Property | Type | Notes |
|---|---|---|
| `id` | string | **Unique.** Vault-relative path without `.md` |
| `path` | string | Vault-relative path with extension |
| `title` | string | Frontmatter `title`, else the first `# H1`, else the file name |
| `tags` | list<string> | Lower-cased, de-duplicated; frontmatter plus inline `#tags` |
| `aliases` | list<string> | Frontmatter `aliases` |
| `body` | string | Markdown without frontmatter (full-text indexed) |
| `frontmatter` | string | Frontmatter as a JSON string (nested maps can't be property values) |
| `hash` | string | BLAKE3 of the file; unchanged hash (and `props_hash`) means the node is skipped on sync |
| `props_hash` | string | BLAKE3 of the note's type, typed properties, days and the files its links reach: changes when `.obsidian/types.json`, `.monk/types/`, the daily-note settings or an added or removed attachment change what an unchanged file means |
| `type` | string | The note type (`type: Book`), spelled as its definition spells it; absent without one |
| `p_<property>` | as typed | Each frontmatter property but `tags`, `aliases` and `type`, by its type ([vault-format.md](vault-format.md#properties-and-types)): text and link targets as strings, numbers, booleans, dates as `YYYY-MM-DD` and datetimes as `YYYY-MM-DDTHH:MM:SS` strings (they sort and compare as text; `date(n.p_due)` makes a date), lists of strings. A value that does not fit its type is stored as written, and a map or mixed list as JSON text. Gone from the node when gone from the frontmatter |
| `word_count` | int | Words outside code blocks |
| `base_blocks` | list<string> | The YAML of each ` ```base ` block in the body, in order: views embedded in the note (`monk base NOTE.md --block N`) |
| `callouts` | list<string> | The kind of each callout (`> [!tip]`), lower-cased, in order |
| `footnotes` | list<string> | The names of the footnotes defined (`[^1]:`) |
| `highlights` | list<string> | The text of each `==highlight==` |
| `former_ids` | list<string> | Ids the note had before it was renamed, oldest first; never contains the current id. Absent until the first rename |
| `indexed_at` | datetime | When the node was last written |

### `Tag` and `Missing`

| Label | Property | Notes |
|---|---|---|
| `Tag` | `name` (**unique**) | `project`, `area/health`, … |
| `Missing` | `name` (**unique**) | A `[[link]]` target with no note, as written. Shows notes you have linked to but not yet written |
| `Type` | `name` (**unique**) | A note type in use (`Book`); types defined in `.monk/types/` but used by no note have no node |
| `Date` | `day` (**unique**) | A day, `YYYY-MM-DD`, that a note or task is on. Gone when nothing is on it |
| `File` | `path` (**unique**), `name`, `ext` | An attachment that a note links or embeds: any file but a note. Gone when no note links it |
| `Block` | `id` (**unique**), `note_id`, `block_id`, `line`, `text` | A block with an id (`^edges`) ([vault-format.md](vault-format.md#what-monk-reads)). `id` is `<note id>#^<block id>`; rewritten whenever the note is |
| `Canvas` | `path` (**unique**), `name`, `nodes`, `edges`, `cards`, `groups`, `urls` | A `.canvas` file: counts of its nodes and edges, the text of its text cards, its group labels and link-card URLs |
| `Heading` | `id` (**unique**), `note_id`, `text`, `level`, `line`, `ordinal` | A heading of a note ([ADR 0034](adr/0034-vfs-native-vault.md)). `id` is `<note id>#<text>`, with ` (2)`, ` (3)` added to a repeated heading's text; `level` is 1 to 6, `line` the file line (from 1), `ordinal` its place among the note's headings (from 1). Kept by `id` across syncs, so links to it survive edits elsewhere in the note |
| `Task` | `id` (**unique**), `note_id`, `ordinal`, `line`, `text`, `status`, `mark`, `due`, `scheduled`, `start`, `done`, `block` | A `- [ ]` item ([vault-format.md](vault-format.md#tasks)). `id` is `<note id>#<ordinal>` (the task's place among the note's tasks, from 1), so it changes when tasks above it come and go; the note's tasks are rewritten whenever the note is. `status` is `todo`, `done`, `in_progress`, `cancelled` or `other`; dates are `YYYY-MM-DD` strings |

Orphaned `Tag`, `Missing`, `Type`, `Date` and `File` nodes are deleted at the end of every sync (a `File` or `Missing` a canvas shows is not orphaned).

`(:Meta {key: 'index', version, stamp})` records which indexing wrote the graph
(`INDEX_VERSION`, now 8); a sync that finds another version rewrites every note and
edge. `stamp` is a random value each sync writes: a process that keeps the
graph's state in memory (`monk watch`, the app; `GraphState`) checks it
before a sync and reads the graph again when another writer has been there.

### `LINKS_TO`

| Property | Values |
|---|---|
| `kind` | `link` (`[[x]]`, `[t](x.md)`), `embed` (`![[x]]`) or `cite` (`[@key]`, a Pandoc citation; resolved through the notes' `citekey`, else `Missing` named `@key`) |
| `heading` | `Goals` in `[[x#Goals]]`, else absent |
| `block` | `edges` in `[[x#^edges]]`, else absent. The edge goes to the note; `(:Note {id: x})-[:HAS_BLOCK]->(:Block {block_id: 'edges'})` is the block |
| `alias` | `the plan` in `[[x\|the plan]]`, else absent |
| `via` | The frontmatter property the link is the value of (`author` for `author: "[[Jane]]"`); absent for links in the body |
| `order` | The link's position in that property's list, from 0 (a collection's `items`); absent for a single value |
| `line` | The file line the link is on, from 1; absent for a link in the frontmatter |
| `section` | The `id` of the `Heading` the link is under; absent above the first heading and in the frontmatter |

### `HAS_HEADING`, `PARENT`, `REFERS_TO`

A note `HAS_HEADING` each of its headings; a heading's `PARENT` is the
nearest heading above it with a lower level (`## Plot` under `# Dune`). A
link with a heading or a block (`[[Dune#Plot]]`, `[[Dune#^b1]]`) is a
`LINKS_TO` to the note, as before, and also a `REFERS_TO` to the `Heading`
or `Block` itself, with the link's `kind`, `via` and `line`. A link to a
heading or block the note does not have has no `REFERS_TO`: its
`LINKS_TO` with a `heading` and no matching `REFERS_TO` is a broken
section link. A heading's text is matched with case and runs of spaces
ignored, as Obsidian does. `(:Heading)<-[:REFERS_TO]-()` are a section's
backlinks.

### Typed relations

Beside each `LINKS_TO`, a link whose property declares a `relation`
([vault-format.md](vault-format.md#properties-and-types)) is also a typed
edge named by it: `evidence: supports: "[[Claim]]"` gives
`(evidence)-[:SUPPORTS {via: 'supports'}]->(claim)`. A citation in the body
is a `CITES` edge with `via` absent and `locator` the text after the key
(`p. 4` in `[see @key, p. 4]`). Typed edges go only between notes (never to
`Missing`), are rewritten with their note and rebuilt by `monk index`; the
links in the note stay the only copy that counts.

A report (`type: Report`, [reports.md](reports.md)) is an ordinary note:
its `sources` are `DERIVED_FROM {via: 'sources'}` edges to the notes it was
written from. `Report` is a built-in type, so this holds in a vault with no
`Report.toml`. Reports and charts add no labels or properties to the
schema; a ` ```chart ` block is read from the note when it is shown, not
stored in the graph.

### `ON_DAY`, `HAS_TASK`, `DUE_ON`

`ON_DAY.via` says how the note is on the day: `daily` (it is that day's
daily note, by the vault's daily-note folder and format), `link` (a link in
the body to that day's daily note, or to a plain `YYYY-MM-DD`), or the name
of the date property or the property whose link names the day
(`finished`). Each note has one `HAS_TASK` per task; a task with a due date
is `DUE_ON` that day. Because daily-note settings decide `ON_DAY`, the
note's days count towards `props_hash`.

A link or embed of a file that is not a note (`![[diagram.png]]`,
`[report](docs/q3.pdf)`) goes to its `File` node; one to a file that does not
exist goes to `Missing`, like a note link.

### `CONTAINS`, `CANVAS_EDGE`

A canvas `CONTAINS` what its file cards show (`via: 'file'`, `node` the
card's id) and what the `[[links]]` in its text cards reach (`via: 'link'`).
A path that is no note or file goes to `Missing` (a note by its id, as a
link would). An edge between two file cards is a `CANVAS_EDGE` between what
they show, with the canvas's path, the edge's id and label. Canvases are
rewritten whenever any of them, or what they resolve to, changed;
`(:Meta {key: 'canvas', hash})` records what was written.

### Indexes and constraints

| Name | Kind | On |
|---|---|---|
| `note_id` | uniqueness | `Note.id` |
| `tag_name` | uniqueness | `Tag.name` |
| `missing_name` | uniqueness | `Missing.name` |
| `type_name` | uniqueness | `Type.name` |
| `meta_key` | uniqueness | `Meta.key` |
| `date_day` | uniqueness | `Date.day` |
| `task_id` | uniqueness | `Task.id` |
| `block_id` | uniqueness | `Block.id` |
| `heading_id` | uniqueness | `Heading.id` |
| `file_path` | uniqueness | `File.path` |
| `canvas_path` | uniqueness | `Canvas.path` |
| `note_title` | range | `Note.title` |
| `note_text` | full-text | `Note.title`, `Note.body` |

Every label that may be promoted to long-term memory **must** have a
uniqueness constraint: it is the merge key there, and `relate push`'s when
the memory store is backed up to Neo4j.

## Harness graph: agent working memory

Written only when you approve a `remember` (and a `Session` per
conversation); `monk index` never writes or deletes these labels. Each write
is also a line in `.monk/agent/memory.jsonl` or `.monk/agent/sessions/`, and
`monk index` replays those logs into a graph that has no working memory
(a deleted or rebuilt store) ([ADR 0013](adr/0013-working-memory-storage.md)).
Code: `crates/monk-graph/src/working.rs`.

| Label | Key | Properties |
|---|---|---|
| `Session` | `id` | `title` (the first question), `model`, `started_at` |
| `Entity` | `key` (`<kind>:<name>`, lower-cased) | `kind` (person, project, ...), `name` |
| `Observation` | `id` (hash of text, entities, notes) | `text`, `at`, `session`, `note_ids` (kept even after the notes are gone) |

| Relationship | Meaning |
|---|---|
| `(:Note)-[:MENTIONS]->(:Entity)` | The note mentions the entity |
| `(:Observation)-[:ABOUT]->(:Entity)` | What a statement concerns |
| `(:Observation)-[:FROM]->(:Note\|:Session)` | Provenance |

| Constraint | Kind | On |
|---|---|---|
| `session_id` | uniqueness | `Session.id` |
| `entity_key` | uniqueness | `Entity.key` |
| `observation_id` | uniqueness | `Observation.id` |

## Semantic search

Written by `monk index` when an embedder is set up ([ADR 0012](adr/0012-embedding-provider.md)).
Derived from the vault, so `monk index` rebuilds it; never promoted to long-term memory.
Code: `crates/monk-graph/src/semantic.rs`.

| Label | Key | Properties |
|---|---|---|
| `Chunk` | `id` (`<note id>#<ordinal>`) | `note_id`, `ordinal`, `heading`, `text`, `line` (the chunk's first line in the file, from 1; kept current when lines above it change), `hash` (BLAKE3 of the model name and the embedded text), `embedding` (unit vector) |
| `Meta {key: 'embed'}` | `key` | `model`, `dim`: what the chunks were embedded with |

| Relationship | Meaning |
|---|---|
| `(:Note)-[:HAS_CHUNK]->(:Chunk)` | The note's text, cut by heading and paragraph |
| `(:Note)-[:SUGGESTED_LINK {score, status, rank}]->(:Note)` | `monk suggest-links`: alike, not linked. `status`: `open`, `applied`, `dismissed`; only `open` ones are recomputed. `rank`: its number in the last listing (from 1), cleared from settled edges at the next one |

| Index | Kind | On |
|---|---|---|
| `chunk_id` | uniqueness | `Chunk.id` |
| `chunk_embedding` | vector, cosine, the model's dimension | `Chunk.embedding` |

A chunk is embedded again only when its hash changes. A different model (or
dimension) drops every chunk and the vector index, then rebuilds them.
`SUGGESTED_LINK` edges survive re-indexing (sync never deletes them, except
with their note), so a dismissal holds until the store is rebuilt.

## Long-term memory: the memory store, mirrored to Neo4j

Written by `monk promote` into the memory store, `<data dir>/memory/graph`
([memory.md](memory.md), [ADR 0029](adr/0029-relate-first-memory-neo4j-backup.md)).
`monk memory backup` copies it, unchanged, into Neo4j. Its own schema, not
the harness graph's: keys name the vault. Code:
`crates/monk-memory/src/promote.rs`, `store.rs`.

| Label | Key | Properties |
|---|---|---|
| `Note` | `key` = `<vault>:<note id>` | `vault`, `source_id` (the note id), `path`, `title`, `type`, `tags`, `aliases`, `properties` (JSON string), `updated_at`, `promoted_at`, `body` (only when bodies are promoted), `archived_at` (once the note left its vault) |
| `Entity` | `key` = the note's `entity_key`; else its first identifier, in the order `doi:`, `arxiv:`, `pmid:`, `isbn:`, `orcid:`, `wikidata:`, `mesh:` (normalised: `doi:10.1038/nature04286`, `wikidata:Q35831`); else `<type>:<title>` lower-cased | `kind` (the type), `name` |
| `Tag` | `name` | |

| Relationship | Meaning |
|---|---|
| `(:Note)-[:ABOUT]->(:Entity)` | A typed note is about its entity |
| `(:Note)-[:MENTIONS]->(:Entity)` | The note links to a typed note |
| `(:Note)-[:LINKS_TO]->(:Note)` | A link between two promoted notes |
| `(:Note)-[:TAGGED]->(:Tag)` | |

Every relationship carries `promoted_at`, the run that wrote it; a
promotion removes the pushed notes' relationships from earlier runs.
Times are ISO-8601 UTC strings (`2026-12-08T06:20:44Z`).

| Constraint or index | Kind | On |
|---|---|---|
| `monk_note_key` | uniqueness | `Note.key` |
| `monk_entity_key` | uniqueness | `Entity.key` |
| `monk_tag_name` | uniqueness | `Tag.name` |
| `monk_note_text` | full-text (memory store only) | `Note.title`, `Note.body` |

The constraints are the merge keys of a promotion and of `relate push`
(created in Neo4j by the first backup). An entity key does not name a vault,
so entities shared between vaults merge into one node; a note key does.
Because identifiers come first, the same paper or concept merges across
vaults even when its notes are titled differently.

## Packs

A pack ([packs.md](packs.md), [ADR 0032](adr/0032-composable-relate-packs.md))
is any Relate store that keeps the key contract: every node but `:Pack` has
a unique string `key` (`<kind>:<slug>`) and a label with a uniqueness
constraint on it; relationships are identified by `(a.key, type, b.key,
r.key?)`. Each pack describes itself:

```
(:Pack {key: 'pack:<name>', name, version, description, requires: ['name@>=1'],
        schema: ['CREATE … IF NOT EXISTS', …], built_with, built_at, composed_of: ['name@version', …]})
```

and every node lists the packs it came from in `packs`. Entities that
agents look up (characters, places, concepts, archetypes) also carry the
`Entity` label, keyed by its `entity_key` constraint.

## Mission stores

One per mission, `<vault>/.monk/missions/<id>/graph`
([missions.md](missions.md), [ADR 0033](adr/0033-multi-agent-missions.md)).
Its schema is `crates/monk-mission/src/schema.cypher`, which a test keeps
equal to `examples/relate/mission-core/schema.cypher`. Every label is keyed,
so the store is a pack. It holds the seed packs' nodes as composed, plus:

| Label | Key | Properties |
|---|---|---|
| `Mission` | `mission` | `id`, `title`, `template`, `goal`, `brief`, `synopsis`, `status` (`new`, `planned`, `approved`, `running`, `paused`, `blocked`, `done`), `reason`, `plan_approved_at`, `budget_tokens`, `used_tokens`, `seeds`, `created_at` |
| `Role` | `role:<name>` | `name`, `prompt`, `tools`, `effort` |
| `Task` | `task:<id>`; follow-ups `task:<id>/review-<n>`, `task:<id>/rev-<n>` | `title`, `kind`, `role`, `brief`, `order`, `status` (`planned`, `running`, `done`, `failed`, `cancelled`), `stage` (`work`, `review`, `revision`), `round`, `root` (the work task's key), `subject` (the artifact a review checks or a revision rewrites), `attempts`, `tokens`, `session`, `error`, `started_at`, `finished_at` |
| `Artifact` | `artifact:<task id>` | `kind` (`review` for reviews), `title`, `body`, `summary`, `words`, `version`, `root`, `order`, `stage`, `at`, `embedding`, `queued_path`, `queued_at`, `pending` |
| `Entity` | `<kind>:<slug>` (or a seed's key) | `kind`, `name`, `aliases`, `description`, `created_by` |
| `Fact` | `fact:<task id>/<hash>` | `text`, `status` (`active`, `retracted`), `at`, `task`, `embedding`, `retracted_because` |
| `Issue` | `issue:<task id>/<hash>` | `text`, `quote`, `severity` (`minor`, `major`), `status` (`open`, `resolved`), `task`, `resolved_by` |
| `Decision` | `decision:<hash>` | `text`, `at`, `task` |

| Relationship | Meaning |
|---|---|
| `(:Task)-[:DEPENDS_ON]->(:Task)` | Must be done first (with its reviews and revisions) |
| `(:Task)-[:PRODUCED]->(:Artifact)` | The piece a task submitted |
| `(:Artifact)-[:REVISES]->(:Artifact)` | A revision of an earlier version |
| `(:Artifact)-[:REVIEWS]->(:Artifact)` | A review report on a piece |
| `(:Artifact)-[:MENTIONS]->(:Entity)` | Entities a piece involves |
| `(:Task)-[:RECORDED]->(:Fact)`, `(:Fact)-[:ABOUT]->(:Entity)` | Who recorded a fact, and what it is about |
| `(:Issue)-[:ON]->(:Artifact)`, `(:Task)-[:RESOLVES]->(:Issue)` | A review's issue, and the revision that answered it |

Indexes: `task_status`; full-text `entity_text` (name, description),
`fact_text` and `artifact_text` (title, summary); and, made by
`monk mission new` for the vault's embedder, the vector indexes
`fact_embedding` and `artifact_embedding` (cosine).

## Monk's own research state

Not in either graph, and not vault notes:

| File | Holds |
|---|---|
| `<vault>/.monk/research/dismissed.toml` | Keys of the contradictions and bridges dismissed in the app or with `monk bridges --dismiss`; a dismissed one is listed again only with `--all` or **Show dismissed** |
| `<vault>/.monk/cache/lookup/<blake3>.json` | Answers of DOI, arXiv, PubMed, ISBN, Wikidata and MeSH lookups, named by a BLAKE3 hash of the request's `Accept` header and URL; delete the folder to ask again. Git ignores `.monk/cache/` |
