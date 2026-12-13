# Architecture

Monk is a set of Rust crates around one rule: **the Markdown vault is the
source of truth**. Everything else, the Relate harness graph, the embeddings,
long-term memory (a Relate store shared by the user's vaults, optionally
backed up to Neo4j), the published site, is derived from the vault or
curated from it, and every write to the vault goes through one reviewed,
hash-checked path.

![How Monk fits together](diagrams/overview.svg)

## Crates

Each crate has one job. Dependencies only point down: a crate never uses one
drawn above it, and the logic of both binaries lives in library crates that
are tested without them.

![Crates and their dependencies: monk-desktop uses monk-app and monk-editor; monk-cli uses monk-app, monk-mission, monk-publish and monk-git; monk-app uses monk-agent, monk-view, monk-research, monk-lsp, monk-term and monk-github; monk-mission uses monk-agent; monk-agent uses monk-memory; monk-publish uses monk-view and monk-editor; monk-memory and monk-view use monk-graph; monk-graph uses monk-vault and monk-embed; monk-git, monk-research and monk-editor use monk-vault; monk-vault, monk-embed, monk-lsp and monk-github use monk-core; monk-term uses no other Monk crate.](diagrams/crates.svg)

| Crate | Status | Job | Must not |
|---|---|---|---|
| `monk-core` | done | Plain data types, the config file, the user's data folder, the brand, and research identifiers (`ident`: `doi`, `arxiv`, `pmid`, `isbn`, `orcid`, `wikidata`, `mesh`, normalised, and the memory keys made from them) | Do I/O beyond the config file and the data folder's paths |
| `monk-vault` | done | Read Markdown into `Note`s and resolve links | Write to the vault |
| `monk-graph` | done | Drive `relate`, own the harness schema, sync, queries; the live vault (`vfs/live.rs`: per-file projection) and Cypher write-back (`vfs/writeback.rs`, `vfs/roundtrip.rs`; [vfs.md](vfs.md)); composable packs: build, check, compose ([packs.md](packs.md)) | Interpolate values into Cypher; write vault-derived data except from the files |
| `monk-view` | done | Render a map subgraph as offline HTML (mind map and graph views), Mermaid or JSON; lay it out (force-directed, deterministic) for the app's graph view | Load anything from the network; query the graph itself |
| `monk-git` | done | Built-in git: commits, history, pulls planned with `merge-tree` and written as `FileOp`s, push; signing in with a token from the environment (a credential helper for one host); worktrees and clones | Let git write the working tree; commit to a vault where git is not enabled; put a token in a command's arguments |
| `monk-github` | done | The GitHub CLI (`gh`): accounts, one account's token held in memory, per-folder bindings in the data folder, repositories, pull requests, issues, threads as note text ([github.md](github.md), [ADR 0036](adr/0036-github-through-gh.md)) | Store a token; change gh's active account unasked; write the vault |
| `monk-term` | done | Terminals, no GUI: the PTY and its reader thread, emulation (`alacritty_terminal`), screen snapshots as styled runs, keys, mouse, paste and focus encoding, selection, links ([terminal.md](terminal.md), [ADR 0035](adr/0035-terminals.md)) | Know about vaults, agents or accounts (the caller gives the program and its environment) |
| `monk-publish` | done | Static site from `publish: true` notes; single-note HTML/PDF export | Load anything remote; show a note that is not published |
| `monk-cli` | done | The `monk` binary | Hold logic that belongs in a library crate |
| `monk-memory` | done | Long-term memory: the memory store (Relate, in the user's data folder), promotion in one transaction, read-only recall, snapshots; backup to and restore from Neo4j (`relate push`/`pull`, HTTP Query API) ([ADR 0029](adr/0029-relate-first-memory-neo4j-backup.md)) | Delete a note in memory or in Neo4j; write in a recall; reach a remote Neo4j without TLS |
| `monk-agent` | done | Claude Messages API loop (raw HTTPS, SSE, retries), tools, approvals and their log, sessions, the MCP server and its queue of proposals, evals | Write without an approved, recorded proposal |
| `monk-mission` | done | Long multi-agent missions: a Relate store per mission seeded from packs, templates, the plan and its approval, a deterministic scheduler running role sub-agents on threads (the runner serves the store: one writer), mission tools as a `ToolExtension`, context assembly, delivery as pending proposals ([missions.md](missions.md), [ADR 0033](adr/0033-multi-agent-missions.md)) | Write the vault (finished pieces are proposals); give a sub-agent the vault's write tools; let a model decide what runs next |
| `monk-embed` | done | Cut notes into chunks; embed them with the local Model2Vec model or the hashed fallback; fetch the pinned model on request ([ADR 0012](adr/0012-embedding-provider.md)) | Download anything on its own |
| `monk-research` | done | Research over the scanned notes, no GUI: citations and the citation graph, BibTeX/BibLaTeX/CSL-JSON reading and import plans, DOI/arXiv/PubMed/ISBN lookups and Zotero (Better BibTeX, loopback only), the evidence balance, contradictions, provenance, clusters, bridges and Wikidata/MeSH search ([research.md](research.md), [ADR 0030](adr/0030-research-knowledge-model.md)) | Write the vault (it returns plans); go online except through a `Fetch` the caller hands it on an explicit command |
| `monk-app` | done | The app's core, no GUI: vault state, hash-checked saves, `.base` views, capture, watching, graph sync, appearance and Obsidian themes, projects, the window's language servers, the research views (Library, Claims and evidence, Bridges) and the built-in research example; terminal profiles and worktrees; GitHub accounts, lists, clone, publish and import | Start a language server in a folder that is not trusted; write except through `monk-vault`'s checked paths; go online except when the user opens the theme store, installs a theme, asks for a lookup (DOI, arXiv, PubMed, ISBN, OpenAlex, Wikidata, MeSH; Zotero on loopback) or uses GitHub (the pane, clone, publish, import); run a vault's own terminal profiles |
| `monk-editor` | done | The editor model, no GUI: blocks, moves, turn into, live-preview rendering, slash menu, fuzzy matching; the code editor's model, languages, find, the completion list and snippets ([code-editor.md](code-editor.md)) | Do I/O |
| `monk-lsp` | done | The Language Server Protocol client: start a server, JSON-RPC over its stdio, UTF-8 and UTF-16 positions, document sync, answers to the server's own requests; the known servers and their roots ([code-editor.md](code-editor.md#language-servers)) | Start a server by itself (the app decides, in a trusted folder); write files (a server's edits come back as data) |
| `monk-desktop` | done | The `monk-app` window (Dioxus): draws state, forwards events ([app.md](app.md)) | Hold logic that belongs in `monk-app` or `monk-editor`; let the page load anything from the network |

