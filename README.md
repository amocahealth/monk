# Monk

*by AMOCA Inc.*

**One local-first app for your notes, your code, your literature and your AI
chat: in place of Obsidian, Notion, Zotero and Google NotebookLM.**

## Use case

Research work is spread across too many tools. Notes live in Obsidian, project
databases in Notion, papers in Zotero, code in an editor, and questions go to
an AI notebook such as NotebookLM. Each holds part of the picture, and none of
them sees how a claim in one connects to a paper, a dataset or a script in
another.

Monk keeps all of it in one folder of plain Markdown on your machine and turns
that folder into a graph you can query:

- **Notes.** Obsidian-compatible Markdown: `[[wikilinks]]`, embeds, tags,
  frontmatter, tasks, daily notes, `.base` database views. An existing
  Obsidian vault opens as-is ([vault format](docs/vault-format.md)).
- **Code.** A code editor with tree-sitter highlighting and language servers,
  for files in a vault or any project folder
  ([code editor](docs/code-editor.md)).
- **Literature.** Sources from BibTeX, CSL-JSON or Zotero, or looked up by DOI,
  arXiv, PubMed or ISBN. `[@citekey]` citations still build with Pandoc
  ([research](docs/research.md)).
- **AI notebook.** A Claude agent that answers from your notes and cites them.
  It reads freely, and every change it wants to make is a diff you approve
  first ([agent](docs/agent.md)).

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
> memory and the agent work today. See [PLAN.md](PLAN.md) for what is next.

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
  copies (`monk memory snapshot`). In-memory mode is not used.
- **What the graph models:**
  - the **harness graph**, one per vault, derived from the Markdown and
    rebuilt by `monk index`: `Note`, `Tag`, `Missing` (a link to a note that
    does not exist yet), `LINKS_TO`, `TAGGED`, typed research edges
    (`SUPPORTS`, `OPPOSES`, `CITES`, ...), tasks and dates, plus the agent's
    working memory;
  - the **memory store**, shared by all your vaults: promoted notes and the
    entities they are about, keyed by DOI, arXiv, PubMed, ISBN, ORCID or
    Wikidata id, so the same paper merges across vaults. Nothing is deleted
    there automatically. It can be backed up to Neo4j (optional, over TLS).

Details: [how Monk uses Relate](docs/relate.md),
[data model](docs/data-model.md), [architecture](docs/architecture.md).

## Setup and run

**Prerequisites:** Rust 1.101+ and the [`relate`](https://relatedb.ai) CLI on
your `PATH`. Release packages for Ubuntu, Arch, macOS and Windows bundle
Relate and skip the build: see [install](docs/install.md).

```bash
# 1. Install Relate (a single binary)
curl -sSfL https://relatedb.ai/install.sh | bash
relate --version

# 2. Build Monk
git clone https://github.com/amocahealth/monk-note && cd monk-note
cargo install --path crates/monk-cli        # installs `monk`
cargo install --path crates/monk-desktop    # installs `monk-app`, the desktop app (optional)

# 3. Index a copy of the example vault and look around
cp -r examples/vault /tmp/monk-demo && monk init /tmp/monk-demo
cd /tmp/monk-demo
monk index                  # Markdown -> harness graph
monk links Monk             # outgoing links and backlinks
monk map Monk --open        # mind map and graph view in your browser
monk query "MATCH (n:Note)-[:TAGGED]->(t:Tag) RETURN t.name AS tag, count(n) AS notes ORDER BY notes DESC"
monk app                    # open the vault in the desktop app
```

To use your own notes, run `monk init` on that folder instead: an Obsidian
vault works as-is. Next steps: [quick start](docs/quick-start.md) and
[all commands](docs/commands.md).

## Where the data lives

| What | Path | Notes |
|---|---|---|
| Your notes | `*.md` in the vault folder | The source of truth. Monk never needs anything else to rebuild |
| Harness graph | `<vault>/.monk/graph` | One per vault. In this repo, `examples/vault/.monk/graph` (gitignored); the demo above builds `/tmp/monk-demo/.monk/graph` |
| Long-term memory | `<data dir>/memory/graph` | Shared by your vaults. `<data dir>` is `$MONK_DATA_DIR`, else `$XDG_DATA_HOME/monk` or `~/.local/share/monk` (Linux), `~/Library/Application Support/monk` (macOS), `%LOCALAPPDATA%\monk` (Windows) |
| Snapshots | `<data dir>/memory/snapshots/*.rl` | One-file copies from `monk memory snapshot` |
| Backup (optional) | A Neo4j server you choose | Written only by `monk memory backup` |

Delete `.monk/` and you have a plain folder of Markdown again. More:
[storage tiers](docs/storage-tiers.md).

---

[Documentation](docs/README.md) · [License](LICENSE) (proprietary; Relate is
Apache 2.0) · Monk is made by AMOCA Inc.
