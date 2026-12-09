# Storage tiers

Monk keeps knowledge in three places. Each has a different job and a different
owner.

![Three tiers: the vault (yours, forever, the source), the Relate harness graph (Monk's, rebuilt from the vault and from the agent's logs), and Neo4j long-term memory (yours through Monk, curated, across vaults).](diagrams/storage-tiers.svg)

| Tier | Where | Owner | Lifetime | Rebuildable? |
|---|---|---|---|---|
| **Vault** | `*.md` files | You | Forever | It *is* the source |
| **Harness graph** | `<vault>/.monk/graph` (Relate, embedded) | Monk | As long as the vault | Vault-derived part: yes. Working memory: from its logs in `.monk/agent/` |
| **Long-term memory** | Neo4j server (local) | You, through Monk | Years, across vaults | No: it is curated |

## Harness graph: Relate

"Harness" means the graph the agent works in. It has two parts.

1. **Vault projection** (`Note`, `Tag`, `Missing`, `LINKS_TO`, `TAGGED`).
   Derived from the Markdown. `monk index` overwrites it, so editing it by hand
   is pointless. `rm -rf .monk/graph && monk index` rebuilds it exactly.
2. **Working memory** (`Session`, `Observation`, `Entity`, `MENTIONS`, ...).
   Written by the agent when you approve a `remember`: entities it found and
   what it observed about them, with the notes they came from. `monk index`
   never touches these labels, and replays them from `.monk/agent/` logs
   into a rebuilt store ([ADR 0013](adr/0013-working-memory-storage.md)).

Why Relate fits this job:

- **Embedded, zero setup.** The store is a directory. There is no server to
  start and no port to open.
- **openCypher**, the same query language Neo4j uses, so queries and mental
  models carry over between the tiers.
- **Transactions** (`.begin` … `.commit` on a script) make a vault sync atomic.
- **Read-only snapshots** that open beside a writer, for safe agent reads.
- **Full-text and vector indexes** (`CREATE FULLTEXT INDEX`, `CREATE VECTOR
  INDEX`, `SEARCH`) for retrieval, without a separate vector database.
- **`relate push`** copies a subgraph into Neo4j with idempotent merges. That
  is how promotion works.

Operational notes:

- One writer process per store. A second writer fails with exit code 5
  (`conflict`).
- Relate sends anonymous usage metrics by default. Turn them off with
  `relate telemetry off`.
- `relate` also has a Markdown storage format (`--snapshot-format markdown`)
  that writes the graph as an Obsidian-style vault. Monk does **not** use it for
  your vault, because the engine would own your files. It could be a
  human-readable format for the agent's working memory, but
  [ADR 0013](adr/0013-working-memory-storage.md) keeps working memory in the
  graph, with JSON-lines logs in `.monk/agent/` as its durable record.

## Long-term memory: Neo4j

The harness graph belongs to one vault and holds a lot of short-lived data.
Long-term memory is where knowledge goes once it has proven worth keeping:

- the people, projects, organizations and concepts you return to over years;
- facts with their provenance (which note, which session, when);
- connections across vaults (work and personal), which no single vault can
  hold.

### Promotion

`monk promote` copies the notes a scope selects into Neo4j
([memory.md](memory.md)). It builds them in Neo4j's shape in a scratch Relate
store, then merges that into Neo4j with `relate push`, on uniqueness
constraints:

```bash
monk promote --tag evergreen            # the notes, and relate push's plan
monk promote --tag evergreen --apply
```

Rules:

1. **Opt-in and scoped.** Nothing is promoted by default. A scope is tags,
   folders, ids or saved queries, named in `[memory.scopes]` or given as flags.
2. **Idempotent.** Pushing the same thing twice produces the same remote state.
3. **Never deletes a note.** When a promoted note leaves the vault, its
   long-term node gets `archived_at` instead.
4. **Provenance on every note.** Each carries `vault`, `source_id`,
   `updated_at` and `promoted_at`, so you can trace any long-term fact back
   to its note.
5. **Bodies stay local.** By default only titles, tags, properties and
   relationships are promoted. Full note bodies stay in the vault.

### Recall

`monk recall` (and the agent's `recall` tool) queries Neo4j in a read session
for context the current vault doesn't have, such as "what did I conclude
about X last year?". Results carry their provenance.

### Running Neo4j locally

`docker compose up -d` starts Neo4j 2026.10 bound to `127.0.0.1` only
(2026.x is needed for `relate push`, see [memory.md](memory.md)). The
credentials live in `.env` and `<vault>/.monk/neo4j.env`, and both are
git-ignored. See [configuration.md](configuration.md).

## What's in `.monk/`

`monk init` creates `.monk/` with a `config.toml` and a `.gitignore`. Some of
what lands there belongs to the vault and travels with it; the rest is this
machine's state and is git-ignored (`monk git init` also lists it in
`.git/info/exclude`).

![Inside .monk/: config.toml, types/, snippets/, bookmarks.toml and agent/ travel with the vault; graph/, graph.serve.json, history/, neo4j.env, generated pages, workspace.json, trash.jsonl and the lock files stay on this machine.](diagrams/monk-folder.svg)

Two things in the local half need care:

- **`history/` is not rebuildable.** It holds the earlier versions of your
  notes ([ADR 0008](adr/0008-history-snapshots.md)). Deleting it loses old
  versions, never current notes.
- **`neo4j.env` and `graph.serve.json` hold secrets.** The first has the
  Neo4j password, the second the password of a running `relate serve`
  (written with mode `0600`). Both are git-ignored; keep them that way.

Everything else local is derived or disposable: `graph/` is rebuilt by
`monk index`, and `views/`, `site/` and `exports/` are pages Monk generated.