## Data flow

### Indexing (`monk index`)

![Indexing in five steps: scan, resolve, compare, write in one Relate transaction, then replay working memory and embed changed chunks. A conflict with another writer means wait, scan again and retry.](diagrams/indexing.svg)

`monk index`, `monk watch` and the app all call `monk_graph::index_vault`,
which holds `.monk/sync.lock` from the scan to the end of the write:

1. `monk-vault` walks the vault. It skips `.monk/`, `.obsidian/`, `.git/`,
   `.trash/` and `node_modules/`, and parses every `.md` file into a `Note`: id,
   title, tags, aliases, links, frontmatter, body and a BLAKE3 hash. The
   vault's `Schema` (`.obsidian/types.json` and `.monk/types/*.toml`) then
   types each note's properties and names its type.
2. `Resolver` resolves each `[[link]]` the way Obsidian does: full path, then
   unique file name, then alias. A link that matches no note becomes a `Missing`
   target.
3. `monk-graph::sync_vault` reads the `id → hash` map from the graph and
   rewrites only the notes whose hash (or typed properties) changed. It deletes notes whose files are
   gone. It rebuilds the `LINKS_TO`/`TAGGED`/`OF_TYPE` edges of changed notes, and of
   unchanged notes with a link whose target is a name (id, file name or alias)
   of a note that appeared, vanished, was renamed or changed its aliases: only
   those links can resolve differently. `monk index --full` rebuilds them all,
   and a test checks random edit sequences give the same graph both ways. A
   note that vanished
   and a new one with the identical hash (one-to-one) is a rename: the node's
   `id` changes in place and the old one is kept in `former_ids`. Notes left
   unpaired are compared by body (word 3-grams, git's 50% threshold, same file
   name or same folder, unique best match on both sides); only then are the
   old bodies read from the graph. All of this, schema statements included,
   runs in **one Relate transaction**: either the whole sync applies or none of
   it does.
   `monk watch` and the app run the same sync per change: `LiveVault` keeps
   the parsed notes and the graph's state in memory, reads again only the
   files a watcher batch names, and writes them in one transaction
   (`sync_state`). A `Meta.stamp` tells them when another writer has been
   there, and they read the graph again.
