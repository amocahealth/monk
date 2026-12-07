---
name: monk-graph
description: Query or change Monk's graphs — the per-vault Relate harness graph (.monk/graph) and the Neo4j long-term memory. Covers the schema, safe query patterns, adding labels/constraints, and promotion with relate push. Use for: query my vault graph, add a label, change the graph schema, find orphans/missing notes, promote to Neo4j.
---

# Working with Monk's graphs

The global `relate` skill covers the Relate CLI and Cypher dialect; this skill
covers Monk's conventions on top of it.

## Where things are

| What | Where |
|---|---|
| Harness store | `<vault>/.monk/graph` (Relate directory store) |
| Schema (code) | `crates/monk-graph/src/schema.rs` |
| Schema (prose) | `docs/data-model.md` — keep identical to the code |
| Sync | `crates/monk-graph/src/sync.rs` |
| Read queries | `crates/monk-graph/src/queries.rs` |
| Neo4j creds | `<vault>/.monk/neo4j.env` (git-ignored) |

## Schema at a glance

```
(:Note {id, path, title, tags, aliases, body, frontmatter, hash, word_count, indexed_at})
(:Tag {name})   (:Missing {name})
(:Note)-[:LINKS_TO {kind: 'link'|'embed', heading, alias}]->(:Note|:Missing)
(:Note)-[:TAGGED]->(:Tag)
```

Unique: `Note.id`, `Tag.name`, `Missing.name`. Full-text index `note_text` on
`Note.title`, `Note.body`. `Note.id` = vault-relative path without `.md`.

## Querying

- From a shell: `monk query "<cypher>"` (read-only) or
  `relate query "<cypher>" --database <vault>/.monk/graph --read-only --mode table`.
- Always `LIMIT` exploratory queries.
- Useful patterns:

```cypher
// wanted notes: linked but not written
MATCH (m:Missing)<-[:LINKS_TO]-(n:Note) RETURN m.name, count(n) AS refs ORDER BY refs DESC LIMIT 20;
// orphans
MATCH (n:Note) WHERE NOT EXISTS { (n)--() } RETURN n.id LIMIT 50;
// hubs
MATCH (n:Note)<-[:LINKS_TO]-(s) RETURN n.id, count(s) AS backlinks ORDER BY backlinks DESC LIMIT 10;
// full-text
CALL db.index.fulltext.queryNodes('note_text', $text) YIELD node, score RETURN node.id, score LIMIT 10;
```

## Changing the graph from Rust

- Values only as params: `relate.query(CYPHER, &params! { "id" => id })`.
  Statements are literals or `const`s, never `format!`.
- Multi-statement writes: `relate.transaction(&[...], &params)` — atomic; it
  joins each statement onto one line, so keep string literals out.
- Reads anyone types → `relate.clone().read_only()`.
- Never write vault-derived labels (`Note`, `Tag`, `Missing`, `LINKS_TO`,
  `TAGGED`) outside `sync_vault` — the next `monk index` overwrites them. Agent
  working memory uses its own labels (see data-model.md, phase 3).

## Adding a label or relationship

1. Add the constraint/index to `STATEMENTS` in `schema.rs` with
   `IF NOT EXISTS`. A label that may ever reach Neo4j **needs a uniqueness
   constraint** — `relate push` merges on it.
2. Document it in `docs/data-model.md` (table of properties + meaning).
3. If sync produces it, extend `sync.rs` inside the existing transaction and
   assert it in `crates/monk-graph/tests/relate_sync.rs`.
4. If it is working memory, make sure `sync_vault` cannot delete it (its
   deletes are scoped to vault-derived labels).

## Promotion to Neo4j (phase 2)

Always plan first, then push a scoped query, never the whole store:

```bash
relate push --to <vault>/.monk/neo4j.env --database <vault>/.monk/graph \
  --query "MATCH (n:Note)-[r:LINKS_TO]->(m:Note) WHERE 'evergreen' IN n.tags RETURN n, r, m" --dry-run
```

Show the user the dry-run report and push only after they agree. `relate push`
never deletes remotely; archived sources are flagged, not removed. Never
expose Neo4j beyond `127.0.0.1`.
