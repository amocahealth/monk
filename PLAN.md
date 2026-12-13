# Monk plan

The roadmap, from the foundation to the "ultimate second brain". Each phase
ends with something usable. Tick items as they land. When a decision gets made
along the way, record it in `docs/adr/`.

**Where we are (2026-12-12):** phases 1.5, 2, 3 and 4 are built. Phase 1
has one open item (the tie-break between notes that share a file name).
Phase 4's exit check, a week of daily use, needs a person; phase 3's
citation check and live eval scores wait on an API key. Phase 2.5 is
built (the memory store, promote and its suggestions, recall, backup and
restore, the keychain, scheduled backups, the app's Memory page), and
checked against a local Neo4j 2026.10; a remote backup over TLS has not
been tried yet. Phase 4.6 has projects,
language servers and the engine-drawn code view; extensions are next.
Phase 4.7 (2026-12-13) adds terminals for several AI agents at once and
GitHub with the GitHub CLI's accounts, one per folder; its in-app checks
are still to be done by hand. Phase
5's first half landed (built-in git with reviewed pulls, conflict copies,
`monk publish`, `monk export`). Phase 7's first slice landed (ADR 0030): the
research pack, citations, BibTeX and Zotero import, lookups, claims and
evidence, bridges. The feature-by-feature map is
[docs/parity.md](docs/parity.md).

**Direction (2026-12-12):** Monk runs on local Relate as far as it can go:
long-term memory moved from Neo4j into a Relate store shared by the
user's vaults, and Neo4j became an optional, remote backup over TLS (phase
2.5, [ADR 0029](docs/adr/0029-relate-first-memory-neo4j-backup.md)). Monk is
aimed at researchers next: a second brain that links sources, claims,
evidence, data and concepts across projects and fields (phase 7,
[ADR 0030](docs/adr/0030-research-knowledge-model.md), accepted).

**Execution plan (2026-12-08):** every open item below is scheduled in
[plans/261208-0336-complete-roadmap](plans/261208-0336-complete-roadmap/plan.md)
(19 work packages, ADRs 0011–0016 first where a decision is open). Partly
built items say what exists in *(partial: …)*. Work found since then has
four follow-on plans (2026-12-09), listed in that plan's "Follow-on plans"
section; they reserve ADRs 0017–0020.

