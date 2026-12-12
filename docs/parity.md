# Feature parity with Obsidian and AnyType

Goal: everything people use Obsidian or AnyType for works in Monk, **on one
machine, offline, with no account**. Optional sync and sharing come later and
never need a server we run.

This page is the map. [PLAN.md](../PLAN.md) holds the ordered, tickable work;
each row below names the phase it lands in.

## Ground rules

1. **Markdown stays the source of truth** ([ADR 0001](adr/0001-markdown-is-the-source-of-truth.md)).
   AnyType's objects, types, relations and sets are mapped onto files and
   frontmatter, never into a private database. Delete `.monk/` and nothing of
   yours is lost.
2. **An Obsidian vault opens unchanged, and stays usable in Obsidian.** Where
   Obsidian has a file format (properties, `.base`, `.canvas`, daily-note
   settings, `.trash/`), Monk reads and writes that format instead of
   inventing one.
3. **Headless first.** Every feature exists as a library function and a CLI
   command (and later an agent/MCP tool) before it gets a UI. The app is a
   front end on the same core.
4. **Local means local.** No CDN, no remote fonts, no telemetry; math,
   Mermaid and highlighting are rendered in Rust inside the app, the same
   CSP rule `map.html` follows.
5. **Monk changes your files only through reviewed patches**
   ([ADR 0005](adr/0005-vault-edits-are-reviewed-patches.md)). Typing in the
   app's editor is you writing, not Monk; it still saves atomically and
   detects edits made outside the app (needs an ADR 0005 amendment, phase 4).

## Not copied, on purpose

| Feature | Why not | Instead |
|---|---|---|
| Obsidian community plugins (JavaScript) | Their API is Obsidian's app internals | Native versions of the most-used ones (table below), and a WASM plugin API (phase 6) |
| AnyType's object store and protocol (any-sync, protobuf) | Would replace Markdown as the source of truth | Same concepts on Markdown files; import from AnyType exports |
| Hosted services (Obsidian Sync/Publish, AnyType network) | Not local, needs accounts | Git, file-sync tools, optional peer-to-peer sync; `monk publish` writes a static site you host |
| Theme compatibility with Obsidian CSS themes | Tied to Obsidian's DOM | Obsidian's community themes apply through their variables (colours, fonts, sizes); their layout rules do not ([ADR 0025](adr/0025-obsidian-themes-and-appearance.md)) |

## AnyType concepts on Markdown

