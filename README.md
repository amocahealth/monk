<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/monk-logo-dark.svg">
    <img src="docs/brand/monk-logo.svg" alt="Monk" width="360">
  </picture>
</h1>

<p align="center"><em>by AMOCA Inc.</em></p>

<p align="center"><strong>One local-first app for your notes, your code, your literature and your AI
chat: in place of Obsidian, Notion, Zotero and Google NotebookLM.</strong></p>

<p align="center">
  <a href="#platforms">Platforms</a> ·
  <a href="#setup-and-run">Setup and run</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="PLAN.md">Plan</a>
</p>

> **Relate mode: directory.** Both of Monk's graphs are Relate directory
> stores on disk: one per vault (`<vault>/.monk/graph`) and one for long-term
> memory (`<data dir>/memory/graph`). Monk does not use in-memory mode; a
> single `.rl` file is used only for snapshot copies. Why:
> [How it uses Relate](#how-it-uses-relate).

## Inspiration

Research work is spread across too many tools. Notes live in Obsidian, project
databases in Notion, papers in Zotero, code in an editor, and questions go to
an AI notebook such as NotebookLM. Each holds part of the picture, and none of
them can answer the question research keeps asking: *which evidence supports
this claim, where did it come from, and does anything contradict it?*

I wanted one app that keeps all of it in plain files on my own machine, and
lets me query the links between ideas like a database instead of only drawing
them as a picture.

## What it does

Monk is a local-first second brain for researchers. It keeps everything in
one folder of plain Markdown on your machine and turns that folder into a
graph you can query:

- **Notes.** Obsidian-compatible Markdown: `[[wikilinks]]`, embeds, tags,
  frontmatter, tasks, daily notes, `.base` database views. An existing
  Obsidian vault opens as-is and still works in Obsidian afterwards
  ([vault format](docs/vault-format.md)).
- **Literature.** Sources from BibTeX, CSL-JSON or Zotero, or looked up by DOI,
  arXiv, PubMed or ISBN. `[@citekey]` citations still build with Pandoc
  ([research](docs/research.md)).
- **Claims and evidence.** Notes support or oppose a claim. Monk shows each
  claim's balance of evidence, flags contradictions, and traces a claim back
  through its results and datasets to its sources.
- **Bridges between fields.** Concepts that are alike but live in distant
  fields are suggested as links. In the example vault Monk pairs *synaptic
  downscaling* (neuroscience) with *weight decay* (machine learning).
- **Code.** A code editor with tree-sitter highlighting, language servers and
  several cursors, for files in a vault or any folder opened as a project
  ([code editor](docs/code-editor.md)).
- **AI notebook.** A Claude agent that answers from your notes and cites them,
  each source a chip that opens the passage cited. It reads freely, and
  every change it wants to make is a diff you approve first
  ([agent](docs/agent.md)).
- **Data and reports.** Charts and `.base` tables live in notes, drawn by
  Monk and evaluated as you look. Ask about your data in plain language and
  get the numbers as a live block. Reports in the style of NotebookLM
  (briefings, study guides, FAQs, timelines, data reports, literature
  reviews) come back as notes you approve, with every citation checked, and
  show as one-page infographics. Dataview queries convert to `.base` blocks
  ([reports](docs/reports.md)).
- **Long-term memory.** Curated notes are promoted into one store shared by
  all your vaults; the same paper or concept merges across vaults through its
  DOI or Wikidata id ([memory](docs/memory.md)).
- **Missions.** Long jobs such as a novel, a screenplay or a university
  course in mathematics and quantum physics. A planner proposes the tasks
  and you approve them. Role sub-agents then work in parallel over a shared
  memory in Relate. Finished pieces come back as notes for you to approve
  ([missions](docs/missions.md)).
- **Composable packs.** Domain knowledge as Relate `.rl` files that you
  build from Cypher and compose on shared keys: a maths concept graph plus a
  quantum course gives one prerequisite graph
  ([packs](docs/packs.md), [examples](examples/relate/README.md)).

The relationships that matter:

- notes linking to notes, and notes sharing tags;
- sources and their authors, and sources citing sources (`CITES`);
- evidence that supports or opposes a claim (`SUPPORTS`, `OPPOSES`), and the
  chain from a claim back to its results, datasets and sources;
- concepts in distant fields that are the same thing (shared Wikidata or MeSH
  ids);
- the same paper, person or concept across all your vaults, over years.

How Monk compares, feature by feature: [why Monk](docs/why-monk.md).

> **Status: early (v0.1).** The indexer, the CLI, the desktop app, long-term
> memory, the research features and the agent work today. See
> [PLAN.md](PLAN.md) for what is next.

## How it uses Relate

![How Monk fits together: you write the Markdown vault; monk index derives the Relate harness graph; the agent reads the graph and long-term memory freely, and proposes diffs that you approve before they are written; monk promote copies curated notes into long-term memory, which can be backed up to Neo4j.](docs/diagrams/overview.svg)

- **Mode:** directory.
- **Why this mode:** both of Monk's stores are live and take many small writes:
  incremental indexing as you type, the agent's working memory, promotions
  into long-term memory. A directory store keeps a write-ahead log beside its
  snapshot files, and every committed write is in the log before Relate
  reports it done. One process writes at a time; when the desktop app or
  `monk watch` is running, it owns the store through `relate serve` and other
  processes reach it over loopback. A single `.rl` file is used only for
  copies (`monk memory snapshot`). In-memory mode is not used: the graphs
  must outlive the process.
- **What the graph models:**
  - the **harness graph**, one per vault, derived from the Markdown and
    rebuilt by `monk index`: `Note`, `Tag`, `Missing` (a link to a note that
    does not exist yet), `LINKS_TO`, `TAGGED`, typed research edges
    (`SUPPORTS`, `OPPOSES`, `CITES`, `DERIVED_FROM`, `SAME_AS`, ...), tasks
    and dates, text chunks with embeddings for semantic search, plus the
    agent's working memory;
  - the **memory store**, shared by all your vaults: promoted notes and the
    entities they are about, keyed by DOI, arXiv, PubMed, ISBN, ORCID,
    Wikidata or MeSH id, so the same paper merges across vaults. Nothing is
    deleted there automatically. It can be backed up to Neo4j (optional, over
    TLS, through `relate push` and `relate pull`).
  - a **mission store** for each mission: tasks, pieces, characters and
    concepts, continuity facts, review issues and decisions, seeded from
    composable **packs** (`.rl` bundles merged on shared keys).
- **How Monk talks to it:** every query a user or the agent types runs on a
  read-only handle; values always go in as `$parameters`, never pasted into
  the statement; semantic search uses Relate's vector index with a local
  embedding model, so nothing leaves the machine.

Details: [how Monk uses Relate](docs/relate.md),
[data model](docs/data-model.md), [architecture](docs/architecture.md).

## How we built it

Monk is all Rust: 18 crates, about 124,000 lines, and a Dioxus desktop app
over the system webview ([architecture](docs/architecture.md)).

- **Relate at the core** (above): incremental, transactional indexing that
  skips unchanged notes by hash and rebuilds only the links whose meaning can
  change; one writer per store through `relate serve`.
- **One write path.** Nothing writes a vault file except one module that
  applies reviewed patches: shown first, hash-checked, atomic, the old
  version saved to history. The agent, renames, merges, imports and git
  pulls all go through it.
- **The agent** calls the Claude Messages API directly over HTTPS
  (streaming, strict tools, adaptive thinking), or runs through Claude Code
  on a subscription, or a local model server. Every write it proposes waits
  for your approval and is logged.
- **A Rust editor engine** (rope, several cursors, grouped undo, incremental
  tree-sitter parsing) behind source mode and the code editor.
- **Decisions written down first:** 31 Architecture Decision Records in
  [docs/adr](docs/adr/README.md).

## Platforms

Monk runs natively on x86_64 (AMD, Intel) and ARM64 (Snapdragon). Every
package bundles the desktop app, the `monk` CLI and Relate. Each system has
a build folder with a `deps` script, which installs the tools once, and a
`build` script, which makes the package ([build/](build/README.md)):

| System | x86_64 (AMD, Intel) | ARM64 (Snapdragon) | Package | Build |
|---|---|---|---|---|
| CachyOS, Arch Linux | ✓ (`--cachyos`: v3/v4; `--cpu znver4`/`znver5`) | ✓ Arch Linux ARM (`--cpu oryon-1`) | pacman `.pkg.tar.zst` | [`build/arch`](build/arch/README.md) |
| Ubuntu 22.04+, Debian 12+ | ✓ amd64 | ✓ arm64 | `.deb` | [`build/ubuntu`](build/ubuntu/README.md) |
| Windows 10/11 | ✓ x64 | ✓ ARM64, Windows 11 (Relate runs emulated) | NSIS installer | [`build/windows`](build/windows/README.md) |
| macOS 11+ | ✓ Intel | ✓ Apple silicon | `.dmg` | [`build/macos`](build/macos/README.md) |

```bash
build/arch/deps.sh   && build/arch/build.sh --cachyos     # CachyOS
build/ubuntu/deps.sh && build/ubuntu/build.sh             # Ubuntu, amd64 or arm64
```

```powershell
pwsh -File build\windows\deps.ps1; pwsh -File build\windows\build.ps1   # Windows, x64 or ARM64
```

No release has been published yet; [install](docs/install.md) has the
details.

## Setup and run

**Prerequisites:** Rust 1.101+ and the [`relate`](https://relatedb.ai) CLI on
your `PATH`. To install Monk as a package instead, see
[Platforms](#platforms).

```bash
# 1. Install Relate (a single binary)
curl -sSfL https://relatedb.ai/install.sh | bash
relate --version

# 2. Build Monk
git clone https://github.com/amocahealth/monk && cd monk
cargo install --path crates/monk-cli        # installs `monk`
cargo install --path crates/monk-desktop    # installs `monk-app`, the desktop app (optional)

# 3. Index a copy of the example vault and look around
cp -r examples/vault /tmp/monk-demo && monk init /tmp/monk-demo
cd /tmp/monk-demo
monk index                  # Markdown -> harness graph (a Relate directory store in .monk/graph)
monk links Monk             # outgoing links and backlinks
monk map Monk --open        # mind map and graph view in your browser
monk query "MATCH (n:Note)-[:TAGGED]->(t:Tag) RETURN t.name AS tag, count(n) AS notes ORDER BY notes DESC"
monk app                    # open the vault in the desktop app
```

To use your own notes, run `monk init` on that folder instead: an Obsidian
vault works as-is. For the research features, open the desktop app and pick
**Or load an example › Research example**. Next steps:
[quick start](docs/quick-start.md) and [all commands](docs/commands.md).

## Where the data lives

| What | Path | Notes |
|---|---|---|
| Your notes | `*.md` in the vault folder | The source of truth. Monk never needs anything else to rebuild |
| Harness graph | `<vault>/.monk/graph` | A Relate directory store, one per vault. In this repo, `examples/vault/.monk/graph` (gitignored); the demo above builds `/tmp/monk-demo/.monk/graph` |
| Long-term memory | `<data dir>/memory/graph` | A Relate directory store shared by your vaults. `<data dir>` is `$MONK_DATA_DIR`, else `$XDG_DATA_HOME/monk` or `~/.local/share/monk` (Linux), `~/Library/Application Support/monk` (macOS), `%LOCALAPPDATA%\monk` (Windows) |
| Snapshots | `<data dir>/memory/snapshots/*.rl` | Single-file copies from `monk memory snapshot` |
| Backup (optional) | A Neo4j server you choose | Written only by `monk memory backup` |

Delete `.monk/` and you have a plain folder of Markdown again. More:
[storage tiers](docs/storage-tiers.md).

## Challenges we ran into

- **Keeping the vault the source of truth.** Holding every feature (the
  agent, renames, merges, git pulls, imports) to the one reviewed write path
  was harder than building the features themselves.
- **One writer per store.** The app, the file watcher and the CLI all want
  to write the graph. Routing writers through `relate serve`, and retrying
  on conflicts, turned "store locked" errors into a design.
- **Matching Obsidian exactly.** Link resolution, `.base` formulas and search
  operators must give Obsidian's answers. On the 6,566-note Obsidian Help
  vault, fixes took unresolved links from 1,398 to 574, each of which points
  to a note that does not exist.
- **Text editing in a webview.** A controlled text field lost keystrokes, so
  source mode moved onto the Rust editor engine, with property tests over
  every command.
- **Real bibliographies are messy.** Strict BibTeX parsers reject real
  libraries, so Monk's parser reports a bad entry by line and imports the rest.
- **Moving long-term memory mid-project.** It started in Neo4j. Moving it into
  a local Relate store, with Neo4j only as a backup
  ([ADR 0029](docs/adr/0029-relate-first-memory-neo4j-backup.md)), means
  every feature now works with no server at all.

## Accomplishments that we're proud of

- A 10,000-note vault indexes in 4.3 s, and a re-index with no changes takes
  0.6 s ([benchmark](docs/development.md#benchmark)).
- An Obsidian vault opens unchanged and stays usable in Obsidian.
- An AI agent that never changes a file without an approval record.
- One query answers "what supports this claim, and what is it based on?",
  down to the dataset.
- The same paper merges across vaults by its DOI, so knowledge connects
  across projects and years.
- 843 automated tests, many against a real `relate` binary, run both
  directly and through `relate serve`.
- A research example vault with real DOIs, claims, evidence for and against,
  and concepts with Wikidata and MeSH ids, loaded with one click.

## What we learned

- An embedded graph database changes what a notes app can be: once links are
  data, "find the contradictions" is a query, not a feature request.
- Local-first is a discipline, not a setting: no CDN, no telemetry, the
  network only on an explicit command, a strict CSP. Each rule closed a
  shortcut and made the app more trustworthy.
- AI is most useful when constrained: free to read, required to ask before
  it writes.
- Writing the decision down before the code saved more time than it cost.

## What's next for Monk

- **Research:** PDF highlights into claim and evidence notes, datasets and
  notebooks in the graph, bibliographies in exports, and agent tools that
  find evidence, map the literature and draft a cited literature review.
- **Long-term memory in the app:** a Memory page, promote from a note's menu,
  scheduled backups.
- **The editor:** more language-server features, and extensions from Open VSX.
- **Releases** for Ubuntu, Arch, macOS and Windows, on x86_64 and ARM64,
  with Relate bundled.
- **Later:** peer-to-peer sync with end-to-end encryption, and a mobile app.

The ordered plan is [PLAN.md](PLAN.md).

---

[Documentation](docs/README.md) · [Brand](docs/brand/README.md) ·
[License](LICENSE) (proprietary; Relate is Apache 2.0) · Monk is made by
AMOCA Inc.