4. If the store has no working memory but `.monk/agent/` has logs (a deleted
   or rebuilt store), the logs are replayed into it
   ([ADR 0013](adr/0013-working-memory-storage.md)). With an embedder set up,
   chunks whose text changed are embedded again
   ([ADR 0012](adr/0012-embedding-provider.md)).

If another process holds the store (`conflict`, exit code 5), the sync lets
go of the lock, waits, scans again and retries, so the retry sees the newest
files.

### Writing notes (`monk_vault::edit`)

![Every write: a Patch or FileOp, shown to you first, applied only if the file's hash still matches, with the old version saved to history, an atomic write, and a re-index.](diagrams/write-path.svg)

The only code that writes `.md` files. A change is a `Patch` (path, the hash
of the text it was computed from, new text, changed lines). Callers show the
changed lines first; `Vault::apply_patch` re-reads the file, writes only if
the hash still matches, and replaces it atomically. `monk fix-links` builds its
patches with `Vault::plan_link_fixes`, which rewrites link targets in place
using the parser's own regexes, so it finds links exactly where indexing does.
See [ADR 0005](adr/0005-vault-edits-are-reviewed-patches.md).

Changes to which files exist are `FileOp`s (move, trash, restore), planned by
`Vault::plan_move`/`plan_trash`/`plan_restore` and carried out by
`Vault::apply_op`, with the same hash check; a move never replaces a file.
`FileOp::Put` creates a file or replaces one that still has a given hash;
`monk-git` uses it (and `FileOp::Trash`) to write a pull, and `monk
conflicts` to keep a conflict copy's content. Puts and trash may also reach
the settings that sync with a vault (`.obsidian/`, `.monk/config.toml`,
`.monk/types/`), never `.git/` or Monk's local state
([ADR 0010](adr/0010-sync-with-git-and-file-sync-tools.md)).
`plan_move` resolves every link before and after the move and rewrites only
those whose target would change. Before any of these writes, the version
being replaced goes to `monk_vault::history` (`.monk/history/`, [ADR
0008](adr/0008-history-snapshots.md)).

A folder opened as a project (`Vault::open_project`, [ADR
0026](adr/0026-projects.md)) takes the same paths, but its history, trash and
trash log live in its state folder in the user's data folder, so nothing but
the user's edits is written into it. `Vault::replace` writes a reviewed
replace across files the same way: hash-checked, history first.

### Watching (`monk watch`)

`monk_vault::VaultWatcher` wraps the platform file watcher (`notify`). It drops
events under `.monk/`, which matters because Relate writes there on every sync
and would otherwise re-trigger the watcher forever. It also drops other state
folders and editor noise (and, for a project, paths its own `.gitignore`
covers), and hands out debounced batches. Each batch triggers
the same `index_vault` as `monk index`: a full scan, with unchanged notes
skipped by hash. Monk doesn't trust individual events, because editors save in
very different ways (atomic rename, truncate-and-write, swap files); re-scanning
is cheap and always correct.

### Maps (`monk map`)

`monk_graph::map` extracts a bounded subgraph with a read-only handle: a
breadth-first walk from the note, or the best-connected notes of the vault,
plus every link among the chosen nodes. `monk_view` renders that subgraph
without touching the graph again. The HTML page is a template
(`crates/monk-view/src/map.html`, vanilla JS and SVG, no dependencies). The data
is embedded as escaped JSON so a note title can never break out of its
`<script>` tag, and a CSP (`default-src 'none'`) stops the page from loading
anything. The page computes both layouts itself: a radial tree weighted by leaf
count for the mind map, and a simple O(n²) force simulation for the graph,
which is fine at the default 300-node cap.

### Querying

Every read goes through `Relate` with JSON parameters (`--fetch-params`). Reads
that a user or the agent types use `Relate::read_only()`. A read-only handle
opens a snapshot, can run while a writer holds the store, and rejects writes
with `WriteOnReadOnlyAccessDatabase`.

### One writer per store

![One writer per store: the app or monk watch owns a relate serve and writes .monk/graph.serve.json; other writers send statements to it over HTTP when it answers, or run a relate query process when it does not; read-only handles always open a snapshot with relate query --read-only.](diagrams/relate-transport.svg)

Relate lets one process write a store at a time. A `monk` command that runs
once and exits simply runs `relate query`, which takes the writer lock for
the length of one statement or transaction. The app and `monk watch` stay up,
so they keep the store open in a `relate serve` they own, and publish its
port and password in `.monk/graph.serve.json` (mode `0600`, git-ignored).
Every other writable handle checks that file first and, if the server
answers, sends its statements there as one managed transaction instead of
waiting for the lock. Read-only handles never use the server, because the
server does not refuse writes sent to it. Details and measurements:
[ADR 0014](adr/0014-relate-transport.md).

### Agent turn

![An agent turn: read tools run freely in a loop; a write tool stops for your approval, the decision is logged to approvals.jsonl first, and only an approved edit is applied through monk-vault and re-indexed.](diagrams/agent-turn.svg)

The agent runs its own tool loop on the Messages API. Read tools run as soon
as Claude asks for them; write tools (`propose_edit`, `create_note`,
`remember`) stop the loop until you decide. See [agent.md](agent.md).

## Design rules

1. **The vault is the source of truth.** You can delete `.monk/graph` and
   rebuild it with `monk index` without losing anything. Data that exists only in
   a database is either working memory (harness graph, non-`Note` labels) or
   curated long-term memory (the memory store), and both are documented in
   [data-model.md](data-model.md).
2. **Parameters, never interpolation.** Every value reaches Cypher as a
   `$param`. `Relate::transaction` collapses whitespace inside statements, which
   is one more reason to keep literals out of Cypher.
3. **One writer.** Relate allows one writing process per store. Readers use
   read-only handles, which always run `relate query --read-only`. The app
   and `monk watch` own the writer: they keep the store open in `relate serve`
   and publish it in `.monk/graph.serve.json`, and every other writable
   handle sends its statements there over HTTP while it runs. Without a
   server, each write is a `relate query` process
   ([One writer per store](#one-writer-per-store), [ADR 0014](adr/0014-relate-transport.md)).
4. **Parsing never fails the scan.** A note with bad frontmatter is indexed
   without frontmatter. An unreadable file is reported and skipped.
5. **Swappable engine access.** `monk-graph::Relate` hides how statements
   reach Relate: a `relate query` process, or a running `relate serve`
   (`monk_graph::serve`). Another transport must not change its public API.

## Why these technologies

| Choice | Reason | ADR |
|---|---|---|
| Markdown files | Portable, future-proof, Obsidian-compatible, diffable in git | [0001](adr/0001-markdown-is-the-source-of-truth.md) |
| Relate for the harness graph | Embedded, no server, openCypher, transactions, full-text and vector indexes, `push` into Neo4j | [0002](adr/0002-relate-as-the-harness-graph.md) |
| Neo4j for long-term memory (superseded in part by 0029) | Mature server, Bolt ecosystem, browser and Bloom tooling, scales past one vault | [0003](adr/0003-neo4j-for-long-term-memory.md) |
| Long-term memory in a local Relate store; Neo4j only as a backup over TLS | No server to run for memory; one engine for every graph; Neo4j's tools still work on the backup | [0029](adr/0029-relate-first-memory-neo4j-backup.md) |
| A research model from types and link properties | Sources, claims, evidence, data and concepts become queryable without leaving Obsidian's format | [0030](adr/0030-research-knowledge-model.md) |
| Claude over the Messages API, our own loop | Rust has no official SDK; writes need human approval; the vault stays local | [0004](adr/0004-agent-on-the-messages-api.md) |
| Reviewed, hash-checked patches for every write | The notes are the user's; editors and sync clients write them too | [0005](adr/0005-vault-edits-are-reviewed-patches.md) |
| Types in `.monk/types/`, value types in `.obsidian/types.json` | AnyType-style types without changing how Obsidian sees the vault | [0006](adr/0006-types-and-property-types.md) |
| Obsidian `.base` for database views, evaluated in Rust | Same files in both apps; Bases expressions map poorly to Cypher | [0007](adr/0007-base-files-for-database-views.md) |
| Content-addressed snapshots for history | Undo without needing git or touching the user's repository | [0008](adr/0008-history-snapshots.md) |
| Dioxus desktop app with a Rust block editor | One language and test suite; the page loads nothing | [0009](adr/0009-dioxus-desktop-app.md) |
| Git and file-sync tools for sync, no Monk server | Tools people already trust; a pull is a reviewed edit like any other | [0010](adr/0010-sync-with-git-and-file-sync-tools.md) |
| A local Model2Vec model for embeddings, fetched only on request | Semantic search without a network call per note; pinned digests | [0012](adr/0012-embedding-provider.md) |
| Working memory in the harness graph, logged to `.monk/agent/` | One store to query across notes and memory; the logs rebuild it | [0013](adr/0013-working-memory-storage.md) |
| `relate serve` for long-running writers | Saves sync in half the time; commands run beside the app without `conflict` | [0014](adr/0014-relate-transport.md) |
| Packages (`.deb`, `.dmg`, Windows installer) that bundle `relate` | One install gives a working app, graph included; a `relate` on `PATH` still wins | [0017](adr/0017-distribution-and-the-relate-dependency.md) |
| The agent on a local Anthropic-compatible server (LM Studio, Ollama), keys in the OS keychain | Offline answers with notes kept on the machine, without OpenAI-format shims; no secret in the synced vault | [0021](adr/0021-agent-providers-and-keychain.md) |
| The app starts, watches and stops the user's SGLang install (Linux GPU) | A fast open-model server without bundling Python or CUDA; no orphaned GPU processes | [0022](adr/0022-managed-sglang-server.md) |
| The agent can run as Claude Code (`claude -p`) under its own sign-in, with no tools but Monk's MCP server (`monk-app --mcp`) | Use a Claude subscription with no key, without Monk reading credentials or Claude Code writing the vault | [0028](adr/0028-claude-code-provider.md) |
| Source mode on a Rust editor engine (rope, cursors, undo, tree-sitter) | Undo and Vim that survive a redraw; colours and several cursors from Rust, tested without a GUI | [0023](adr/0023-rust-editor-engine.md) |
| Obsidian themes through their variables only; app-wide appearance | Most of a theme's look without running its rules against a different DOM; nothing a theme says can load | [0025](adr/0025-obsidian-themes-and-appearance.md) |
| Any folder as a project, state kept outside it; trust before language servers | A repository stays clean; opening a folder runs nothing | [0026](adr/0026-projects.md) |
| tree-sitter colours, LSP servers, Open VSX extensions used declaratively | Zed-style editing in Rust; the Marketplace's terms rule it out; no extension host | [0027](adr/0027-code-intelligence.md) |
| "Monk" by AMOCA Inc.: proprietary, bundle and keychain id `com.amoca.monk` | One source of the product's identity; saved keys move without asking the user again | [0024](adr/0024-product-identity-and-license.md) |
| Rust | One fast binary, low memory, safe concurrency for a long-running app | — |
