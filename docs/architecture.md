# Architecture

Monk has four layers. Each layer depends only on the layers below it, and each
has a single job.

```mermaid
flowchart TB
    subgraph Interfaces
        CLI["monk-cli<br/>(today)"]
        APP["desktop app<br/>(phase 4)"]
        MCP["MCP server<br/>(phase 3)"]
    end
    subgraph Intelligence
        AGENT["monk-agent<br/>Claude loop + tools (phase 3)"]
    end
    subgraph Knowledge
        GRAPH["monk-graph<br/>Relate client, schema, sync, queries"]
        LTM["monk-memory<br/>Neo4j promotion + recall (phase 2)"]
    end
    subgraph Foundation
        VAULT["monk-vault<br/>scan, parse, resolve links"]
        CORE["monk-core<br/>Note, NoteId, Link, Config"]
    end
    CLI --> GRAPH & VAULT
    APP --> AGENT
    MCP --> AGENT
    AGENT --> GRAPH & LTM & VAULT
    LTM --> GRAPH
    GRAPH --> VAULT --> CORE
```

| Crate | Status | Job | Must not |
|---|---|---|---|
| `monk-core` | done | Plain data types and the config file | Do I/O beyond the config file |
| `monk-vault` | done | Read Markdown into `Note`s and resolve links | Write to the vault |
| `monk-graph` | done | Drive `relate`, own the harness schema, sync, queries | Interpolate values into Cypher |
| `monk-cli` | done | The `monk` binary | Hold logic that belongs in a library crate |
| `monk-memory` | phase 2 | Promote to and recall from Neo4j | Delete anything in Neo4j by itself |
| `monk-agent` | phase 3 | Claude Messages API loop, tool registry, approvals | Write without an approved proposal |
| `monk-app` | phase 4 | Desktop UI (Tauri) | Bypass the agent's approval flow |

## Data flow

### Indexing (`monk index`)

1. `monk-vault` walks the vault. It skips `.monk/`, `.obsidian/`, `.git/`,
   `.trash/` and `node_modules/`, and parses every `.md` file into a `Note`: id,
   title, tags, aliases, links, frontmatter, body and a BLAKE3 hash.
2. `Resolver` resolves each `[[link]]` the way Obsidian does: full path, then
   unique file name, then alias. A link that matches no note becomes a `Missing`
   target.
3. `monk-graph::sync_vault` reads the `id → hash` map from the graph and
   rewrites only the notes whose hash changed. It deletes notes whose files are
   gone. It rebuilds every `LINKS_TO`/`TAGGED` edge, because a newly created
   note can resolve a link written in an unchanged one. All of this runs in
   **one Relate transaction**: either the whole sync applies or none of it does.

### Querying

Every read goes through `Relate` with JSON parameters (`--fetch-params`). Reads
that a user or the agent types use `Relate::read_only()`. A read-only handle
opens a snapshot, can run while a writer holds the store, and rejects writes
with `WriteOnReadOnlyAccessDatabase`.

### Agent turn (phase 3)

```mermaid
sequenceDiagram
    participant U as You
    participant A as monk-agent
    participant C as Claude API
    participant G as Relate (read-only)
    participant V as Vault
    U->>A: "link my notes about graph databases"
    A->>C: messages + tools
    C-->>A: tool_use search_notes / graph_query
    A->>G: read-only Cypher
    G-->>A: rows
    A->>C: tool_result
    C-->>A: tool_use propose_edit(note, diff)
    A->>U: show diff
    U-->>A: approve
    A->>V: write file
    A->>A: monk index (incremental)
```

## Design rules

1. **The vault is the source of truth.** You can delete `.monk/graph` and
   rebuild it with `monk index` without losing anything. Data that exists only in
   a database is either working memory (harness graph, non-`Note` labels) or
   curated long-term memory (Neo4j), and both are documented in
   [data-model.md](data-model.md).
2. **Parameters, never interpolation.** Every value reaches Cypher as a
   `$param`. `Relate::transaction` collapses whitespace inside statements, which
   is one more reason to keep literals out of Cypher.
3. **One writer.** Relate allows one writing process per store. `monk index` is
   the writer. Readers use read-only handles. A long-running process (the app,
   the MCP server) must own the writer and serialize writes through itself.
4. **Parsing never fails the scan.** A note with bad frontmatter is indexed
   without frontmatter. An unreadable file is reported and skipped.
5. **Swappable engine access.** `monk-graph::Relate` hides that it shells out to
   the `relate` CLI. Moving to the C ABI (`librelate_ffi`), a Rust crate or the
   Bolt server (`relate serve --bolt`) must not change its public API.

## Why these technologies

| Choice | Reason | ADR |
|---|---|---|
| Markdown files | Portable, future-proof, Obsidian-compatible, diffable in git | [0001](adr/0001-markdown-is-the-source-of-truth.md) |
| Relate for the harness graph | Embedded, no server, openCypher, transactions, full-text and vector indexes, `push` into Neo4j | [0002](adr/0002-relate-as-the-harness-graph.md) |
| Neo4j for long-term memory | Mature server, Bolt ecosystem, browser and Bloom tooling, scales past one vault | [0003](adr/0003-neo4j-for-long-term-memory.md) |
| Claude over the Messages API, our own loop | Rust has no official SDK; writes need human approval; the vault stays local | [0004](adr/0004-agent-on-the-messages-api.md) |
| Rust | One fast binary, low memory, safe concurrency for a long-running app | — |