| AnyType | Monk (file) | Monk (graph) |
|---|---|---|
| Object | A note (`.md` file) | `(:Note)` |
| Type (Page, Task, Person, Book, …) | Frontmatter `type: Book`; definition in `.monk/types/Book.toml` (properties, template, folder, icon, layout) | `(:Note)-[:OF_TYPE]->(:Type)` |
| Relation (typed property) | Frontmatter key; its value type from `.obsidian/types.json` (Obsidian properties) or the type definition | Typed property on `Note`; link-valued properties become `LINKS_TO {via: <key>}` |
| Set (live query) | An Obsidian `.base` file (filters, sort, views), or a ` ```base ` block in a note | Evaluated in Rust over the vault scan (ADR 0007); a block's YAML is kept on its `Note` (`base_blocks`) |
| Collection (hand-picked list) | A note of type `Collection` whose `items:` lists `[[links]]`, shown with a base view | `LINKS_TO {via: 'items'}` in order |
| Template | A note in the templates folder; per-type default in the type definition | none |
| Space | A vault (the app switches between vaults) | One harness graph per vault; long-term memory (a Relate store) spans vaults |
| Date object | Any `YYYY-MM-DD` daily note, date property or date link | `(:Date)` node that everything dated points to |
| Bookmark object (web page) | A note of type `Bookmark` with `url:`, created by the clipper | `(:Note)` with `url` |
| File / media object | The attachment file itself | `(:File)` node, `LINKS_TO {kind: 'embed'}` or `{kind: 'link'}` edges |
| Widgets sidebar | App sidebar: favourites, recent, pinned bases | none |
| Version history | `.monk/history/` snapshots plus optional git | none |

## Feature matrix

`O` = Obsidian has it (core or the plugin named), `A` = AnyType has it.
Status: **done**, or the phase it is planned for.

### Writing and editing

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Markdown files on disk | ✓ | export only | Native | done |
| Live-preview and source editor | ✓ | block editor | Live preview at block grain: the edited block is Markdown source ([ADR 0009](adr/0009-dioxus-desktop-app.md)); whole-note source mode (Ctrl/Cmd+E) | done |
| Block handles: drag, turn into, duplicate | plugin | ✓ | Block handles over Markdown paragraphs, lists, headings | done |
| Slash commands | ✓ | ✓ | `/` menu: headings, callouts, tables, embeds, templates | done |
| `[[` link and `#` tag autocomplete | ✓ | `@` mention | Titles, paths and aliases; tags in use | done |
| Callouts, highlights, footnotes, comments `%%…%%` | ✓ | partly | Rendered in the app and `monk publish`; the vault parser records them (`Note.callouts`, `footnotes`, `highlights`) and hides links and tags inside comments | done |
| Math (LaTeX) | ✓ | ✓ | math-core in Rust, drawn as allowlisted MathML elements ([ADR 0014](adr/0014-relate-transport.md)) | done |
| Mermaid diagrams | ✓ | ✓ | mermaid-rs-renderer in Rust, SVG rebuilt from an allowlist, shown as a `data:` image | done |
| Code blocks with highlighting | ✓ | ✓ | syntect in Rust (75 languages, no TypeScript or TOML yet), token classes styled by the app | done |
| Code files, edited as in VS Code or Zed | ✗ | ✗ | The code editor: tree-sitter colours for 13 languages, several cursors, find and replace, hash-checked saves ([code-editor.md](code-editor.md)); any folder opens as a project, with a `.gitignore`-aware tree and search and reviewed replace across files ([app.md](app.md#projects)); language servers in trusted folders: problems, completion with snippets, hover, definition, references, reviewed rename and code actions, formatting; Open VSX extensions next | partial |
| Table editing | ✓ | ✓ (simple tables) | Grid editor: cells, rows, columns, alignment; unchanged tables kept byte for byte | done |
| Vim mode, spell check | ✓ | spell check | OS spell check; Vim keys in source mode, in Rust (`[app] vim`; ADR 0009 allowed a Rust-side return) | done |
| Merge / split notes (note composer) | ✓ | none | `monk merge`, `monk extract`, links rewritten | done |
| Move/rename keeps links working | ✓ | ✓ (ids) | Rename detection; `monk mv` moves notes, attachments and folders and fixes links in one reviewed step | done |

### Linking, graph and discovery

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Wikilinks, heading links, aliases, embeds | ✓ | ✓ | Parsed and resolved like Obsidian; the app shows note, section, block, image, audio, video and PDF embeds | done |
| Block references `^id` | ✓ | ✓ (blocks) | `Block` nodes, `[[Note#^id]]` | done |
| Backlinks and outgoing links | ✓ | ✓ | `monk links`; backlinks and outgoing links panes in the app | done |
| Unlinked mentions | ✓ | none | `monk mentions <note>`, optional link patches; app pane | done |
| Missing ("wanted") notes | ✓ | none | `Missing` nodes, `monk stats` | done |
| Graph view, global and local, filters, groups | ✓ | ✓ | `monk map`, and the app's graph view: whole vault or around a note, filtered by a Cypher query or a saved one | done |
| Mind map | plugin | none | `monk map` | done |
| Hover page preview | ✓ | ✓ | App: the note, section or block the link names | done |
| Outline (headings) | ✓ | ✓ (TOC block) | App pane (click to go to a heading), `monk outline` | done |
| Random note | ✓ | none | `monk random`, app command | done |
| Related notes / link suggestions | plugin | none | `SUGGESTED_LINK` from embeddings, reviewed with `monk suggest-links` | done |

### Structure: properties, types, databases

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Typed properties (text, number, checkbox, date, list, link) | ✓ | ✓ | Typed values in the graph (`p_<name>`); types from `.obsidian/types.json`, the type definition, else the value | done |
| Object types with property schema | none | ✓ | `type:` + `.monk/types/*.toml`; `monk types`; `monk check` reports mismatches | done |
| Create from a type, with its template | none | ✓ | `monk new <type> "<title>"` | done |
| Database views: table, cards/gallery, list | Bases | Sets | `.base` files evaluated over the vault ([ADR 0007](adr/0007-base-files-for-database-views.md)); `monk base <file>` prints table/JSON/CSV; the app draws each view and edits cells | done |
| Kanban board, calendar views | Bases (kanban, 1.14), plugins | ✓ | Base view types `kanban` and `calendar`: groups and days evaluated, `monk base` prints them; the app draws the board (drag to regroup) and a month calendar | done |
| Formulas and summaries in views | Bases | none | Formulas, Obsidian's built-in summaries and summary formulas, evaluated in Rust (ADR 0007) | done |
| Editing cells writes back | Bases | ✓ | Cell edit = frontmatter patch | 4 |
| Inline database in a note | Bases (` ```base `) | inline set | ` ```base ` blocks indexed on the note and run with `this` = the note (`monk base NOTE.md --block N`); rendered in notes in phase 4 | done / 4 |
| Collections (hand-picked, ordered) | none | ✓ | `Collection` notes with `items:` (`LINKS_TO {via, order}`) | done |
| Dataview-style queries | plugin | none | `.base` for most; raw Cypher via `monk query` for the rest | done / 1.5 |

### Organising and navigating

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| File explorer, folders | ✓ | none (flat) | App sidebar | done |
| Tags, nested tags, tag pane | ✓ | tag relation | Parsed; tag pane in the app | done |
| Quick switcher, command palette, custom hotkeys | ✓ | ✓ | Quick switcher (Ctrl/Cmd+O), command palette (Ctrl/Cmd+P), keys in `[app.hotkeys]` with conflicts reported | done |
| Tabs, split panes, stacked tabs, workspaces | ✓ | partly | App: tabs, split right or down, stacked tabs, named workspaces; the layout is saved in `.monk/workspace.json` | done |
| Bookmarks / favourites, pinned items, widgets | ✓ | ✓ | `.monk/bookmarks.toml`; sidebar widgets for bookmarks, pinned bases and recent notes | done |
| Multiple vaults / spaces | ✓ | ✓ | Vault switcher; long-term memory links across vaults (`monk promote`, `monk recall`) | done / 4 |
| Trash with restore | ✓ (`.trash/`) | ✓ (bin) | `monk rm` moves to `.trash/`; `monk trash list/restore` | done |

### Capture and periodic notes

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Daily notes, settings from `.obsidian/daily-notes.json` | ✓ | journal | `monk today`, `monk daily <date>`; also reads the Periodic Notes plugin | done |
| Weekly / monthly notes | plugin | none | `monk week`, `monk month` | done |
| Date pages (everything on a day) | plugin | ✓ | `Date` nodes; `monk day <date>` | done |
| Templates with variables | ✓ (+ Templater) | ✓ | `{{title}}`, `{{date:FMT}}`, `{{time}}`, `{{type}}`, prompts, weekday placeholders | done |
| Unique-note / zettel creator | ✓ | none | `monk new --zettel` | done |
| Quick capture, global hotkey | none | widget | Capture box in the app and `monk capture`; tray icon and global capture key (`[app] capture_hotkey`) | done / 4 |
| Web clipper | ✓ | ✓ | Browser extension → local API → `Bookmark` note | 6 |
| Audio recorder | ✓ | none | App | 6 |
| Tasks with due dates, queries | plugin (Tasks) | ✓ (Task type) | `- [ ]` → `Task` nodes, `📅`/`due::` dates; `monk tasks`; `monk done` patch | done |

### Files, media and canvas

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Attachments (images, PDF, audio, video) | ✓ | ✓ | `File` nodes, attachments folder setting, orphan report (`monk attachments`) | done |
| PDF viewing and highlights | ✓ (+ plugins) | view | App viewer (the webview's); highlights typed in and kept in a sidecar note, `x.highlights.md` | done |
| Canvas / whiteboard | ✓ (JSON Canvas) | none | `.canvas` in the graph and drawn offline (`monk canvas`); edited in the app (cards, files, groups, edges, colours) | done |
| Freehand drawing | plugin (Excalidraw) | none | Drawing cards in the canvas | 6 |
| Slides from a note | ✓ | none | `---`-separated slides, offline HTML | 6 |

### Search

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Full-text search | ✓ | ✓ | `monk search`, the app's search; Relate full-text index for Cypher (`note_text`) | done |
| Operators: `tag:` `path:` `file:` `line:` `section:` `task:` `[prop:value]`, regex, `-`, `OR` | ✓ | filters | Obsidian's syntax, evaluated over the notes (`monk search`, app) | done |
| Saved and embedded searches | ✓ | sets | Bases, ` ```query ` blocks | 1.5 / 4 |
| Semantic search | plugins | none | Local embeddings + Relate vector index (`monk search --semantic`, ADR 0012) | done |
| Ask questions with citations | plugins | none | `monk ask` | 3 |

### History, safety and privacy

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| File recovery / version history | ✓ (snapshots) | ✓ | Content-addressed snapshots in `.monk/history/` (watch + before every patch); `monk history`, `monk restore` | done |
| Works fully offline, no account | ✓ | ✓ | Yes, by design | done |
| End-to-end encrypted sync | Sync (paid) | ✓ | Peer-to-peer sync with E2E encryption | 5 |
| Encryption at rest | no | ✓ | OS disk encryption recommended; encrypted vault option decided by ADR | 6 |

### Sync, collaboration and sharing

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Sync between devices | Sync (paid) | ✓ (P2P / network) | Git (`monk git sync`, reviewed pulls) and file-sync tools (Syncthing, iCloud); peer-to-peer later (its own ADR) | done / 5 |
| Conflict handling | ✓ | CRDT | Conflict copies (Syncthing, Dropbox, Nextcloud, Obsidian, Monk's pulls); `monk conflicts` resolves by patch; CRDT for live P2P | done / 5 |
| Git history and backup | plugin | none | Built-in git: auto-commit in `monk watch`, `monk git log`/`restore`, push to your remote | done |
| Shared spaces, roles, invites | none | ✓ | Shared vaults over P2P, viewer/editor roles | 5 |
| Chat in a space | none | ✓ | Later, if shared vaults land | later |
| Publish to the web | Publish (paid) | ✓ | `monk publish`: static site (graph, backlinks, search) from `publish: true` notes; you host it | done |
| Export | PDF, Markdown | Markdown, JSON, PDF | `monk export` (self-contained HTML, PDF via a local Chromium); `--bundle` (Markdown with attachments, link-checked), `--json` | done |
| Import | Notion, Evernote, Roam, … | Notion, Markdown, … | `monk import` Notion, AnyType (Markdown + types), Logseq; Roam, Evernote later | done / 6 |

### Extensibility and platforms

| Feature | O | A | Monk | Status |
|---|---|---|---|---|
| Plugins | ✓ (JS) | none | WASM plugins, capability-scoped (read, propose patches, add views/commands), no network by default | 6 |
| Local API | plugin | ✓ (local API + MCP) | `monk mcp` (done); loopback HTTP API with a token (6) | done / 6 |
| URI scheme / deep links | ✓ | ✓ | `monk://open?vault=…&note=…` | 4 |
| Themes, CSS snippets | ✓ | light/dark | Marine and Classic built in; Obsidian's theme store in the app (variables only); system, light or dark; accent; zoom; `.monk/snippets/*.css`, refused if they load anything | done |
| Desktop (Linux, macOS, Windows) | ✓ | ✓ | `monk-app`, Dioxus over the system webview ([app.md](app.md)) | done / 4 |
| Mobile | ✓ | ✓ | Dioxus mobile: capture, read, edit | 6 |

### Beyond both

| Feature | Monk |
|---|---|
| A Claude agent that reads freely and writes only through approved patches | 3 |
| Cypher over your vault (`monk query`) | done |
| Long-term memory across vaults and years (local Relate store, Neo4j backup) | done |
| Working memory attached to notes, surviving renames | done (identity) / 3 |

## Native versions of popular Obsidian plugins

| Plugin | Monk |
|---|---|
| Dataview | Bases and Cypher (`monk query`) |
| Templater | Templates with variables and prompts (no arbitrary JS) |
| Tasks | `Task` nodes, `monk tasks`, task base views |
| Calendar, Periodic Notes | Daily/weekly/monthly notes, calendar base view |
| Kanban | `kanban` base view |
| Excalidraw | Canvas with drawing cards |
| Obsidian Git | Built-in git (`monk git`, done) |
| Omnisearch, Smart Connections | Full-text + semantic search, agent |

## Decisions to make first

Each gets an ADR before its code. 0006–0010 are decided (see
[adr/](adr/README.md)); 0007 evaluates `.base` views in Rust rather than
compiling them to Cypher.

| ADR | Question | Recommendation | Needed by |
|---|---|---|---|
| 0006 | Where type definitions and property types live | `.monk/types/<Type>.toml` for types; read `.obsidian/types.json` for property value types and write it back when a type is set, so Obsidian shows the same types | Start of 1.5 |
| 0007 | Database view format | Obsidian `.base` (YAML), same semantics; Monk-only view types (`kanban`, `calendar`) as extra view kinds Obsidian skips. Check the current `.base` spec when implementing | 1.5 |
| 0008 | History store | BLAKE3 content-addressed snapshots in `.monk/history/`, git-ignored, retention by age and size; git stays optional | 1.5 |
| 0009 | App shell and editor | **Decided:** Dioxus over the system webview, a Rust block editor, no TypeScript ([ADR 0009](adr/0009-dioxus-desktop-app.md)) | done |
| 0010 | Sync and collaboration | **Decided:** git and file-sync tools first, pulls written as reviewed edits; P2P with a CRDT gets its own ADR ([ADR 0010](adr/0010-sync-with-git-and-file-sync-tools.md)) | done |
| 0011 | Plugin runtime | WASM components on wasmtime, capability-based | Start of 6 |

## Order of work

1. Finish phase 1 (block refs and attachments move to 1.5).
2. **Phase 1.5, knowledge model:** properties → types → bases → templates,
   daily notes, tasks, dates → search operators → history, trash, `monk mv` →
   canvas, import/export. All headless, all testable from the CLI.
3. Phase 2 (Neo4j) and phase 3 (agent) as planned. The agent gets the new
   commands as tools, so it can fill bases, file tasks and use types.
4. **Phase 4, the app:** the editor and panes on top of the same core.
5. **Phase 5:** sync, collaboration, publish.
6. **Phase 6:** plugins, mobile, clipper, the remaining long tail.
