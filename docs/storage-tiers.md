# Storage tiers

Monk keeps knowledge in three places. Each has a different job and a different
owner.

| Tier | Where | Owner | Lifetime | Rebuildable? |
|---|---|---|---|---|
| **Vault** | `*.md` files | You | Forever | It *is* the source |
| **Harness graph** | `<vault>/.monk/graph` (Relate, embedded) | Monk | As long as the vault | Vault-derived part: yes. Working memory: no |
| **Long-term memory** | Neo4j server (local) | You, through Monk | Years, across vaults | No: it is curated |

## Harness graph: Relate

"Harness" means the graph the agent works in. It has two parts.

1. **Vault projection** (`Note`, `Tag`, `Missing`, `LINKS_TO`, `TAGGED`).
   Derived from the Markdown. `monk index` overwrites it, so editing it by hand
   is pointless. `rm -rf .monk/graph && monk index` rebuilds it exactly.
2. **Working memory** (phase 3: `Session`, `Observation`, `Entity`, `MENTIONS`,
   …). Written by the agent during conversations: entities it extracted,
   summaries, decisions. `monk index` never touches these labels. Losing them
   loses agent context, but not your notes.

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
  human-readable format for the agent's working memory; that is being
  considered for phase 3.

## Long-term memory: Neo4j

The harness graph belongs to one vault and holds a lot of short-lived data.
Long-term memory is where knowledge goes once it has proven worth keeping:

- the people, projects, organizations and concepts you return to over years;
- facts with their provenance (which note, which session, when);
- connections across vaults (work and personal), which no single vault can
  hold.

### Promotion (phase 2)

Promotion copies a scoped subgraph from Relate into Neo4j with
`relate push`. Every promoted label has a uniqueness constraint in the harness
schema, and that constraint is the merge key:

```bash
relate push --to <vault>/.monk/neo4j.env --database <vault>/.monk/graph \
  --query "MATCH (n:Note)-[r:LINKS_TO]->(m:Note) WHERE 'evergreen' IN n.tags RETURN n, r, m" \
  --dry-run
```

Rules:

1. **Opt-in and scoped.** Nothing is promoted by default. A promotion is a
   query: by tag (`#evergreen`), by folder, by entity type, or one note the agent
   suggests and you approve.
2. **Idempotent.** Pushing the same thing twice produces the same remote state.
3. **Never deletes.** `relate push` never deletes on the remote. When a note is
   deleted from the vault, its long-term node is marked `archived: true` instead
   (phase 2 adds this).
4. **Provenance on every node.** Each node carries `vault`, `source_id` and
   `promoted_at`, so you can trace any long-term fact back to its note.
5. **Bodies stay local.** By default only titles, tags, summaries and
   relationships are promoted. Full note bodies stay in the vault.

### Recall

The agent queries Neo4j read-only for context the current vault doesn't have,
such as "what did I conclude about X last year?". Results are cited with their
provenance.

### Running Neo4j locally

`docker compose up -d` starts Neo4j 5.26 LTS bound to `127.0.0.1` only. The
credentials live in `.env` and `<vault>/.monk/neo4j.env`, and both are
git-ignored. See [configuration.md](configuration.md).
