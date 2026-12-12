# Storage tiers

Monk keeps knowledge in four places. Each has a different job and a
different owner. Everything but the last runs on this machine, embedded,
with no server: the vault is Markdown, and the rest is Relate.

![Storage tiers: the vault (yours, forever, the source), the Relate harness graph (Monk's, rebuilt from the vault and from the agent's logs), the Relate memory store (yours through Monk, curated, across vaults) and an optional Neo4j backup of it.](diagrams/storage-tiers.svg)

| Tier | Where | Owner | Lifetime | Rebuildable? |
|---|---|---|---|---|
| **Vault** | `*.md` files | You | Forever | It *is* the source |
| **Harness graph** | `<vault>/.monk/graph` (Relate, embedded) | Monk | As long as the vault | Vault-derived part: yes. Working memory: from its logs in `.monk/agent/` |
| **Long-term memory** | `<data dir>/memory/graph` (Relate, embedded), shared by your vaults | You, through Monk | Years, across vaults | No: it is curated. Snapshots and the backup protect it |
| **Backup** (optional) | A Neo4j server, usually remote, over TLS | You | As long as you keep it | It is a copy of long-term memory |

The order matters: a feature that needs Neo4j to work is a bug. Neo4j is
reached only to back up (`relate push`), to restore (`relate pull`) and
when you ask it (`monk recall --neo4j`)
([ADR 0029](adr/0029-relate-first-memory-neo4j-backup.md)).

## Harness graph: Relate

"Harness" means the graph the agent works in. It has two parts.

1. **Vault projection** (`Note`, `Heading`, `Tag`, `Missing`, `LINKS_TO`,
   `REFERS_TO`, `TAGGED`, ...). Derived from the Markdown, file by file as
   files change (`monk watch`, the app). It is never edited directly: a
   Cypher write to it becomes reviewed file edits, or is refused when
   Markdown cannot hold it ([vfs.md](vfs.md)). `rm -rf .monk/graph && monk
   index` rebuilds it exactly.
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
  your vault, because the engine would own your files: it adds `type` and
  `name` to every note, writes `index.md` and `log.md`, and refuses hand edits
  while open. Monk's own write-back ([vfs.md](vfs.md), [ADR
  0034](adr/0034-vfs-native-vault.md)) keeps the files as you wrote them. It could be a
  human-readable format for the agent's working memory, but
  [ADR 0013](adr/0013-working-memory-storage.md) keeps working memory in the
  graph, with JSON-lines logs in `.monk/agent/` as its durable record.

## Long-term memory: the memory store

The harness graph belongs to one vault and holds a lot of short-lived data.
Long-term memory is where knowledge goes once it has proven worth keeping:

- the people, projects, papers and concepts you return to over years;
- facts with their provenance (which note, which vault, when);
- connections across vaults (work and personal, one field and another),
  which no single vault can hold.

It is a Relate store in your data folder, not in a vault, so every vault
promotes into the same one ([memory.md](memory.md)). The same reasons that
make Relate fit the harness graph make it fit here: no server, openCypher,
transactions, constraints, full-text search, read-only snapshots.

### Promotion

`monk promote` writes the notes a scope selects into the memory store, in
one transaction, merged on uniqueness constraints:

```bash
monk promote --tag evergreen            # what would change
monk promote --tag evergreen --apply
```

Rules:

1. **Opt-in and scoped.** Nothing is promoted by default. A scope is tags,
   folders, ids or saved queries, named in `[memory.scopes]` or given as flags.
2. **Idempotent.** Promoting the same thing twice gives the same store.
3. **Never deletes a note.** When a promoted note leaves the vault, its
   long-term node gets `archived_at` instead.
4. **Provenance on every note.** Each carries `vault`, `source_id`,
   `updated_at` and `promoted_at`, so you can trace any long-term fact back
   to its note.
5. **Bodies stay local.** By default only titles, tags, properties and
   relationships are promoted. Full note bodies stay in the vault.

### Recall

`monk recall` (and the agent's `recall` tool) queries the memory store
read-only for context the current vault doesn't have, such as "what did I
conclude about X last year?". Results carry their provenance.

## Backup: Neo4j (optional)

`monk memory backup` copies the memory store into a Neo4j server with
`relate push`; `monk memory restore --from-neo4j` copies it back with
`relate pull`, beside the current store until you apply it. A server on
another machine is reached over TLS only, and the credentials live in
`<data dir>/memory/neo4j.env` (or a vault's `.monk/neo4j.env`), never in
`config.toml`. Neo4j Browser and Bloom work on the backup.
`docker compose up -d` starts a local Neo4j 2026.10 on `127.0.0.1` for
trying it out and for the tests. See [memory.md](memory.md#back-up-to-neo4j-optional)
and [configuration.md](configuration.md).

Between backups, `monk memory snapshot` keeps a local copy of the store in
one `.rl` file. With `[memory] backup_every_hours` set, `monk watch` and the
app back up on their own: to Neo4j when it is set up, else as a snapshot,
keeping the newest `keep_snapshots`.

## Mission stores

Each mission ([missions.md](missions.md)) has its own Relate store in
`<vault>/.monk/missions/<id>/graph`, beside its template, event log and
sub-agent transcripts. It is the mission's task board and the memory its
sub-agents share. It is not derived from the vault and `monk index` never
touches it; it is not long-term memory either. Its pieces reach the vault
only as proposals you review, and its memory can be exported as a pack
(`monk mission pack`) and promoted from the notes you accept.

The store is git-ignored like `graph/` (and listed in `.git/info/exclude`
by `monk git init`), so a mission stays on the machine that ran it. Its
`template.toml`, `events.jsonl` and `sessions/` are not ignored: they
travel with the vault like the agent's own sessions.

## What's in `.monk/`

`monk init` creates `.monk/` with a `config.toml` and a `.gitignore`. Some of
what lands there belongs to the vault and travels with it; the rest is this
machine's state and is git-ignored (`monk git init` also lists it in
`.git/info/exclude`).

![Inside .monk/: config.toml, types/, snippets/, bookmarks.toml, research/dismissed.toml and agent/ travel with the vault; graph/, graph.serve.json, history/, neo4j.env, generated pages, the lookup cache, workspace.json, trash.jsonl and the lock files stay on this machine.](diagrams/monk-folder.svg)

Two things in the local half need care:

- **`history/` is not rebuildable.** It holds the earlier versions of your
  notes ([ADR 0008](adr/0008-history-snapshots.md)). Deleting it loses old
  versions, never current notes.
- **`neo4j.env` and `graph.serve.json` hold secrets.** The first has the
  Neo4j backup's password, the second the password of a running `relate serve`
  (written with mode `0600`). Both are git-ignored; keep them that way.

Everything else local is derived or disposable: `graph/` is rebuilt by
`monk index`, `views/`, `site/` and `exports/` are pages Monk generated, and
`cache/lookup/` holds answers of DOI, PubMed, Wikidata and other lookups
(delete it to ask again).

`research/dismissed.toml` travels with the vault: it lists the
contradictions and bridges you dismissed, so another machine does not show
them again.
