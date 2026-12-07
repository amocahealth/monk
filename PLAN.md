# Monk plan

The roadmap, from the foundation to the "ultimate second brain". Each phase
ends with something usable. Tick items as they land. When a decision gets made
along the way, record it in `docs/adr/`.

**Where we are:** phase 1 is mostly done; `monk watch` and `monk map` landed (2026-12-07).

---

## Phase 1: Foundation: vault → harness graph *(in progress)*

Goal: any Obsidian-style vault becomes a queryable graph in one command.

- [x] Cargo workspace (`monk-core`, `monk-vault`, `monk-graph`, `monk-cli`), edition 2024
- [x] Markdown parsing: frontmatter, title, tags (frontmatter and inline), aliases
- [x] Links: `[[wikilinks]]`, `#heading`, `|alias`, `![[embeds]]`, `[text](x.md)`, links in frontmatter; code ignored
- [x] Obsidian-compatible link resolution (path → file name → alias), `Missing` targets
- [x] Relate client: JSON params, JSONL rows, typed errors, transactions, read-only handles
- [x] Harness schema: constraints and full-text index
- [x] Incremental, transactional sync (hash-skipped notes, rebuilt edges, deletes)
- [x] CLI: `init`, `index`, `links`, `search`, `stats`, `query` (read-only by default), `doctor`
- [x] Example vault; unit tests and end-to-end tests against real `relate`
- [x] Neo4j via `docker compose` (loopback only), `.env.example`
- [x] README, CLAUDE.md, docs, ADRs 0001–0004, Claude Code skills, CI workflow
- [x] `monk watch`: file watcher (`notify`) that re-indexes on save; debounced (quiet window plus max wait); ignores `.monk/` and editor noise; retries when the store is locked
- [x] `monk map`: mind map views. Offline interactive HTML (radial mind map plus force graph; re-center, depth, search, details panel), Mermaid `mindmap` and JSON; neighbourhood or whole vault, optional tag nodes
- [ ] Map filters: `--tag`, `--folder`, and a saved-query scope for `monk map`
- [ ] Rename detection: same hash with a new path → keep identity, offer to rewrite links (`watch` currently reports a rename as added + removed)
- [ ] Block references (`[[Note#^id]]`, `^id` anchors) as `Block` nodes
- [ ] Attachment nodes for `![[image.png]]`
- [ ] Incremental edge rebuild (only notes whose resolution can change), for vaults over 10k notes
- [ ] Benchmark on a 10k-note synthetic vault; target: full index under 5 s, no-op re-index under 1 s

**Exit criteria:** index a real 1k+-note Obsidian vault without errors, and
`monk links`/`search` answers match what Obsidian shows.

## Phase 2: Long-term memory: Neo4j

Goal: curated knowledge survives across vaults and years.

- [ ] `monk-memory` crate: Neo4j env loading, health check, promotion, recall
- [ ] Provenance on promoted nodes: `vault`, `source_id`, `promoted_at`, `updated_at`
- [ ] `monk promote <scope>`: `relate push --dry-run` report → confirm → push (`--merge-key`, `--updated-at`)
- [ ] Promotion scopes: tag (`#evergreen`), folder, explicit ids, saved queries in config
- [ ] Archive instead of delete: mark long-term nodes whose source note is gone
- [ ] `monk recall <cypher>`: read-only queries against Neo4j
- [ ] Cross-vault entity merge on `Entity.key`
- [ ] Docs: promotion cookbook, Neo4j Browser and Bloom tips

**Exit criteria:** two vaults promote into one Neo4j, and a query finds
connections that span them, each traceable to its source notes.

## Phase 3: The agent

Goal: talk to your second brain; it reads freely and writes only with your
approval.

- [ ] `monk-agent` crate: Messages API client over `reqwest`, SSE streaming, typed errors, retries
- [ ] Request shape per [docs/agent.md](docs/agent.md): `claude-opus-5-5`, adaptive thinking, effort, strict tools, refusal fallback, prompt caching
- [ ] Credentials: `ANTHROPIC_API_KEY` → `ANTHROPIC_AUTH_TOKEN` → `ant auth print-credentials`
- [ ] Read tools: `search_notes`, `read_note`, `note_links`, `graph_query` (read-only, timeout, row cap)
- [ ] Write tools behind approval: `propose_edit` (unified diff), `create_note`, `remember`
- [ ] Approval UX in the terminal: diff view, approve / edit / reject with a reason
- [ ] `monk ask` (one-shot) and `monk chat` (session); transcripts saved as `Session` nodes
- [ ] Working memory: `Entity`, `Observation`, `MENTIONS`, provenance edges
- [ ] Semantic search: `Chunk` nodes with embeddings plus a Relate vector index (embedding provider: decide in an ADR)
- [ ] Link suggestions: `SUGGESTED_LINK` edges you review in bulk
- [ ] `monk mcp`: MCP server exposing the tools to other agents (Claude Code included)
- [ ] Evals: a fixed question set over the example vault, scored before prompt or model changes

**Exit criteria:** "What did I decide about X, and where?" is answered
correctly with citations, and no file is ever changed without an approval
record.

## Phase 4: The app

Goal: a desktop experience competitive with Obsidian and AnyType.

- [ ] Tauri shell; the long-running core owns the Relate writer (move to the embedded or Bolt transport, per ADR 0002)
- [ ] Editor with live preview, `[[` autocomplete from the graph, backlinks pane
- [ ] Graph view driven by Cypher (filters are queries, not just a picture); reuse `monk-view`'s mind-map and graph layouts, fed live instead of from a file
- [ ] Agent side panel with a streaming answer, citations and a diff-approval queue
- [ ] Typed notes (AnyType-style): frontmatter `type:` plus per-type templates and property schemas
- [ ] Daily notes, templates, quick capture (global hotkey)

## Later / ideas

- Git-backed sync and history (the vault is already plain files)
- Mobile capture (share sheet → inbox folder)
- Import: Notion, AnyType export, Roam/Logseq JSON
- Spaced repetition from `#flashcard` blocks
- Scheduled digests ("what changed this week"), maybe on Managed Agents (needs its own ADR)
- Plugin API (WASM) for custom tools and views

---

## Open questions

| Question | Options | Decide by |
|---|---|---|
| Embedding provider for semantic search | Local model (fastembed/ONNX) vs an API | Start of phase 3 |
| Relate transport for long-running processes | C ABI (`librelate_ffi`) vs `relate serve --bolt` + a Bolt client vs an official Rust crate | Start of phase 4 |
| Working-memory storage | Same store under separate labels (current) vs a separate Relate store in Markdown format | Phase 3 |
| What gets promoted by default | Nothing (current) vs agent-suggested evergreen candidates | End of phase 2 |

## Risks

| Risk | Mitigation |
|---|---|
| Relate CLI behaviour changes between versions | `relate --version` in `doctor`; the end-to-end tests pin behaviour; all access sits behind `monk_graph::Relate` |
| One-writer limit causes "store locked" errors | Read-only handles for every reader; a long-running core owns writes |
| Agent writes something unwanted | Approval on every file write; diffs; vault under git recommended |
| Prompt injection from note contents | Notes are treated as data; write tools stay behind approval |
| Note bodies leaving the machine | The agent sends only the excerpts it reads; Neo4j stays local; bodies are not promoted by default |
