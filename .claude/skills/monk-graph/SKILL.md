---
name: monk-graph
description: Query or change Monk's graphs — the per-vault Relate harness graph (.monk/graph), the Relate memory store shared by vaults (long-term memory), and its optional Neo4j backup. Covers the schema, safe query patterns, adding labels/constraints, promotion and backup. Use for: query my vault graph, add a label, change the graph schema, find orphans/missing notes, promote to long-term memory, back up to Neo4j.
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
| Memory store (long-term memory) | `<data dir>/memory/graph` (`monk memory path`; Relate, shared by vaults) |
| Memory code | `crates/monk-memory/src/` (`store.rs`, `promote.rs`, `backup.rs`, `restore.rs`) |
| Neo4j backup creds | `<data dir>/memory/neo4j.env` or `<vault>/.monk/neo4j.env` (git-ignored) |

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
   `IF NOT EXISTS`. A label that may ever be promoted **needs a uniqueness
   constraint**: promotion merges on it, and so does `relate push` to the
   Neo4j backup.
2. Document it in `docs/data-model.md` (table of properties + meaning).
3. If sync produces it, extend `sync.rs` inside the existing transaction and
   assert it in `crates/monk-graph/tests/relate_sync.rs`.
4. If it is working memory, make sure `sync_vault` cannot delete it (its
   deletes are scoped to vault-derived labels).

## Long-term memory and its Neo4j backup (ADR 0029)

Relate first: long-term memory is the memory store, and Neo4j is only an
optional backup. Nothing may need Neo4j to work.

```bash
monk promote --tag evergreen              # dry run: new / updated / kept / stale links / to archive
monk promote --tag evergreen --apply      # one transaction into the memory store
monk recall 'MATCH (n:Note) RETURN n.vault AS vault, count(*) AS n'   # read-only
relate query "MATCH (e:Entity) RETURN e.key LIMIT 20" \
  --database "$(monk memory path)" --read-only --mode table
monk memory backup                        # relate push's plan into Neo4j
monk memory backup --apply
monk memory snapshot                      # relate clone into snapshots/<time>.rl
```

Show the user the dry run and write only after they agree. Promotion and
backup never delete a note; archived sources get `archived_at`. A Neo4j on
another machine is reached only over TLS (`neo4j+s://`, `bolt+s://`,
`https://`); never pass `--allow-plaintext`.

## Packs and mission stores (ADR 0032, 0033)

A **pack** is a Relate store with a key contract:

- every node except `:Pack` has a unique string `key` (`<kind>:<slug>`);
- every node has a label with a uniqueness constraint on `key`;
- one `:Pack {key: 'pack:<name>', …}` node describes the pack.

The code is in `monk-graph/src/pack.rs`. The sources and the queries that
need several packs are in `examples/relate/` (`docs/packs.md`).

```bash
monk pack build examples/relate/math-foundations -o /tmp/m.rl
monk pack check /tmp/m.rl
monk pack compose /tmp/q.rl /tmp/m.rl -o /tmp/mq.rl          # dry run: order, counts, conflicts
monk pack compose /tmp/q.rl /tmp/m.rl -o /tmp/mq.rl --apply
relate query --database /tmp/mq.rl --read-only --mode table "MATCH (n:Pack) RETURN n.name, n.version"
```

**A mission store** is `<vault>/.monk/missions/<id>/graph`, and it is a
pack too (`docs/data-model.md#mission-stores`).

- Its schema is `monk-mission/src/schema.cypher`. Keep it equal to
  `examples/relate/mission-core/schema.cypher`; a test checks this.
- While `monk mission run` holds the store, it serves it. Read it with
  `--read-only`; never write to it by hand during a run.
- Agents find entities through the `Entity` label by key, name or alias.
  When you add entity-like nodes to a pack, give them that label too.

