# Data model

The schema lives in code in `crates/monk-graph/src/schema.rs`. This page is
the prose version. **Change both together.**

## Identity

A note's id is its vault-relative path, `/`-separated, without `.md`:
`Projects/Monk.md` → `Projects/Monk`. The id is the merge key in both graphs,
so renaming a file changes the id. A sync that sees a note vanish and one with
the same content hash appear (one-to-one) renames the node in place instead:
the node and whatever is attached to it survive, and the old id goes into
`former_ids`. Links that still use the old name are fixed only through
`monk fix-links` (see [cli.md](cli.md#renames)).

## Harness graph: vault projection (today)

```
(:Note)-[:LINKS_TO {kind, heading, alias}]->(:Note)
(:Note)-[:LINKS_TO {kind, heading, alias}]->(:Missing)
(:Note)-[:TAGGED]->(:Tag)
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
| `hash` | string | BLAKE3 of the file; unchanged hash means the node is skipped on sync |
| `word_count` | int | Words outside code blocks |
| `former_ids` | list<string> | Ids the note had before it was renamed, oldest first; never contains the current id. Absent until the first rename |
| `indexed_at` | datetime | When the node was last written |

### `Tag` and `Missing`

| Label | Property | Notes |
|---|---|---|
| `Tag` | `name` (**unique**) | `project`, `area/health`, … |
| `Missing` | `name` (**unique**) | A `[[link]]` target with no note, as written. Shows notes you have linked to but not yet written |

Orphaned `Tag` and `Missing` nodes are deleted at the end of every sync.

### `LINKS_TO`

| Property | Values |
|---|---|
| `kind` | `link` (`[[x]]`, `[t](x.md)`) or `embed` (`![[x]]`) |
| `heading` | `Goals` in `[[x#Goals]]`, else absent |
| `alias` | `the plan` in `[[x\|the plan]]`, else absent |

Embeds of non-Markdown files (`![[diagram.png]]`) are attachments and create no
edge (attachment nodes are planned).

### Indexes and constraints

| Name | Kind | On |
|---|---|---|
| `note_id` | uniqueness | `Note.id` |
| `tag_name` | uniqueness | `Tag.name` |
| `missing_name` | uniqueness | `Missing.name` |
| `note_title` | range | `Note.title` |
| `note_text` | full-text | `Note.title`, `Note.body` |

Every label that may be promoted to Neo4j **must** have a uniqueness constraint:
`relate push` uses it as the merge key.

## Harness graph: agent working memory (phase 3, draft)

| Label | Key | Meaning |
|---|---|---|
| `Session` | `id` | One agent conversation |
| `Entity` | `key` (`type:normalized-name`) | A person, project, organization, concept or place found in notes |
| `Observation` | `id` | A dated statement the agent derived, with its source |
| `Chunk` | `id` (`note-id#n`) | A slice of a note body with an `embedding` vector, for semantic search |

| Relationship | Meaning |
|---|---|
| `(:Note)-[:MENTIONS]->(:Entity)` | Entity extraction |
| `(:Observation)-[:ABOUT]->(:Entity)` | What a statement concerns |
| `(:Observation)-[:FROM]->(:Note\|:Session)` | Provenance |
| `(:Note)-[:HAS_CHUNK]->(:Chunk)` | Retrieval units |
| `(:Note)-[:SUGGESTED_LINK {score, status}]->(:Note)` | Link suggestions waiting for your review |

`monk index` never touches these labels.

## Neo4j long-term memory (phase 2, draft)

Same labels as the harness graph, plus provenance on every node:

| Property | Meaning |
|---|---|
| `vault` | Name of the vault it came from |
| `source_id` | `Note.id` (or entity key) in that vault |
| `promoted_at` | First promotion time |
| `updated_at` | Last promotion time (used with `relate push --updated-at`) |
| `archived` | `true` once the source is gone; never deleted automatically |

Merge keys in Neo4j are composite: `(vault, source_id)` for notes, `key` for
entities, so that entities shared between vaults merge into one node.
