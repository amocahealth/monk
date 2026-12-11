# Monk

*by AMOCA Inc.*

**A local-first second brain with a real graph database and an AI agent that asks before it writes.**

Monk is an alternative to Obsidian and AnyType, written in Rust. Your notes stay
plain Markdown files in a folder you own. Monk turns that folder into a queryable
knowledge graph and adds a Claude-powered agent that can search, connect and
tidy your notes. Any change it wants to make to a file waits for your approval.
Everything runs on your machine, on an embedded graph engine: no server to
start. It is being built as a second brain for researchers, one that links
papers, claims, evidence, data and concepts across projects and fields
([PLAN.md](PLAN.md), phase 7).

> **Status: early (v0.1).** The vault indexer, the Relate harness graph, the
> `monk` CLI and a first desktop app ([docs/app.md](docs/app.md)) work today.
> Long-term memory across vaults ([docs/memory.md](docs/memory.md)) and the agent
> (`monk ask`, `monk chat`, [docs/agent.md](docs/agent.md)) work, with
> semantic search (a local model), link suggestions and an MCP server for
> other agents (`monk mcp`); more of the app is planned. See
> [PLAN.md](PLAN.md) and [docs/parity.md](docs/parity.md).

---

## Why Monk

| | Obsidian | AnyType | **Monk** |
|---|---|---|---|
| Storage | Markdown files | Its own object store | **Markdown files** (works on an existing Obsidian vault) |
| Graph | A picture you look at | Typed relations | **A database you query** (openCypher) |
| AI | Through plugins | Limited | **Built-in agent with typed tools and an approval step for file changes** |
| Long-term memory | — | — | **Across vaults and years, local; optional Neo4j backup** |
| Runtime | Electron | Electron + Go | **One Rust binary** plus the `relate` engine |
| Lock-in | None | Export needed | **None: delete `.monk/` and you have a plain folder again** |

## How it works

![How Monk fits together: you write the Markdown vault; monk index derives the Relate harness graph; the agent reads the graph and long-term memory freely, and proposes diffs that you approve before they are written; monk promote copies curated notes into long-term memory, which can be backed up to Neo4j.](docs/diagrams/overview.svg)

- **Markdown vault**: the source of truth. Obsidian conventions: `[[wikilinks]]`,
  `![[embeds]]`, `#tags`, YAML frontmatter, `aliases`.
