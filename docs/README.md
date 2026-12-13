# Monk documentation

Start with the [project README](../README.md): what Monk is, how it uses
Relate, and a first run. These pages go deeper.

![How Monk fits together](diagrams/overview.svg)

## Reading paths

**You are new.** Read [why-monk.md](why-monk.md), then [install.md](install.md)
and [quick-start.md](quick-start.md).

**You use Monk.** Read [vault-format.md](vault-format.md) to see which Markdown
Monk understands and what it never does to your files. Then read
[commands.md](commands.md) and [cli.md](cli.md), or [app.md](app.md), and [configuration.md](configuration.md)
when you want to change a default. [agent.md](agent.md) covers asking your
notes questions, and [memory.md](memory.md) covers keeping knowledge across
vaults in long-term memory, and backing it up to Neo4j. [missions.md](missions.md)
covers long multi-agent jobs (a book, a screenplay, a course), and
[packs.md](packs.md) composable Relate packs.

**You work on Monk.** Read [architecture.md](architecture.md) first: the crates,
how data moves, and the rules every change keeps. Then read
[storage-tiers.md](storage-tiers.md), [relate.md](relate.md) and [data-model.md](data-model.md) before
you touch the graph, and [development.md](development.md) for the build, test
and review loop. [PLAN.md](../PLAN.md) says what is done and what is next, and
the [ADRs](adr/) say why the big decisions went the way they did.

## All pages

| Page | Read it when you want to |
|---|---|
| [why-monk.md](why-monk.md) | See how Monk compares with Obsidian, Notion, Zotero and NotebookLM, and the principles it keeps |
| [install.md](install.md) | Install Monk from a release, a package you build, or source |
| [../build/](../build/README.md) | Build a package for CachyOS, Arch, Ubuntu, Windows or macOS, on AMD/Intel (x86_64) or Snapdragon (ARM64) |
| [quick-start.md](quick-start.md) | Run the first commands on the example vault or your own notes |
| [commands.md](commands.md) | See every `monk` command on one page |
| [architecture.md](architecture.md) | Understand the crates and how data moves between them |
| [relate.md](relate.md) | Know which Relate store form Monk uses, how it reaches it, and why |
| [storage-tiers.md](storage-tiers.md) | Know what lives in the vault, in Relate (harness graph, memory store), in the Neo4j backup and in `.monk/`, and why |
| [data-model.md](data-model.md) | Write Cypher against Monk's graphs, or change the schema |
| [vfs.md](vfs.md) | Write to your notes through the graph (`monk query --write`, the agent's `graph_write`): what round-trips to Markdown and what is refused, and how renames keep links true |
| [vault-format.md](vault-format.md) | Know which Markdown syntax Monk understands |
| [agent.md](agent.md) | Use or work on the Claude agent |
| [memory.md](memory.md) | Promote notes into long-term memory, recall them, back them up to Neo4j |
| [reports.md](reports.md) | Chart your notes, convert Dataview queries, ask about your data with cited answers, and have the agent write briefings, study guides and other reports with checked citations, as notes or infographics |
| [research.md](research.md) | Use Monk for research: the research types, citations and the library, BibTeX and Zotero import, lookups, claims and evidence, contradictions, provenance, bridges between fields, queries |
| [configuration.md](configuration.md) | Configure a vault, long-term memory and its backup, or credentials |
| [cli.md](cli.md) | Look up every flag of the `monk` command |
| [app.md](app.md) | Use or build the desktop app (`monk-app`) |
| [themes.md](themes.md) | Use an Obsidian theme in the app, or write one that suits Monk |
| [code-editor.md](code-editor.md) | Edit code files in the app: languages, several cursors, find and replace, folders opened as projects, language servers |
| [terminal.md](terminal.md) | Run shells and AI agents (Claude Code, Codex, …) in terminals in the app, several at once, reviewed or full, in worktrees |
| [github.md](github.md) | Use GitHub: your gh accounts, one per folder; pull requests, issues as notes, clone and publish |
| [development.md](development.md) | Build, test and contribute |
| [brand/](brand/README.md) | Use Monk's logo, icon and colours, or change them |
| [parity.md](parity.md) | See how each Obsidian and AnyType feature maps to Monk, and when |
| [adr/](adr/) | See why the big decisions were made |
| [../PLAN.md](../PLAN.md) | See what's done and what's next |

## Diagrams

Each diagram is a plain SVG in [diagrams/](diagrams/), drawn by hand and
explained on the page that uses it.

| Diagram | Shows | Used in |
|---|---|---|
| [overview.svg](diagrams/overview.svg) | The vault, both graphs and the agent, and who writes what | [README](../README.md), this page |
| [crates.svg](diagrams/crates.svg) | Every crate and what it depends on | [architecture.md](architecture.md#crates) |
| [indexing.svg](diagrams/indexing.svg) | `monk index`: scan, resolve, compare, write, afterwards | [architecture.md](architecture.md#indexing-monk-index) |
| [write-path.svg](diagrams/write-path.svg) | The one path every write to the vault takes | [architecture.md](architecture.md#writing-notes-monk_vaultedit) |
| [relate-transport.svg](diagrams/relate-transport.svg) | One writer per store, `relate serve`, read-only snapshots | [architecture.md](architecture.md#one-writer-per-store) |
| [agent-turn.svg](diagrams/agent-turn.svg) | One agent turn, with the approval step | [agent.md](agent.md#a-turn-step-by-step), [architecture.md](architecture.md#agent-turn) |
| [storage-tiers.svg](diagrams/storage-tiers.svg) | Vault, harness graph and long-term memory side by side | [storage-tiers.md](storage-tiers.md) |
| [monk-folder.svg](diagrams/monk-folder.svg) | What is in `.monk/`, what syncs and what stays local | [storage-tiers.md](storage-tiers.md#whats-in-monk) |
| [harness-schema.svg](diagrams/harness-schema.svg) | Labels and relationships in `.monk/graph` | [data-model.md](data-model.md) |
| [promotion.svg](diagrams/promotion.svg) | `monk promote` into the memory store, recall, and the Neo4j backup | [memory.md](memory.md) |
| [git-pull.svg](diagrams/git-pull.svg) | A reviewed `monk git pull` | [cli.md](cli.md#monk-git--built-in-git) |
| [app.svg](diagrams/app.svg) | How the desktop app is layered, and what its page may load | [app.md](app.md) |

To change one, see [development.md](development.md#diagrams).