**Next plans (2026-12-12):** the open items of phases 2.5, 4.5, 4.6 and 7,
and the app gaps found by a docs-against-code audit, are scheduled in four
more plans:
[research remainder](plans/261212-research-remainder/plan.md) (phase 7),
[memory in the app](plans/261212-memory-in-the-app/plan.md) (phase 2.5),
[code editor remainder](plans/261212-code-editor-remainder/plan.md)
(phases 4.5 and 4.6) and
[app wiring and fixes](plans/261212-app-wiring-and-fixes/plan.md).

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
- [x] Map filters: `--tag`, `--folder`, and a saved-query scope for `monk map`
- [x] Rename detection: same hash with a new path keeps the node (`former_ids`); `index`/`watch` report it; old names still find the note; `monk fix-links [--apply]` rewrites links that use an old name (reviewed, hash-checked patches, ADR 0005)
- [x] Rename detection for a note edited and moved in one step (similarity match rather than an exact hash)
- [x] `monk fix-links`: Markdown links whose new path contains a space (write `%20` or `<...>`, and teach the parser to read them)
- [x] Incremental edge rebuild (only notes whose resolution can change), for vaults over 10k notes
- [ ] Ambiguous link names (two notes with the same file name): Monk picks the shortest path, then the first alphabetically; check Obsidian's tie-break (it may prefer the linking note's folder) and match it
- [x] Benchmark on a 10k-note synthetic vault; target: full index under 5 s, no-op re-index under 1 s (4.33 s and 0.57 s, [development.md](docs/development.md#benchmark))

VFS-native vault ([ADR 0034](docs/adr/0034-vfs-native-vault.md), [vfs.md](docs/vfs.md)): files stay the source of truth, the graph follows every change and takes writes:
- [x] Headings in the graph: `(:Note)-[:HAS_HEADING]->(:Heading {id, text, level, line})-[:PARENT]->(:Heading)`, `REFERS_TO` from a heading or block link to the `Heading` or `Block`, `LINKS_TO.line` and `.section`; heading nodes kept by id across syncs, so links to a section survive edits elsewhere; `INDEX_VERSION` 8 *(the incremental equivalence test now compares four graphs: incremental, full, live with a kept state, and the live projector; 4 seeds × 25 random steps with headings and block links)*
- [x] The live projector: `monk watch` and the app keep the vault parsed (`LiveVault`, `Vault::reload_paths`) and sync only the files a watcher batch names, with the graph's state kept in memory and a `Meta.stamp` to notice other writers *(10k notes: 111 ms per edit through `relate serve`, target 300 ms met; 965 ms by process; the app's batch path tested in `monk-app`)*
- [x] Cypher write-back: `monk query --write [--apply] [--param]` runs the write in a transaction that is always rolled back (`Relate::dry_run`, process and serve), reads the change, and maps it through a closed round-trip table to reviewed file edits; everything else is refused with the reason, and nothing is written *(9 tests, one per table row and per refusal, by process and through `relate serve`; end to end on a copy of `examples/vault`: a rename with 3 backlink rewrites applied and re-indexed, a refused `SET n.word_count` left every file as it was. The dry run costs 5.3–5.5 s on 10k notes)*
- [x] Refactoring as engine rules (`monk-vault/src/refactor.rs`): rename a note or a heading with every link rewritten (`[[N#Old]]`, `[t](N.md#Old)`, `[[#Old]]`), shared by the CLI, the agent and the write-back
- [x] A rename made outside Monk queues a "fix links" proposal (`[vfs] on_rename = "propose"`, the default; `"off"` only says so); a stale queued proposal says why when reviewed
- [x] The agent and `monk mcp`: `note_outline`, `read_section`, `rename_note`, `rename_heading`, `fix_links`, `graph_write`, all writes as reviewed proposals (`Proposal::Plan`) *(3 tool-level tests with real `relate`; 2 eval cases for section reads, not yet run live: no credentials here)*
- [x] The app: rename a note or heading with the refactor preview, backlinks grouped by heading, the "fix links" prompt for external renames. Logic in `monk-app/src/refactor.rs` (a reviewed `Plan`: the move plus every rewritten note as diffs); palette *Rename or move this note* and *Fix links to notes renamed outside Monk*, a Rename button per Outline heading, Backlinks grouped by section with missing headings marked. Checked: `monk-app` test `renames_are_reviewed_plans_that_keep_links_true` (apply, then every link resolves), `dioxus-ssr` tests for the dialog, the Outline button and the grouped Backlinks. Not checked: clicking through it in the running app; a file-tree rename entry point (the palette is the way in for now)
- [ ] Full index under 5 s again now that headings are projected (6.1 s by process, 7.4 s through `relate serve` on a loaded machine, 2026-12-12)

**Exit criteria:** index a real 1k+-note Obsidian vault without errors, and
`monk links`/`search` answers match what Obsidian shows.

*Checked 2026-12-08 on the public Obsidian Help vault (6,566 notes in 30
languages): indexed without errors in 3.4 s (no-op re-index 0.9 s). Fixing
partial-path links, table-escaped `\|` and `mailto:` links took missing links
from 1,398 to 574; every remaining one is a note that does not exist. The one
known difference is the tie-break between notes that share a file name (open
item above).*

## Phase 1.5: Knowledge model (Obsidian and AnyType parity, headless)

Goal: everything that structures knowledge in Obsidian and AnyType works from
the CLI on plain files, before any UI. Formats stay Obsidian-compatible. See
[docs/parity.md](docs/parity.md) for the full map.

**Decisions first (done 2026-12-08):** [ADR 0006](docs/adr/0006-types-and-property-types.md)
(types and property types), [ADR 0007](docs/adr/0007-base-files-for-database-views.md)
(`.base` views, evaluated in Rust rather than compiled to Cypher),
[ADR 0008](docs/adr/0008-history-snapshots.md) (history store).

Writing to the vault:
- [x] `monk_vault::edit` can create, move and trash files (create-if-absent, move with link fixes, delete into `.trash/`), all as reviewed patches (`FileOp`, `Vault::apply_op`)
- [x] `monk mv <note> <path>`: move or rename and fix every link in one reviewed step (links keep reaching the note they reach today, including other notes a move would shadow)
- [x] `monk rm`, `monk trash list|restore`; deletes go to `.trash/` like Obsidian, origin logged in `.monk/trash.jsonl`
- [x] History: snapshots in `.monk/history/` (by `watch` and before every patch, move and trash); `monk history <note>`, `monk restore <note> <version>`; retention in `[history]`
- [x] `monk mv` for attachments and folders: attachment links (`![[image.png]]`, `![](img/a.png)`) resolve and are kept like note links; a folder moves as one batch and is removed once empty (plain paths in properties, canvases and `.base` filters are not rewritten, as in Obsidian)
- [x] History for app saves (`Vault::write_text`), throttled like Obsidian's file recovery (`[history] save_interval_secs`; versions written by other programs are always kept)
- [x] `monk restore` and patch previews: show a real line diff when lines are added or removed (unified hunks via `similar`, `monk_vault::diff`)

Properties and types:
- [x] Typed properties: text, number, checkbox, date, datetime, list, link; types read from `.obsidian/types.json`; typed values in the graph (`p_<name>`); link-valued properties as `LINKS_TO {via, order}`
- [x] Types: `type:` frontmatter → `(:Type)`; definitions in `.monk/types/*.toml` (properties, template, folder, icon); `monk types`
- [x] `monk new <type> "<title>"`: create from the type's template in its folder (adds missing property types to `.obsidian/types.json`)
- [x] `monk check`: notes whose properties do not match their type
- [x] Collections: `Collection` notes with ordered `items:` links

Databases:
- [x] `.base` files parsed (filters, formulas, summaries, sort, group, views) and evaluated over the scan (ADR 0007), with `this`, list functions and Obsidian's built-in summaries
- [x] `monk base <file> [--view NAME] [--block N] [-f table|json|csv]`
- [x] ` ```base ` blocks inside notes indexed as embedded views (`Note.base_blocks`, evaluated with `this` = the note)
- [x] Monk view kinds `kanban` and `calendar` (ADR 0007's names) evaluated headless: groups in `groupOrder` and rows by day (drawn in phase 4)

Capture and periodic notes:
- [x] Templates folder and variables (`{{title}}`, `{{date:FMT}}`, `{{time}}`, `{{type}}`, prompts, weekday placeholders) in `monk_vault::template`
- [x] Daily notes (`monk today`, `monk daily <date>`) using `.obsidian/daily-notes.json` (and the Periodic Notes plugin) if present; weekly and monthly notes (`monk week`, `monk month`)
- [x] `Date` nodes: daily notes, date properties and date links meet on one node; `monk day <date>`
- [x] Tasks: `- [ ]` items as `Task` nodes (status, due via `📅 YYYY-MM-DD` or `due::`), `monk tasks [query]`, `monk done <task>` as a patch
- [x] `monk new --zettel` (timestamped unique notes, `.obsidian/zk-prefixer.json`)

Links and content:
- [x] Block references (`[[Note#^id]]`, `^id` anchors) as `Block` nodes
- [x] Attachments as `File` nodes (images, PDF, audio, video), attachments-folder setting, orphan report (`monk attachments --orphans`)
- [x] Callouts, footnotes, highlights; `%%comments%%` hide the links inside them
- [x] Unlinked mentions: `monk mentions <note>`, with link patches on request
- [x] `monk merge <a> <b>` and `monk extract <note> <heading>` (note composer), links rewritten
- [x] `monk outline <note>`, `monk random`

Search:
- [x] Obsidian search operators (`tag:`, `path:`, `file:`, `line:`, `block:`, `section:`, `task:`, `[prop:value]`, `/regex/`, `-`, `OR`, `match-case:`), evaluated over the notes' text (`monk search`, the app's search)

Canvas, import, export:
- [x] JSON Canvas (`.canvas`): cards, file nodes, groups and edges into the graph; render to offline HTML (`monk canvas`)
- [x] Import: AnyType Markdown export (types and relations → types and properties), Notion export, Logseq (`monk import`)
- [x] Export: Markdown bundle with attachments, JSON (`monk export --bundle/--json`)

**Exit criteria:** the example vault grows typed notes (Book, Person, Task),
a reading-list `.base` that gives the same rows in Monk and in Obsidian,
daily notes and tasks; every command that writes shows its patch first.
*Checked 2026-12-08: 5 Book, 1 Person, 1 Task and 1 Collection note, `Reading.base`,
daily notes and tasks are in `examples/vault`; every command that changes or
replaces a vault file previews and writes only with `--apply`. `capture` and
`today`/`daily`/`week`/`month` create new notes without a preview, by design:
they never change an existing file.*

## Phase 2: Long-term memory: Neo4j

Goal: curated knowledge survives across vaults and years.

- [x] `monk-memory` crate: Neo4j env loading, health check, promotion, recall
- [x] Provenance on promoted nodes: `vault`, `source_id`, `promoted_at`, `updated_at`
- [x] `monk promote <scope>`: `relate push --dry-run` report, then `--apply` pushes (merge keys from constraints, `--updated-at`)
- [x] Promotion scopes: tag (`#evergreen`), folder, explicit ids, saved queries in config
- [x] Archive instead of delete: mark long-term nodes whose source note is gone
- [x] `monk recall <cypher>`: read-only queries against Neo4j
- [x] Cross-vault entity merge on `Entity.key`
- [x] Docs: promotion cookbook, Neo4j Browser and Bloom tips

**Exit criteria:** two vaults promote into one Neo4j, and a query finds
connections that span them, each traceable to its source notes.

Met 2026-12-08: `crates/monk-memory/tests/memory.rs` (two vaults, one
entity, archive and restore) against `neo4j:2026.10-community`, and the same
by hand with two copies of `examples/vault` through `monk promote`/`recall`.

*2026-12-12: long-term memory moved into a local Relate store, with Neo4j as
an optional backup (phase 2.5, ADR 0029); the same exit check now runs
against the memory store in every `cargo test`.*

## Phase 2.5: Relate-first memory, Neo4j as backup *(in progress)*

Goal: long-term memory needs no server; Neo4j is only a copy, usually on
another machine. **Decided:** [ADR 0029](docs/adr/0029-relate-first-memory-neo4j-backup.md).

- [x] The memory store: a Relate store in the user's data folder (`[memory] store`, default `<data dir>/memory/graph`), shared by every vault, with the merge-key constraints and a full-text index (`monk_memory::MemoryStore`); `data_dir()` moved to `monk_core::paths`
- [x] `monk promote` writes it in one transaction (newer wins, notes replaced whole, entities and tags only gain properties, stale links removed, gone notes archived); a dry run says what would change; writes retried on `conflict`
- [x] `monk recall`, the agent's `recall` tool and `monk mcp` read it read-only; `monk recall --neo4j` asks the backup
- [x] `monk memory backup [--apply]`: `relate push` into Neo4j, stale relationships removed there, the time recorded; TLS required off this machine (`[memory] allow_remote`, now on by default, keeps it local when off)
- [x] `monk memory restore --from-neo4j [--apply]`: `relate pull` into a new store beside the current one, checked by the constraints, swapped in only on `--apply` (the old store kept); also the move from a pre-0029 local Neo4j
- [x] `monk memory snapshot` (`relate clone` into one `.rl` file), `monk memory path`, `monk memory status` with the last backup
- [x] `monk doctor`: the memory store (where, how many notes from how many vaults) and the backup (transport, credentials, last run)
- [x] Docs: memory, storage tiers, data model, architecture, configuration, CLI, README, diagrams; ADR 0003 superseded in part
- [x] Backup and restore checked against a real Neo4j 2026.x (the test exists, gated on `MONK_TEST_NEO4J_ENV`). Run on 2026-12-13 against `neo4j:2026.10-community` in a scratch container on loopback: the gated test passes (and now removes the tag it leaves behind); by hand, two copies of `examples/vault` promoted (30 notes), `monk memory backup --apply`, `monk memory restore --from-neo4j --apply` into an empty data folder gave the same counts per label and relationship type and the same 30 notes and 108 relationships row for row; a scheduled backup from `monk watch` went to Neo4j. Not checked: a remote Neo4j over TLS (no TLS server at hand)
- [x] The backup password in the OS keychain (`keyring`, as for API keys) instead of the env file. The helpers moved to `monk_core::keychain` (feature `keychain`; `monk-agent` wraps them, account names unchanged); `Neo4jEnv::load` reads `NEO4J_PASSWORD` from the environment, then the env file, then the keychain account `neo4j-backup:<host>`; `monk memory login` saves it and writes only the URI and user; `monk memory status`, `monk doctor` and Settings › Memory say where it comes from. Checked: unit tests for the order with a fake keychain, the moved keychain tests. Not checked: `monk memory login` against a real OS keychain (not run here, to leave the user's keychain alone)
- [x] Long-term memory in the app: a Memory page in Settings (store, vaults, last backup, Back up now), and promote from a note's menu. `monk-app/src/memory.rs` (`memory_view`, `plan_promote`, `promote`, `is_promoted`, `memory_snapshot`, `memory_backup_now`); Settings › Memory with the `[memory]` keys; the palette's *Promote this note to long-term memory* shows the dry run (there is no note menu; the palette is the way in). Checked: `monk-app` test on a temporary store (dry run writes nothing, promote, view, backups), `dioxus-ssr` tests for the page and the dialog. Not done: a "promoted" badge on the note; not clicked through in the running app
- [x] Scheduled backups (`[memory] backup_every_hours`, run by the app and `monk watch`) and snapshot retention. `monk_memory::schedule` (`due`, `run_due`, `prune`, a lock beside the store); `keep_snapshots` after every snapshot; `monk memory restore --from-snapshot FILE`. Checked: `due` table, retention and lock unit tests, a snapshot restore round-trip in `tests/memory.rs`, by hand on a scratch data folder (three snapshots kept to two, a restore with `--apply`, `monk watch` taking one scheduled snapshot and not a second). A scheduled backup to Neo4j checked on 2026-12-13 against a scratch Neo4j 2026.10
- [x] Promoted notes keep their outline (`Note.outline`, the headings as `## Plot`), even without their body *(unit test)*
- [x] `monk promote --suggest`: candidates for promotion (most linked, oldest evergreen, agent-proposed), reviewed like link suggestions. Deterministic scores (`[memory.suggest]`: backlinks, folders, unchanged days, length, type) with reasons; `--pick 1,3 [--apply]`, `--dismiss 2` (`dismissed.json` beside the store); promoted and dismissed notes left out. Checked: unit tests, a pinned ranking on a copy of `examples/vault`, by hand (dismiss, pick dry run, pick `--apply`). Not done: the agent's one-line rationale (`--explain`, optional in the plan)

**Exit criteria:** with no Neo4j anywhere, two vaults promote into one
memory and a query finds what connects them (checked in `cargo test`); with
a remote Neo4j over TLS, a backup and a restore into an empty data folder
give back the same notes, entities and links.

## Phase 3: The agent

Goal: talk to your second brain; it reads freely and writes only with your
approval.

- [x] `monk-agent` crate: Messages API client over `reqwest`, SSE streaming, typed errors, retries
- [x] Request shape per [docs/agent.md](docs/agent.md): `claude-opus-5-5`, adaptive thinking, effort, strict tools, refusal fallback, prompt caching
- [x] Credentials: `ANTHROPIC_API_KEY` → `ANTHROPIC_AUTH_TOKEN` → `ant auth print-credentials`
- [x] Read tools: `search_notes`, `read_note`, `note_links`, `graph_query` (read-only, timeout, row cap)
- [x] Write tools behind approval: `propose_edit` (unified diff), `create_note`, `remember`
- [x] Approval UX in the terminal: diff view, approve / edit / reject with a reason
- [x] `monk ask` (one-shot) and `monk chat` (session); transcripts saved as `Session` nodes
- [x] Working memory: `Entity`, `Observation`, `MENTIONS`, provenance edges
- [x] Semantic search: `Chunk` nodes with embeddings plus a Relate vector index; a local Model2Vec model fetched once on request, or a hashed fallback (ADR 0012); `monk search --semantic` and the agent's `semantic_search`
- [x] Link suggestions: `SUGGESTED_LINK` edges you review in bulk (`monk suggest-links`, `--pick`/`--apply`, `--dismiss`)
- [x] `monk mcp`: MCP server exposing the tools to other agents (Claude Code included), MCP 2026-07-28 and the `initialize` revisions; writes wait in a queue for `monk proposals review`
- [x] Evals: a fixed question set over the example vault, scored before prompt or model changes (`monk eval`; live scores need a key)

**Exit criteria:** "What did I decide about X, and where?" is answered
correctly with citations, and no file is ever changed without an approval
record.

Status 2026-12-08: the approval half is met
(`crates/monk-agent/tests/mock.rs`, against a mock API and real Relate). The
citation half is pending credentials: `ant auth login` (or set
`ANTHROPIC_API_KEY`), then `cargo test -p monk-agent --test live -- --ignored`
or `monk ask "What did I decide about X, and where?"` in a vault. The eval
set (`monk eval` on a copy of `examples/vault`) scores the same thing over 16
questions; its harness and scorer are tested offline, live scores pending
the same credentials.

## Phase 4: The app

Goal: a desktop experience competitive with Obsidian and AnyType, on the
phase 1.5 core. **Decided:** [ADR 0009](docs/adr/0009-dioxus-desktop-app.md):
all Rust, Dioxus over the system webview, a block editor in `monk-editor`.
Editor saves keep ADR 0005's hash check and ADR 0008's history, and detect
edits made outside the app. See [docs/app.md](docs/app.md).

Shell:
- [x] Desktop shell: `monk-app` (crate `monk-desktop`), one window per vault (`.monk/app.lock`), `monk app` starts it
- [x] Strict CSP, no network, stylesheet compiled in, navigation refused; note text never parsed as HTML
- [x] The app keeps the harness graph in sync after every change
- [x] Move graph sync to a long-lived transport: the app and `monk watch` keep the store open in `relate serve` (HTTP Query API), and other commands write through it (ADR 0014)
- [x] Bundled math, Mermaid and syntax highlighting (Rust-side, no CDN)
- [x] Vault switcher (recent vaults, each in its own window), settings (reviewed as a diff of `.monk/config.toml`), onboarding (welcome screen, make any folder a vault), `monk://open` deep links (known vaults only; `.desktop` handler on Linux)

Editor:
- [x] Live preview at block grain: rendered blocks, the edited block as Markdown source; OS spell check
- [x] Block handles (drag, turn into, duplicate, move, delete); `/` slash menu with templates
- [x] `[[` and `#` autocomplete (titles, paths, aliases; tags in use)
- [x] Render callouts, highlights, footnotes, tasks (tick to toggle), code, tables, image embeds, frontmatter as properties
- [x] Property autocomplete and a typed property editor
- [x] Render math, Mermaid, highlighted code; table editor; note/heading/block/PDF/audio/video embeds; ` ```base ` blocks
- [x] Whole-note source mode; Vim mode (dropped with CodeMirror, ADR 0009)
- [x] Hover page preview

Navigation:
- [x] File explorer, quick switcher (notes and files)
- [x] Command palette, customizable hotkeys
- [x] Tabs, split panes, stacked tabs, saved workspaces
- [x] Panes: backlinks, search
- [x] Panes: outgoing links, unlinked mentions, outline, tags, bookmarks, history
- [x] Sidebar widgets: favourites, recent, pinned bases

Views:
- [x] Base table views, with a tab per view
- [x] Base views: cards/gallery, list, kanban, calendar; cell edits write frontmatter (board drags change only the group property)
- [x] Graph view driven by Cypher (filters are queries, not just a picture); reuse `monk-view`'s mind-map and graph layouts, fed live instead of from a file (positions computed in `monk_view::layout`)
- [x] Canvas editor (JSON Canvas)
- [x] PDF viewer with highlights saved to a sidecar note (typed in: the webview reports no selection)

Capture and agent:
- [x] Quick capture box in the app and `monk capture` (inbox note or daily note)
- [x] Tray icon (`[app] tray`) and global capture hotkey (`[app] capture_hotkey`); on Wayland, or without a tray, the app says so and `monk capture` on a desktop shortcut stands in
- [x] Agent side panel with a streaming answer, citations and a diff-approval queue
- [x] Light/dark theme from the system
- [x] CSS snippets in `.monk/snippets/`

**Exit criteria:** a week of daily use of the example and a real vault with
neither Obsidian nor AnyType open, and the vault still opens cleanly in
Obsidian afterwards.

*Status 2026-12-09: every item is built; the week of daily use needs a
person and has not been recorded.*

## Phase 4.5: Distribution and app polish

Goal: install Monk without a Rust toolchain, and close the app's
"Not there yet" list ([docs/app.md](docs/app.md)). Plans:
[packaging and releases](plans/261209-0653-packaging-and-releases/plan.md),
[desktop app gaps](plans/261209-0653-desktop-app-gaps/plan.md).

- [ ] App bundles for Linux, macOS and Windows (ADR 0017: packages bundle `relate`; no AppImage) *(partial: `build/package.sh` builds the Ubuntu/Debian `.deb` (checked on amd64), and `Monk.app`/`.dmg` and a Windows installer from one cargo-packager config, not yet built on a Mac or Windows machine)*
- [ ] `monk://` registered by the bundle on every platform, and a link handed to a window that is already open *(partial: the `.deb` registers it, the `.app` and Windows installer declare it (not yet opened on a Mac or Windows machine), macOS open-URL events are routed, and a second `monk-app` hands its link to the open window)*
- [x] Arch Linux and CachyOS package from a checkout (`build/arch/build.sh`, `--cachyos` for x86-64-v3/v4) *(built and checked on CachyOS x86-64-v3; bundles `relate` only when one is found)*
- [x] Packaging per system in `build/` (ADR 0037): `arch/`, `ubuntu/`, `windows/` (native PowerShell), `macos/`, each with a `deps` and a `build` script over `build/lib/common.sh`; x86_64 and ARM64 (Snapdragon) for every system, `--cpu` tuning (`znver4`/`znver5`, `oryon-1`, `native`), Windows ARM64 bundling the x64 Relate (emulated); ARM64 rows in `release.yml` and `ci.yml` *(checked: CachyOS package rebuilt from `build/arch/build.sh --cachyos` (x86-64-v3), unpacked, `monk doctor` and `monk index` with the bundled Relate; `stage_relate` accept/refuse cases with fake binaries; `bash -n` on every script. Not yet run: the Ubuntu scripts after the arm64 change, any aarch64 build (Arch Linux ARM, Ubuntu arm64, Windows ARM64), `build.ps1`/`deps.ps1` on Windows (no PowerShell here), the new CI rows)*
- [x] Brand kit (`docs/brand/`): the symbol (a complete circle with a three-node graph inside), small-size icon, wordmark, light and dark logos, all from `generate.py`; app icons and `monk.ico` rendered from it by `packaging/icons/render.sh`; the symbol on the welcome screen *(PNG sizes and `.ico` checked by eye; SSR test for the welcome mark)*
- [ ] Release workflow: a tag builds every bundle with checksums into a draft release; macOS and Windows build on CI *(partial: `release.yml` and the macOS/Windows jobs in `ci.yml` are written, not yet run on GitHub)*
- [ ] Global capture key on Wayland through the XDG GlobalShortcuts portal
- [ ] Syntax colours in whole-note source mode *(partial: the editor engine colours Markdown with tree-sitter (ADR 0023); the view that draws its `display` chunks in source mode is next, and needs a run of the GUI)*
- [x] Editor engine (ADR 0023): rope, several cursors, grouped undo, tree-sitter Markdown in regions, display chunks, hidden-textarea input sync; checked edits; property tests over every command and CRLF/Unicode text
- [x] Source mode undo and redo on the engine (Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y), surviving the textarea being drawn again; Vim on the engine (`vim::drive`: `u` is the engine's undo, `cw` and what it typed are one step)
- [ ] Several cursors in source mode (the engine has them; waits for the engine-drawn view)
- [ ] Editor engine follow-ups: incremental parsing inside a region (`Tree::edit`), Vim on the rope instead of a copy per key, display-width columns for CJK, formatting toggles, auto-pairs, find and replace *(partial: find and replace (`find.rs`), auto-pairs (`engine/coding.rs`) and `Tree::edit` for code files landed with phase 4.6; incremental parsing in Markdown regions, Vim on the rope, CJK widths and formatting toggles are open)*
- [ ] Several vaults in one window (**decision first:** ADR 0020)
- [x] Settings as pages (General, Editor, Graph, AI, Embeddings, Git, Appearance, About), still saved as one reviewed diff *(the Git page edits `[git]`, but only `monk watch` acts on it: the app has no git yet, phase 5)*
- [x] AI settings (LM Studio-style): model server cards, address presets, **Test connection** listing the server's models (`GET /v1/models`) to pick from, effort and limits; a saved change applies to the next question without reopening the vault; the agent panel shows the model and server
- [x] Local model servers (ADR 0021): `[agent] provider = "local"` runs the agent on LM Studio or Ollama through their Anthropic-compatible `/v1/messages`, loopback only unless `allow_remote` *(tested against a mock server; not yet against a running LM Studio or Ollama)*
- [x] API keys typed in the app go to the OS keychain (`keyring`), after the environment and before `ant`; `monk doctor` shows the server and where its credentials come from
- [x] SGLang engine (ADR 0022): `[agent] provider = "sglang"` and `[sglang]`; the AI page checks the install, starts and stops the user's SGLang (Linux GPU only), shows loading, ready or why it stopped, and its log; the tool-call parser is picked from the model name; the server and its workers stop with the window; `[sglang] autostart` *(tested with a fake server that forks; not yet on a GPU)*
- [x] Claude Code as the agent (ADR 0028): `[agent] provider = "claude-code"`, and `auto` (the new default) when it is signed in; `claude -p` with no tools but Monk's MCP server (`monk-app --mcp`), writes queued and reviewed in the panel after the answer, sessions resumed; the AI page shows its sign-in and lists the other agent programs found *(tested against Claude Code 2.1 with a Claude subscription)*
- [ ] Other subscription agents (Antigravity CLI, Cursor CLI, Grok Build) as providers, once one can be run without writing files past Monk's review (ADR 0028)
- [x] Download the local embedding model from Settings, Embeddings
- [x] "Monk" by AMOCA Inc. (ADR 0024): proprietary licence, `monk_core::brand`, Settings > About, `monk --version`, `User-Agent`, a `generator` tag on published pages; bundle id `com.amoca.monk`, keychain keys moved from the old service on first read
- [x] Workspace quality: lints for docs, `pub(crate)`, lifetimes and `unwrap`; docs build with `-D warnings`; `cargo deny` (licences, advisories, bans, sources) in CI; the CLI, Vim and desktop actions split into modules
- [x] Marine look (ADR 0025): navy and cyan dark mode with a glow, a marine light mode, following the system; the old palette kept as Classic; every colour in the stylesheet from Obsidian-named variables
- [x] Obsidian themes in the app (ADR 0025): the community theme store (search, dark/light filter, screenshot, live preview, install, update, remove) and a vault's `.obsidian/themes/`, applied through their variables and `data:` fonts only; mode and accent in Settings › Appearance; app-wide `appearance.toml` *(Cyber Glow installed and used from the store in the live app)*
- [x] Notion-style zoom (Ctrl/Cmd+=, -, 0, Ctrl/Cmd+wheel; 50 to 200%, kept between runs) and layout: sidebar and right panel hide (Ctrl/Cmd+Shift+E, R) and resize, an action list with keys in the sidebar, folding folders, a top bar with the note's path
- [ ] Replace `chrono` (unmaintained, RUSTSEC-2026-0543) with `jiff`; `deny.toml` ignores the advisory until then
- [ ] Have counsel confirm the `LICENSE` text before the first release under it

## Phase 4.6: The code editor *(in progress)*

Goal: Zed-style code editing in the app, any folder as a project, language
servers, and VS Code extensions from Open VSX used natively
([ADR 0026](docs/adr/0026-projects.md), [ADR 0027](docs/adr/0027-code-intelligence.md),
[docs/code-editor.md](docs/code-editor.md)).

- [x] Languages (`monk-editor/src/lang.rs`): 13 tree-sitter grammars compiled in, coloured by their own highlights queries; comments, brackets, indent per language
- [x] Code syntax on the engine: incremental parsing (`Tree::edit`), colours for a range, chunks cached by text and colours *(property test: an edited tree equals a fresh parse for valid code)*
- [x] Code editing: auto-indent, closing pairs and type-over, comment toggle, indent by the language's unit, grow and shrink the selection along the tree, matching bracket, go to line; every command on every cursor
- [x] Find and replace in a file: case, whole word, regex with `$1` groups; a cursor on every match; replace all as one undo step
- [x] The engine-drawn code view: gutter, several carets and selections, only the lines in view drawn, input through the hidden textarea (`InputSync`: input methods, copy, cut, paste), clicks and drags mapped by the page's text positions *(checked in the app: typing, undo, Ctrl+D on three matches, find)*
- [x] Code files open and save through `monk-vault` (`TEXT_EXTS`, `TEXT_NAMES`; 5 MB, UTF-8), hash-checked with history, reloaded on outside changes
- [ ] Whole-note source mode on the code view (colours and several cursors in notes; needs Vim on `CodeEditor`)
- [x] Projects (ADR 0026): any folder opens (welcome screen, switcher, `monk-app FOLDER`), nothing written into it (layout, history, trash and lock in the data folder), `.gitignore`-aware file list and watcher, folders start closed, quick open over every file, search across files with reviewed replace (hash-checked, history first), the trust list (`trust.toml`), vault-only panes and commands left out *(checked in the app on a copy of this repository: `target/` hidden, a result opened at its match, a replace in two files reviewed and written, the folder left clean)*
- [x] Workspace trust prompt: asked the first time a language server would start in a folder; restricted folders start none
- [x] Language servers (`monk-lsp`): diagnostics (squiggles, gutter, Problems pane, F8), completion with snippets and resolve, hover, go to definition and Ctrl+click, references, rename and code actions as reviewed file changes, formatting, progress, crash restart with back-off, Settings › Code (`code.toml`, trusted folders, logs) *(tested against a fake server in `monk-lsp`, `monk-app` and the desktop UI, and against the real rust-analyzer: diagnostics, hover, stop)*
- [ ] Language servers, more: signature help, inlay hints, document symbols in the Outline, workspace symbols (Ctrl+T), type definition and implementation, format on save *(the client already announces signature help, symbols, type definition, implementation, range formatting and prepareRename to servers, `monk-lsp/src/client.rs`, but never requests them)*
- [ ] Extensions from Open VSX: search, install with sha256 check, pre-release switch, update, remove; language servers by recipe (rust-analyzer first), language settings, snippets, colour themes
- [ ] TextMate grammars from extensions (needs a TextMate engine)

## Phase 4.7: Terminals and GitHub *(in progress)*

Goal: VS Code-style terminals in the app, to run several AI agents at once,
and GitHub with the accounts the GitHub CLI already has, one per folder
([ADR 0035](docs/adr/0035-terminals.md), [ADR 0036](docs/adr/0036-github-through-gh.md),
[docs/terminal.md](docs/terminal.md), [docs/github.md](docs/github.md)).

- [x] GitHub accounts (`monk-github`): `gh auth status --json hosts`, one account's token from `gh auth token` held in a zeroizing `Secret`, never in arguments; per-folder bindings in `<data dir>/github.toml` (nearest folder wins, a binding gh cannot honour is an error); `monk github accounts|use [--clear] [--gh-default] [--identity]` *(tested with a fake gh that logs its arguments; checked by hand against the real gh 2.107 on this machine: accounts listed, binding shown, unknown login refused)*
- [x] git as the folder's account: a one-host credential helper reading `MONK_GIT_TOKEN` (`-c` for Monk's git, `GIT_CONFIG_*` for gh and terminals); `monk git push|pull|sync` and `monk watch`'s auto-push use it *(tested with the real `git credential fill`: the token for its host only, never an argument; checked against github.com with `git push --dry-run` on this repository: the helper signs in, and without it git cannot; nothing was pushed. A real push to a scratch repository not yet done)*
- [x] The account chip and switcher in the app: Use here, Make gh's default, Commit as this account, Add account… (`gh auth login --web` in a terminal, accounts read again when it ends) *(dioxus-ssr test of the switcher; not yet clicked through in the running app)*
- [x] Terminal core (`monk-term`): `alacritty_terminal`'s tty and event loop (not `portable-pty`), snapshots of styled runs, keys (application cursor, modifiers, bracketed paste), SGR mouse, selection, links, OSC 52 copy, colour queries answered from the palette *(18 unit tests; PTY tests on Unix: exit codes, environment, `stty size` after resize, OSC 11, a 20 MB flood with snapshots under 250 ms)*
- [x] The panel: resizable, maximize, hide; list with state dots, rename, close; view drawn as rows of spans with theme ANSI colours; hidden textarea for keys, paste and input methods; Ctrl/Cmd+` and Ctrl/Cmd+Shift+T *(dioxus-ssr tests of the panel, the list's marks and the colour classes; not yet checked in the running app: drawing, cell measurement, focus, three terminals at once, Vietnamese Telex)*
- [x] Agents: profiles (shell, Claude Code reviewed/full, monk chat, Codex, Gemini CLI, Aider, OpenCode; the user's own in `terminal.toml`), the reviewed profile sharing `reviewed_args` with the chat provider, attention marks (bell, exit, quiet after output), terminals moved to editor tabs, the list kept in `workspace.json` and restored as ended *(unit-tested in `monk-app`; not yet run with a real agent in the app)*
- [x] Worktree agents in projects: `git worktree add` on `monk/<name>` under `<data dir>/worktrees/`, **Remove** after the agent ends *(`monk-git` worktree test against real git; the app's buttons not yet clicked)*
- [x] GitHub work: repositories, clone (SSH when gh uses SSH; the clone inherits the folder's binding), publish (git init, first commit, `gh repo create` without `--push`, Monk pushes), open PRs and issues with checks, cached in `.monk/cache/github/`, PR checkout in projects only, import as a reviewed note that updates on re-import; `monk github repos|clone|publish|prs|issues|import`; the right panel's GitHub pane *(fake-gh tests; publish tested end to end with real git into a local bare repository; import tested through `apply_plan` and a renamed note; checked against github.com: this repository's PRs and issues listed, PR 13 previewed as a note in a copy of the example vault, a clone through Monk's helper. Not yet: a real publish, a PR checkout, the pane in the running app)*
- [ ] OSC 9 / OSC 777 notifications (alacritty's parser does not report them)
- [ ] Splits inside the panel; ligatures, sixel and kitty images
- [ ] Terminal profiles from a trusted vault or project
- [ ] Push, pull and sync in the app, with the folder's account

## Phase 5: Sync, collaboration, publishing *(in progress)*

Goal: several devices and people, still with no server we run. **Decided:**
[ADR 0010](docs/adr/0010-sync-with-git-and-file-sync-tools.md): git and
file-sync tools first; pulls are written as reviewed edits; P2P waits for its
own ADR.

- [x] Built-in git (`monk-git`, opt-in with `monk git init`): `commit`, auto-commit in `monk watch` (`[git] auto_commit_minutes`, `auto_push`), history view (`monk git log [NOTE]`, `monk git restore`), `pull`/`push`/`sync`; pulls planned with `git merge-tree` and written through `FileOp::Put`/`Trash`, never by git
- [x] File-sync friendliness (Syncthing, Dropbox, Nextcloud, Obsidian): detect conflict copies; `monk conflicts resolve --keep original|copy|both` resolves them by patch; a git pull's text conflicts become conflict copies too
- [ ] Peer-to-peer device sync with end-to-end encryption (CRDT for concurrent edits). **Decision first:** ADR 0015 (Loro or Automerge over iroh)
- [ ] Shared vaults: invites, viewer/editor roles (after P2P; until then, a shared git remote whose host enforces access)
- [x] `monk publish`: static site (pages, backlinks, graph, client-side search) from `publish: true` notes, no CDN, CSP-locked; unpublished links show as text, `%%comments%%` dropped; you host it
- [x] Export to static HTML and print to PDF (`monk export <note> [--pdf]`, a self-contained page; PDF via a local headless Chromium)
- [ ] Git in the app: status, a sync button with the pull preview, auto-commit while the app runs, print a note
- [ ] `monk publish`: `![[Note]]` transclusion, tag pages, rendered math and Mermaid (with phase 4's bundled renderers), `[publish]` include/exclude folders
- [x] Pull previews and `--keep both` previews: show a real line diff (same fix as the phase 1.5 history item)
- [ ] Git LFS and large attachments: skip or warn when a pull brings files over a size limit

## Phase 6: Ecosystem and platforms

**Decisions first:** ADR 0011 (plugin runtime), ADR 0016 (encryption at rest).

- [ ] WASM plugin API (wasmtime), capability-scoped: read notes, propose patches, add commands and views; no network unless granted
- [ ] Local HTTP API on loopback with a token (beside `monk mcp`)
- [ ] Web clipper browser extension → local API → `Bookmark` notes
- [ ] Mobile app (Dioxus mobile, ADR 0009): capture, read, edit
- [ ] Canvas drawing cards (Excalidraw-like); slides from a note; audio recorder
- [ ] Import from Roam and Evernote
- [ ] Optional encryption at rest (ADR: weigh against plain files)
- [ ] Accessibility pass and translations

**Exit criteria:** a sample WASM plugin adds a command in the CLI and the app
and can only propose patches; the web clipper saves a page as a `Bookmark`
note through the loopback API; a Roam and an Evernote export import with links
intact; and the mobile app captures, reads and edits a note in a synced vault
(on a device or emulator).

## Phase 7: The scientist's second brain *(in progress)*

Goal: a researcher's notes become a graph of sources, claims, evidence,
questions, experiments, data and concepts that links across projects,
fields and vaults, while the vault stays plain Obsidian Markdown.
**Decided:** [ADR 0030](docs/adr/0030-research-knowledge-model.md)
(accepted 2026-12-12): a research type pack, typed relations from link-valued
properties, citekeys, identifier keys, network only on request.

Literature and citations:
- [x] Research type pack (`Source`, `Author`, `Concept`, `Field`, `Question`, `Hypothesis`, `Claim`, `Evidence`, `Experiment`, `Protocol`, `Dataset`, `Result`, `Figure`): `monk types packs`, `monk types add research [--apply]` (creates only; the vault's own files and `types.json` keys win), `monk init --preset research`, templates in `<templates>/Research/`; link properties declare a `relation`, read and checked by the type loader ([research.md](docs/research.md)) *(a paper is a `Source` with `kind: paper`: types have no aliases)*
- [ ] Notes in the templates folder stay out of typed results: the graph indexes them with their `type:` (a `{{title}}` question shows as open), so queries filter `Templates/` by hand for now *(partial: the research views leave them out, `monk-research/src/corpus.rs`; the graph and Cypher do not)*
- [x] The research pack in the app: offered on the welcome screen when making a folder a vault (**For research**), and in Settings › General › Research *(UI test for Settings; the welcome checkbox not screenshotted)*
- [x] A research example vault (`examples/research-vault`: 8 sources with real DOIs, `library.bib`, two fields, questions, claims, evidence for and against, hypotheses, an experiment, protocol, dataset and result, concepts with Wikidata and MeSH ids), built with `monk types add` and `monk import bib`; `monk check` finds no problems
- [x] The research example in the app: **Or load an example › Research example** on the welcome screen and in the vault switcher copies the example (built into the binary by `monk-app/build.rs`) to `<data dir>/examples/research-vault`, makes it a vault and opens it; a copy there already opens unchanged *(unit tests: every file built in byte for byte, the copy scans, an existing copy kept, a plain folder refused; welcome screen in a `dioxus-ssr` test; a copy indexes 66 notes and `monk check` finds no problems; the button not yet clicked in a running app)*
- [x] Citations: Pandoc `[@key]` and `[see @key, p. 4]` resolve through `citekey` (`LINKS_TO {kind: 'cite'}`), unknown keys as `Missing`; `[@` autocomplete in the editor; citation chips in live preview
- [x] Import BibTeX, BibLaTeX and CSL-JSON (`monk import bib <FILE> [--apply]`, the app's Import dialog): one `Source` note per entry, authors as `Author` notes, re-import fills empty fields by citekey or identifier *(a 200-entry library is a unit test; re-importing the example's `.bib` reports 8 unchanged)*
- [x] Zotero: import a library or collection through Better BibTeX's local endpoint (on request, loopback only) *(tested with a fake endpoint; not yet run against a real Zotero)*
- [ ] Zotero annotations into the source's note, and a live sync rather than an import on request
- [x] DOI, arXiv, PubMed and ISBN lookup on request (`monk cite <ID>`, **Add by ID...**): metadata into a new `Source` note or the existing one, cached in `.monk/cache/lookup/`; OpenAlex fills a source's `cites` *(tested with canned answers; the real endpoints not yet called)*
- [x] Citation graph (what cites what, co-citation, bibliographic coupling) in the Library's Graph mode and `monk map --cites`; `.bib` export for Pandoc *(`.bib` export is in the app only, `monk-app/src/research.rs`; no CLI command yet)*
- [ ] The Library, Claims and evidence and Bridges tabs seen in the running app, light and dark (so far checked only through `dioxus-ssr` tests)
- [ ] PDF highlights become `Claim` or `Evidence` notes linked to their source and page
- [ ] Bibliographies in `monk export` and `monk publish` (CSL styles bundled, no network)

Claims and evidence:
- [x] Typed relation edges from link properties with a `relation` (`SUPPORTS`, `OPPOSES`, `ANSWERS`, `CITES`, `USES`, `PRODUCED`, `DERIVED_FROM`, `SAME_AS`, `IN_FIELD`), rebuilt by `monk index` (`INDEX_VERSION` 7) *(graph test with real `relate`, also through `relate serve`; the example vault indexes twice with every note unchanged the second time)*
- [x] Evidence balance per claim (for, against, strength) and flags (unsupported, contested, overconfident, no data) in the Claims tab and the Research pane
- [ ] The evidence balance as a `.base` formula
- [x] `monk contradictions` and the Contradictions page: notes that support and oppose the same thing, contested claims, hypotheses whose status goes against the evidence, newer evidence that undercuts a claim; dismissable
- [x] Open questions board (open, answered, dropped) and hypotheses board by `status` (drag to change it)
- [x] Claim provenance: `monk provenance <claim>` and the claim detail walk claim → evidence → result → dataset or source

Cross-domain bridges:
- [x] `Concept` and `Field` notes with `wikidata` and `mesh` ids (found on request: **Find in Wikidata and MeSH...**, `monk concepts lookup`); long-term memory keys entities by identifier, so a concept named differently in two vaults is one entity; the concept pane shows it in other vaults *(promote test; Wikidata and MeSH tested with canned answers, the real endpoints not yet called)*
- [x] `monk bridges` and the Bridges tab: concepts, claims and hypotheses that are alike (chunk vectors) but in different fields or far apart in the graph, and notes sharing an id; accepted as `same_as` or a See also link after review, or dismissed; a field map *(with the hashed model on the example vault: Synaptic downscaling ⇄ Weight decay; not yet tried with Model2Vec)*
- [ ] Analogy suggestions: pairs of claims with the same shape in different fields (agent-proposed, reviewed) *(the app's "Ask the agent..." buttons fill the agent box; no analogy tool yet)*
- [x] Long-term memory keys papers and concepts by DOI, Wikidata id and the other identifiers
- [ ] The queries that span vaults ship as saved queries

Lab notebook and data:
- [x] `Experiment`, `Protocol`, `Dataset`, `Result` templates (in the research pack, `crates/monk-vault/packs/research/templates/`)
- [ ] A daily lab-log template
- [ ] `.ipynb`, CSV and Parquet files as `File` nodes with metadata (columns, rows, notebook cells and outputs), shown in the app
- [ ] Provenance chain data → result → figure → claim; a reproducibility check: claims whose evidence has no dataset or protocol *(partial: `monk provenance` walks claim → evidence → result → dataset or source, and the `no data` flag marks evidence with nothing behind it, `monk-research/src/discourse.rs`; figures and a vault-wide check are open)*
- [ ] Versioned datasets: a dataset note records its hash, so a changed file flags the results that used it

Agent:
- [ ] Research tools: `find_evidence`, `literature_map`, `contradictions`, `open_questions`
- [x] Literature reviews drafted as reviewed proposals, every claim cited: `monk report new literature-review` / **New report** (see Data reports below) *(the request, the citation check and the proposal are tested; not yet run against the live API)*
- [ ] Related-work sections drafted into an existing note
- [ ] Research questions in `monk eval`, over a research example vault

Data reports ([ADR 0031](docs/adr/0031-data-reports.md), [reports.md](docs/reports.md)):
- [x] Chart views: `type: chart` base views and ` ```chart ` blocks (bar, stacked, line, area, pie, donut, scatter, stat, timeline; `x`, `y`/`count`, `agg`, `series`, `bins`, `sort`, `limit`, `label`, `stats`, `title`), one aggregator for base rows and read-only Cypher rows (`monk_vault::chart`, `monk_graph::chart`) *(unit tests; research-vault tests; a Cypher chart with real `relate`, also through `relate serve`, proves a write is refused)*
- [x] Monk's own SVG chart renderer (`monk_view::chart`): escaped text, `<title>`/`<desc>`, light, dark or both, passes the Mermaid SVG allowlist *(unit tests; PNGs rendered with rsvg-convert and looked at; not yet seen in the running app, light and dark)*
- [x] Charts in the app (with **Show data**), `monk chart`, `monk base -f svg`, in `monk export` (inline) and `monk publish` (files; published notes only, no Cypher) *(`dioxus-ssr` and publish tests)*
- [x] `monk import dataview` and **Convert Dataview queries**: `TABLE`/`LIST`/`FROM`/`WHERE`/`SORT`/`GROUP BY`/`LIMIT` to base blocks as a reviewed patch with history; `TASK`, `CALENDAR`, `FLATTEN`, `dataviewjs` reported *(converted rows equal hand-written bases on the example vault; applied on a copy)*
- [x] Data chat: `vault_schema` and `run_view` agent tools (also over MCP), a system-prompt rule to check numbers with `run_view` and answer with a live block *(mock-API and MCP tests; not yet run against the live API)*
- [x] Cited answers: the panel lists each answer's sources as chips and flags broken citations (`monk_vault::citations`); **Insert into note**, **Save as .base**, **Save as note** (reviewed) *(`ChatLog`, app and `dioxus-ssr` tests; a chip opens the note, not yet the heading or block)*
- [x] Reports: `create_report` (citations checked before anything is proposed, Monk's frontmatter, `DERIVED_FROM` from `sources`), kinds briefing, study guide, FAQ, timeline, data report, literature review, outlines overridable in `Templates/Reports/`; scopes folder, tag, base view, search, notes; a Monk-computed digest in every request *(tests with real `relate`: approval record and `DERIVED_FROM` edges after `monk index`; not yet run against the live API)*
- [x] `Report` as a built-in type and in the research and `reports` packs; `monk check` accepts a report without `Report.toml`
- [x] **New report** dialog, the report banner (changed sources, broken citations, **Regenerate**), `monk report new|check|list` *(`dioxus-ssr` and app tests; `check`/`list` run on a copy of the research example; the dialog not yet clicked through in a running app)*
- [x] Infographic: `monk export --infographic [--pdf]`, **Infographic** and **PDF** on the report banner (to `.monk/exports/`, opened in the system viewer) *(publish test: CSP, nothing remote, escaped text, a stat tile, one chart; a PDF printed with Brave and looked at)*
- [x] Evals: cases can require tools (`run_view`, `create_report`); three data and report cases *(scoring unit-tested; live scores need credentials)*
- [x] The infographic shown inside the app: a **Document | Infographic** switch on the report banner, from the same model as the exported page (`monk_publish::infographic`, `App::infographic`) *(publish, app and `dioxus-ssr` tests; not yet looked at in the running app, light and dark)*
- [x] A source chip opens its note at the first heading or block cited (`Cited::line`) *(citation unit tests, including a note with frontmatter; the click not yet tried in the running app)*
- [x] A report queued over MCP is dated when it was asked for, not when it was reviewed *(test: a source edited while the call waited shows as changed; it fails without the fix)*
- Not planned: a "project" scope. Projects are code folders (ADR 0026); folder, tag, base view and search cover groups of notes.

**Exit criteria:** a 200-entry BibTeX library imports as linked `Source`
notes; a claim's evidence for and against, and its path down to a dataset,
come from one query; `monk bridges` proposes at least one useful link
between two fields in a test vault; the vault still opens cleanly in
Obsidian and its citations still build with Pandoc.

## Phase 8: Missions and composable packs *(in progress)*

Goal: long jobs (a novel, a screenplay, a university course in mathematics
and quantum physics) done by many sub-agents over hours, kept consistent by
a shared memory in Relate, with domain knowledge as reusable packs.
**Decided:** [ADR 0032](docs/adr/0032-composable-relate-packs.md) and
[ADR 0033](docs/adr/0033-multi-agent-missions.md) (accepted 2026-12-12).

Packs ([packs.md](docs/packs.md)):
- [x] The key contract, the `:Pack` node, `monk pack build|check|inspect|compose` (`monk_graph::pack`); compose ordered by requirements, conflicts reported, `--prefer`, written only with `--apply`; labels, types and values all as parameters *(4 integration tests with real `relate` v1.6.0, also through `relate serve`, and 6 unit tests: order-independence, closure, idempotence, conflicts, missing and too-old requirements, unkeyed nodes, dot-commands, typed values; all 7 packs built and 6 composed by hand: 190 nodes, 393 relationships, no conflicts)*
- [x] `examples/relate/`: mission-core, story-craft, novel, screenplay, math-foundations, quantum-physics, university-program, and `queries/composed.cypher` *(every query returns rows on the composed store)*
- [ ] Lists of temporal values keep their types through a compose (copied as strings for now)

Missions ([missions.md](docs/missions.md)):
- [x] `monk-mission`: one Relate store per mission, templates `book`, `screenplay`, `curriculum` (and the vault's own), the planner and `propose_tasks`, plan checks (cycles, unknown kinds and dependencies, `max_tasks`), the tree, approval *(unit tests)*
- [x] The scheduler: ready tasks in reading order on `--parallel` threads, one served writer per mission (a second runner is refused), reviews and revisions from the template's rules, retries, the token budget, `--max-tasks`, `--until`, resuming a killed run *(3 tests with real `relate` and a mock `/v1/messages` that answers by role and task: an 11-run mission in dependency order, one revision from a major issue, the budget pause and resume, the second runner)*
- [x] Mission tools as a `ToolExtension` (memory search and query, artifacts, facts, entities, issues, decisions); roles get only their template's tools and never the vault's writes *(tested through the mock: requests carry no vault write tool)*
- [x] Context assembly within `[mission] context_chars`: mission, task, dependencies, entities and their facts, the story so far, seed nodes the brief names, related by meaning *(unit tests for budget and order; the mock test checks a chapter sees its dependency's revision, the decision, a fact and seed nodes)*
- [x] `monk mission deliver`: finished pieces as `create_note` proposals for `monk proposals review`; `monk mission pack` exports the memory as a pack *(tested: six proposals, the vault unchanged, the export passes `check`)*
- [x] `monk mission new|plan|run|status|list|show|deliver|pack|templates` *(run by hand on a copy of `examples/vault` with packs built from `examples/relate`, up to the approval gate; the planner and workers not yet run against the live API: no credentials on this machine)*
- [ ] A desktop Missions page: the plan tree with approve, live progress, pieces and issues, delivery
- [ ] Claude Code as a sub-agent provider (`auto` and `claude-code` use the Claude API for missions today)
- [x] Mission tools over `monk mcp`: `mission_list`, `mission_status`, `mission_show`, `mission_deliver` (delivery only queues proposals); approving a plan and running it stay with the user, as they spend the budget *(unit test of the extension; not tried from a live MCP client)*
- [x] Ctrl-C stops a run gracefully: the first sets the `stop` flag (no new task starts, running ones finish and are saved), a second quits at once (`signal-hook`, already in the lockfile) *(builds; not tried on a live run: no credentials here)*
- [ ] Compose Relate ontologies (`relate.yaml`) alongside packs, once Relate's ontology feature is stable

## Later / ideas

Planned in [review and digests](plans/261209-0653-review-and-digests/plan.md):

- Spaced repetition from `#flashcard` blocks (ADR 0018)
- Scheduled digests ("what changed this week"), maybe on Managed Agents (ADR 0019)
- Chat inside shared vaults (AnyType-style), if phase 5 shared vaults land
- Spaced repetition of key findings and definitions from research notes (fits ADR 0018)
- A weekly "what changed in my field" digest: new sources, claims that moved, questions answered (fits ADR 0019)
- LaTeX and Typst export with the bibliography; a manuscript view that assembles notes into a draft
- ORCID-keyed authors and an author graph (who works with whom, on what)
- Concept maps for teaching, made from a field's concepts and their relations
- Long-term memory views in the app: a cross-vault graph and an entity timeline
- Relate's vector index in the memory store, so recall can search by meaning across vaults

---

## Open questions

| Question | Options | Decide by |
|---|---|---|
| Embedding provider for semantic search | Resolved: a local Model2Vec model, fetched once on request ([ADR 0012](docs/adr/0012-embedding-provider.md)) | Done |
| Relate transport for long-running processes | Decided: `relate serve` over the HTTP Query API, owned by the app and `monk watch`; read-only stays on the process ([ADR 0014](docs/adr/0014-relate-transport.md)) | Done |
| Working-memory storage | Decided: same store under separate labels, replayed from `.monk/agent/` logs ([ADR 0013](docs/adr/0013-working-memory-storage.md)) | Done |
| What gets promoted by default | **Decided 2026-12-12: nothing.** `monk promote --suggest` lists candidates; the user picks and passes `--apply`. Promotion without review would need an ADR | Closed |
| Long-term memory storage | Decided: a local Relate store shared by vaults; Neo4j an optional backup over TLS ([ADR 0029](docs/adr/0029-relate-first-memory-neo4j-backup.md)) | Done |
| Research model and the default type pack | Decided: the research pack is offered (`monk init --preset research`, **For research** in the app, `monk types add research`), never the default ([ADR 0030](docs/adr/0030-research-knowledge-model.md)) | Done |
| User-defined relation types | Relations are a fixed list today (`SUPPORTS`, `OPPOSES`, `CITES`, …, `monk-vault/src/types.rs`); allow any `UPPER_SNAKE` name in a type file, or keep the list closed so queries and views can rely on it | Before phase 7's agent tools |
| Sync (ADR 0010) | Git and file-sync tools first, then P2P CRDT (Loro or Automerge over iroh) vs CRDT from the start | Start of phase 5 |

## Risks

| Risk | Mitigation |
|---|---|
| Relate CLI behaviour changes between versions | `relate --version` in `doctor`; the end-to-end tests pin behaviour; all access sits behind `monk_graph::Relate` |
| One-writer limit causes "store locked" errors | Read-only handles for every reader; a long-running core owns writes |
| Agent writes something unwanted | Approval on every file write; diffs; vault under git recommended |
| Prompt injection from note contents | Notes are treated as data; write tools stay behind approval |
| Parity scope creep stalls the core | Headless first; each phase has exit criteria; Obsidian formats instead of new ones |
| Obsidian changes a file format (`.base`, properties) | Compatibility tests on sample files; formats parsed behind one module each |
| Note bodies leaving the machine | The agent sends only the excerpts it reads; long-term memory is local; bodies are not promoted by default |
| A remote Neo4j backup exposes notes | Opt-in and an explicit command; TLS required off this machine (Monk never passes `--allow-plaintext`); bodies not promoted by default; `[memory] allow_remote = false` keeps it local |
| The memory store is lost (it is curated, not rebuildable) | `monk memory snapshot`, the Neo4j backup, and its last time in `monk doctor`; scheduled backups (`[memory] backup_every_hours`, from `monk watch` and the app) with snapshot retention, and restore from a snapshot |
| Research scope creep (reference manager, ELN, data platform) | Plain notes and links first; import and link, never replace Zotero or a data store; each phase 7 group ships alone |