- **Relate harness graph**: an embedded openCypher database
  ([RelateDB](https://relatedb.ai)) stored in `<vault>/.monk/graph`. It is a
  derived index, rebuilt from the Markdown at any time, and it holds the agent's
  working memory. It needs no server and no setup.
- **Long-term memory**: a second Relate store, in your data folder and shared
  by all your vaults, holding curated knowledge that outlives any single vault:
  people, projects, papers, concepts and how they connect over time. You
  promote notes into it; nothing is deleted there automatically. It can be
  backed up to a Neo4j server (optional, over TLS), which is also where Neo4j
  Browser and Bloom come in.
- **Agent**: Claude, called over the Messages API, with typed tools over the
  vault and both graphs. It reads freely. Changing a note, or anything else, is
  shown to you as a diff first.

Read [docs/architecture.md](docs/architecture.md) for the full design, and
[docs/storage-tiers.md](docs/storage-tiers.md) for what lives where.

## Quick start

**From a release:** each tagged version on the
[releases page](https://github.com/amocahealth/monk-note/releases) carries an
Ubuntu/Debian `.deb` (amd64), a macOS `.dmg` (Apple silicon) and a Windows
installer, with `SHA256SUMS`. Each holds the desktop app (`monk-app`), the
`monk` CLI and a bundled copy of Relate ([docs/app.md](docs/app.md#install-on-ubuntu)):

```bash
sha256sum -c SHA256SUMS --ignore-missing
sudo apt install ./monk_*_amd64.deb         # Ubuntu; on macOS open the .dmg, on Windows run the installer
```

**Build the package yourself:** `scripts/package.sh` builds the one for
your machine (needs `cargo-deb` on Linux or `cargo-packager` elsewhere, and
`relate` on `PATH`), e.g. on Ubuntu:

```bash
scripts/package.sh
sudo apt install ./target/debian/monk_*_amd64.deb
```

On Arch Linux or CachyOS, `scripts/package-arch.sh` builds a pacman package
(`--cachyos` for an x86-64-v3/v4 build;
[docs/app.md](docs/app.md#install-on-arch-linux-and-cachyos)):

```bash
scripts/package-arch.sh --cachyos
sudo pacman -U target/arch/monk-*.pkg.tar.zst
```

**From source, anywhere:** Rust 1.101+ and the [`relate`](https://relatedb.ai)
CLI on your `PATH`.

```bash
# 1. Install Relate (single binary)
curl -sSfL https://relatedb.ai/install.sh | bash
relate --version

# 2. Build Monk
git clone https://github.com/amocahealth/monk-note && cd monk-note
cargo install --path crates/monk-cli     # installs `monk`

# 3. Point it at a folder of notes (an Obsidian vault works as-is)
monk init ~/notes
cd ~/notes
monk index                 # scan Markdown -> harness graph
monk watch                 # ...and keep it current while you write (Ctrl-C to stop)
monk stats                 # counts
monk links "Some Note"     # outgoing links and backlinks
monk map "Some Note" --open   # mind map + graph view in your browser
monk search 'tag:book -[status:read] "the end"'
monk query "MATCH (n:Note)-[:TAGGED]->(:Tag {name: 'project'}) RETURN n.title LIMIT 10"
monk doctor                # check toolchain, vault, long-term memory
```

To try it on the example vault without touching your own notes:

```bash
cp -r examples/vault /tmp/monk-demo && monk init /tmp/monk-demo
monk --vault /tmp/monk-demo index && monk --vault /tmp/monk-demo links Monk
```

### Long-term memory, and its optional Neo4j backup

```bash
monk promote --tag evergreen --apply     # into the memory store; no setup needed
monk recall 'MATCH (n:Note) RETURN n.vault AS vault, count(*) AS notes'

# Optional backup to a Neo4j 2026.x server (TLS for another machine):
$EDITOR ~/.local/share/monk/memory/neo4j.env   # NEO4J_URI=neo4j+s://..., NEO4J_PASSWORD=...
# then set `neo4j.enabled = true` in ~/notes/.monk/config.toml
monk memory backup --apply
monk doctor
```

`docker compose up -d` starts a local Neo4j on `127.0.0.1` for trying the
backup out ([docs/memory.md](docs/memory.md)).

## Commands

| Command | What it does |
|---|---|
| `monk init [PATH]` | Make a folder a Monk vault (creates `.monk/`) |
| `monk index [--full]` | Scan the vault and update the harness graph incrementally (`--full` rewrites everything, e.g. after an upgrade) |
| `monk watch` | Index, then re-index automatically as you edit notes |
| `monk fix-links [--apply]` | Show (then, with `--apply`, write) fixes for links that use a renamed note's old name |
| `monk mv <NOTE\|PATH> <TO> [--apply]` | Move or rename a note, attachment or folder and fix every link to it |
| `monk rm <NOTE\|PATH> [--apply]` | Move a note or file to `.trash/` |
| `monk trash list` / `restore <PATH> [--apply]` | What is in `.trash/`; put a file back |
| `monk history <NOTE>` | Earlier versions of a note (`.monk/history/`) |
| `monk restore <NOTE> <VERSION> [--apply]` | Put an earlier version back |
| `monk git init` / `status` / `commit` / `log` / `restore` / `pull` / `push` / `sync` | Built-in git, opt-in; pulls are reviewed and written like any Monk edit |
| `monk conflicts` / `resolve <COPY> --keep original\|copy\|both [--apply]` | Find and settle sync-tool conflict copies |
| `monk publish [-o DIR] [--all]` | Static site (pages, backlinks, graph, search) from `publish: true` notes |
| `monk export <NOTE> [--pdf]` | One note as a self-contained HTML page, or a PDF |
| `monk export --bundle DIR \| --json FILE` | All notes (or `--folder`/`--tag`) as a Markdown bundle with attachments, link-checked, or as JSON |
| `monk import notion\|logseq\|anytype <PATH> [--apply]` | Import another app's export: links, properties, types, journals and attachments follow |
| `monk canvas <FILE> [-f html]` | What a `.canvas` shows, or the canvas as an offline page |
| `monk promote [SCOPE] [--tag/--folder/--id/--query] [--apply]` | Copy curated notes into long-term memory (a local store shared by your vaults), with provenance |
| `monk recall <CYPHER> [-p K=V] [--neo4j]` | Read-only query across every vault's long-term memory (or its Neo4j backup) |
| `monk memory status` / `path` / `snapshot` | What each vault has promoted and the last backup; where the store is; a one-file copy of it |
| `monk memory backup [--apply]` / `restore --from-neo4j [--apply]` | Copy long-term memory to the Neo4j backup, or pull it back (the replaced store is kept) |
| `monk ask "<QUESTION>"` | Ask the agent about your notes; answers cite them, and any change waits for your approval |
| `monk chat` | A conversation with the agent, saved as a session |
| `monk mcp` | Serve Monk's tools to other agents (Claude Code, ...) over MCP; their writes wait for `monk proposals review` |
| `monk proposals [review]` | Writes that MCP clients proposed: list them, or approve, edit or reject each |
| `monk eval [--only ID]` | Score the agent on a fixed question set (citations and required terms) |
| `monk model fetch` / `status` | Download the local embedding model once (30 MB, checked against pinned digests) |
| `monk suggest-links [--pick N,...] [--dismiss N,...] [--apply]` | Notes alike in meaning but not linked; add the chosen links under `## Related` |
| `monk links <NOTE>` | Outgoing links (including to missing notes) and backlinks |
| `monk attachments [--orphans]` | Files that are not notes, and which notes use them |
| `monk mentions <NOTE> [--link [N,...]] [--apply]` | Where other notes name a note without linking it; turn them into links |
| `monk merge <INTO> <FROM> [--apply]` | Merge one note into another and point its links there |
| `monk extract <NOTE> <HEADING> [--title T] [--apply]` | Move a heading's section into a new note; its links follow |
| `monk outline <NOTE>` | A note's headings as a tree |
| `monk random [--open]` | A random note |
| `monk map [NOTE]` | Interactive mind map and graph views (offline HTML), or a Mermaid mind map / JSON; filter by `--tag`, `--folder` or a saved `--query` |
| `monk capture [TEXT]` | Put a thought in the inbox (or today's daily note); reads stdin without TEXT |
| `monk types` | Note types (defined and in use) and their properties |
| `monk new <TYPE> <TITLE> [--var Q=A] [--apply]` | Create a note from a type: its folder, template (with prompts) and properties; `--zettel` for a timestamped unique note |
| `monk check` | Notes whose properties do not match their type; exit status 1 if any |
| `monk today`, `monk daily\|week\|month [DATE]` | Path of the period's note, created if needed, following Obsidian's daily/periodic notes settings |
| `monk day [DATE]` | What is on a day: daily note, dated notes, tasks |
| `monk tasks [QUERY]` | Open tasks, soonest due first (`status:`, `due:`, `path:`, words) |
| `monk done <TASK> [--apply]` | Mark a task done, as a reviewed patch |
| `monk base <FILE> [--view V] [--block N] [-f table\|json\|csv]` | A `.base` database view, or a note's ` ```base ` block, with summaries and groups |
| `monk app` | Open the desktop app on the vault ([docs/app.md](docs/app.md)) |
| `monk search <QUERY>` | Search with Obsidian's syntax (`tag:`, `path:`, `line:`, `[prop:value]`, `/regex/`, `OR`, `-`), showing matching lines; `--semantic` finds notes by meaning |
| `monk stats` | Notes, tags, links, missing links |
| `monk query <CYPHER> [--write]` | Raw openCypher on the harness graph, read-only by default |
| `monk doctor` | Check `relate`, the vault, long-term memory and its Neo4j backup, the embedding model, and the agent's model server and credentials |

Full reference: [docs/cli.md](docs/cli.md).

## Project layout

```
crates/
  monk-core/     plain data: Note, NoteId, Link, Config (.monk/config.toml)
  monk-vault/    scan and parse Markdown, resolve links, watch; the only code that writes vault files
  monk-embed/    note chunks, the local embedding model, a hashed fallback
  monk-graph/    Relate client (process or relate serve), schema, sync, queries, semantic search
  monk-view/     maps: offline HTML mind map and graph, Mermaid, JSON, layout
  monk-memory/   long-term memory: the memory store, promote, recall; Neo4j backup and restore
  monk-git/      built-in git: commits, reviewed pulls, push
  monk-agent/    the Claude agent: tool loop, approvals, sessions, MCP server, evals
  monk-publish/  static site and single-note HTML/PDF export
  monk-editor/   the editor model and bundled renderers, no GUI
  monk-app/      the desktop app's core, no GUI
  monk-desktop/  the monk-app window (Dioxus)
  monk-cli/      the monk binary
examples/vault/  a small vault used by tests and demos
docs/            guides, reference, diagrams, ADRs
.claude/         Claude Code skills and settings for working on this repo
```

How the crates depend on each other: [docs/architecture.md](docs/architecture.md#crates).

## Documentation

Start at [docs/README.md](docs/README.md), which suggests a reading order for
users and for contributors.

- [Architecture](docs/architecture.md): crates, data flow, design rules
- [Storage tiers](docs/storage-tiers.md): the vault, the Relate harness graph, long-term memory, the Neo4j backup, and what is in `.monk/`
- [Data model](docs/data-model.md): graph labels, relationships, constraints
- [Vault format](docs/vault-format.md): which Markdown conventions Monk understands
- [Agent](docs/agent.md): the Claude agent's tools, approval flow and model settings
- [Long-term memory](docs/memory.md): promotion, recall, snapshots, and the Neo4j backup
- [Desktop app](docs/app.md) · [Configuration](docs/configuration.md) · [CLI](docs/cli.md) · [Development](docs/development.md)
- [Feature parity](docs/parity.md): every Obsidian and AnyType feature, and how Monk does it locally
- [Decisions (ADRs)](docs/adr/) · [Plan and roadmap](PLAN.md)

## Principles

1. **Your files are the truth.** Every database is derived from them or curated
   from them, and you can throw it away.
2. **The agent proposes; you approve.** Reading is free. Every write is a diff
   you approve.
3. **Local first.** No account and no cloud sync. The only network calls are to
   the Claude API, and only when you use the agent.
4. **Plain formats.** Markdown, YAML, TOML, Cypher. Nothing proprietary.

## Contributing

See [docs/development.md](docs/development.md). In short: `cargo fmt`,
`cargo clippy --all-targets -- -D warnings` and `cargo test` must pass. The
graph tests run against a real `relate` binary and skip themselves if `relate`
isn't installed.

## License

Copyright (c) 2026 AMOCA Inc. All rights reserved. Monk is proprietary
software: see [LICENSE](LICENSE). Third-party crates keep their own licenses,
checked by `cargo deny check licenses` ([deny.toml](deny.toml)); the bundled
Relate engine is Apache 2.0 ([ADR 0017](docs/adr/0017-distribution-and-the-relate-dependency.md)).

---

Monk is made by AMOCA Inc.
