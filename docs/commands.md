# Commands

Every `monk` command on one page, grouped by job, with its most used flags.
The full reference, with every flag, its default and an example for each, is
[cli.md](cli.md).

Commands that change your notes show what they would do first. Add `--apply`
to write it. `--dismiss` (on `suggest-links` and `bridges`) is the
exception: it writes only Monk's own state, at once.

## Set up and index

| Command | What it does |
|---|---|
| `monk init [PATH] [--preset research]` | Make a folder a Monk vault (creates `.monk/`), optionally with a type pack |
| `monk index [--full]` | Scan the vault and update the harness graph incrementally (`--full` rewrites everything, e.g. after an upgrade) |
| `monk watch [--debounce MS]` | Index, then re-index automatically as you edit notes |
| `monk stats` | Notes, tags, links, missing links |
| `monk doctor` | Check `relate`, the vault, long-term memory and its Neo4j backup, the embedding model, and the agent's model server and credentials |
| `monk app` | Open the desktop app on the vault ([app.md](app.md)) |

## Find and explore

| Command | What it does |
|---|---|
| `monk search <QUERY>` | Search with Obsidian's syntax (`tag:`, `path:`, `line:`, `[prop:value]`, `/regex/`, `OR`, `-`), showing matching lines; `--semantic` finds notes by meaning |
| `monk query <CYPHER> [--param K=V] [--write [--apply]]` | Raw openCypher on the harness graph, read-only by default; `--write` turns a Cypher write into reviewed file edits ([vfs.md](vfs.md)) |
| `monk links <NOTE>` | Outgoing links (including to missing notes) and backlinks |
| `monk attachments [--orphans]` | Files that are not notes, and which notes use them |
| `monk outline <NOTE>` | A note's headings as a tree |
| `monk random [--open]` | A random note |
| `monk map [NOTE] [-d DEPTH] [-f html\|mermaid\|json] [-o PATH] [--open]` | Interactive mind map and graph views (offline HTML), or a Mermaid mind map / JSON; filter by `--tag`, `--folder` or a saved `--query`; `--cites` for the citation, co-citation or coupling graph |
| `monk canvas <FILE> [-f html\|json] [-o PATH] [--open]` | What a `.canvas` shows, or the canvas as an offline page |
| `monk base <FILE> [--view V] [--block N] [-f table\|json\|csv\|svg]` | A `.base` database view, or a note's ` ```base ` block, with summaries and groups; `-f svg` draws a chart view |
| `monk chart <NOTE> [--block N] [-f table\|json\|svg] [-o FILE] [--dark]` | A note's ` ```chart ` block: its numbers, or the chart as SVG ([reports.md](reports.md)) |

## Write and organise

| Command | What it does |
|---|---|
| `monk capture [TEXT]` | Put a thought in the inbox (or today's daily note); reads stdin without TEXT |
| `monk new <TYPE> <TITLE> [--var Q=A] [--apply]` | Create a note from a type: its folder, template (with prompts) and properties; `--zettel` for a timestamped unique note |
| `monk types` | Note types (defined and in use) and their properties |
| `monk types packs` / `add <PACK> [--apply]` | Ready-made type packs (`research`: sources, claims, evidence, experiments, data, concepts; `reports`: the `Report` type) |
| `monk check` | Notes whose properties do not match their type; exit status 1 if any |
| `monk fix-links [--apply]` | Show (then, with `--apply`, write) fixes for links that use a renamed note's old name |
| `monk mv <NOTE\|PATH> <TO> [--apply]` | Move or rename a note, attachment or folder and fix every link to it |
| `monk rm <NOTE\|PATH> [--apply]` | Move a note or file to `.trash/` |
| `monk trash list` / `restore <PATH> [--to PATH] [--apply]` | What is in `.trash/`; put a file back |
| `monk history <NOTE>` | Earlier versions of a note (`.monk/history/`) |
| `monk restore <NOTE> <VERSION> [--apply]` | Put an earlier version back |
| `monk merge <INTO> <FROM> [--apply]` | Merge one note into another and point its links there |
| `monk extract <NOTE> <HEADING> [--title T] [--apply]` | Move a heading's section into a new note; its links follow |
| `monk mentions <NOTE> [--link [N,...]] [--apply]` | Where other notes name a note without linking it; turn them into links |
| `monk suggest-links [--pick N,...] [--dismiss N,...] [--apply]` | Notes alike in meaning but not linked; add the chosen links under `## Related` |

## Days and tasks

| Command | What it does |
|---|---|
| `monk today`, `monk daily\|week\|month [DATE]` | Path of the period's note, created if needed, following Obsidian's daily/periodic notes settings |
| `monk day [DATE]` | What is on a day: daily note, dated notes, tasks |
| `monk tasks [QUERY]` | Open tasks, soonest due first (`status:`, `due:`, `path:`, words) |
| `monk done <TASK> [--apply]` | Mark a task done, as a reviewed patch |

## Research

More: [research.md](research.md).

| Command | What it does |
|---|---|
| `monk import bib <FILE> [--into FOLDER] [--apply]` | Import a BibTeX, BibLaTeX or CSL-JSON library as `Source` and `Author` notes; a work the vault has only gets its empty fields filled |
| `monk cite <ID> [--apply]` | Add or fill a `Source` from a DOI, arXiv id, PubMed id or ISBN (network on this command only, cached) |
| `monk contradictions [--all]` | Claims and hypotheses whose evidence disagrees, most severe first |
| `monk provenance <NOTE>` | A claim's balance and the tree of evidence, results, datasets and sources behind it |
| `monk bridges [--min X] [--link N [--apply]] [--dismiss N]` | Alike concepts and claims in distant fields, and notes sharing a Wikidata or MeSH id; accept one as `same_as`, or dismiss it |
| `monk concepts [list]` / `lookup <NOTE> [--pick N --apply]` | Concepts with their fields and ids; find a concept's Wikidata and MeSH ids |

## Agent

More: [agent.md](agent.md).

| Command | What it does |
|---|---|
| `monk ask "<QUESTION>" [--thinking]` | Ask the agent about your notes; answers cite them, and any change waits for your approval |
| `monk report new <KIND> --folder F\|--tag T\|--base B\|--search Q\|--note N… [--title T] [--dry-run]` | Ask the agent for a briefing, study guide, FAQ, timeline, data report or literature review; it waits for your approval ([reports.md](reports.md)) |
| `monk report check <NOTE>` / `monk report list` | A report's broken citations and changed sources (exit status 1 if any); the vault's reports |
| `monk chat [--thinking]` | A conversation with the agent, saved as a session |
| `monk mcp` | Serve Monk's tools to other agents (Claude Code, ...) over MCP; their writes wait for `monk proposals review` |
| `monk proposals [review]` | Writes that MCP clients proposed: list them, or approve, edit or reject each |
| `monk eval [--only ID] [--set FILE]` | Score the agent on a fixed question set (citations, required terms, and the tools a case needs) |
| `monk model fetch` / `status` | Download the local embedding model once (30 MB, checked against pinned digests) |

## Missions and packs

More: [missions.md](missions.md), [packs.md](packs.md).

| Command | What it does |
|---|---|
| `monk mission new <TEMPLATE> <GOAL…> [--title T] [--brief B] [--seed X.rl]... [--budget-tokens N]` | Start a long multi-agent job (`book`, `screenplay`, `curriculum`, or the vault's own template), its memory seeded from packs |
| `monk mission plan <ID> [--approve] [--replan]` | The planner proposes the tasks; you read the tree and approve it |
| `monk mission run <ID> [--parallel N] [--max-tasks N] [--until TASK]` | Role sub-agents work the approved plan in parallel, with reviews and revisions; stops on the budget; run again to resume |
| `monk mission status [ID]` / `list` / `templates` / `show <ID> <TASK\|artifact:KEY>` | State and plan; every mission; the templates; a task or piece in full |
| `monk mission deliver <ID> [--task T] [--again] [--force]` | Finished pieces as `create_note` proposals for `monk proposals review` |
| `monk mission pack <ID> -o OUT.rl` | The mission's memory as a composable pack |
| `monk pack build <DIR> [-o OUT.rl]` / `check <PATH>` / `inspect <PATH>...` | Build a Relate pack from Cypher sources; check its key contract; show it and the keys packs share |
| `monk pack compose <IN.rl>... -o OUT.rl [--prefer first\|last] [--apply]` | Merge packs on their shared keys, in requirement order; a dry run until `--apply` |

## Long-term memory

More: [memory.md](memory.md).

| Command | What it does |
|---|---|
| `monk promote [SCOPE] [--tag/--folder/--id/--query] [--with-body] [--apply]` | Copy curated notes into long-term memory (a local store shared by your vaults), with provenance |
| `monk promote --suggest [-n N] [--pick 1,3 [--apply]] [--dismiss 2]` | Notes that look ready for long-term memory, and why; promote or dismiss them by number |
| `monk recall <CYPHER> [-p K=V] [-l N] [--neo4j]` | Read-only query across every vault's long-term memory (or its Neo4j backup) |
| `monk memory status` / `path` / `snapshot` | What each vault has promoted, the last backup and the schedule; where the store is; a one-file copy of it (old ones pruned) |
| `monk memory backup [--apply]` / `restore (--from-neo4j \| --from-snapshot FILE) [--apply]` | Copy long-term memory to the Neo4j backup, or bring it back from there or a snapshot (the replaced store is kept) |
| `monk memory login [--uri URI] [--user U]` | Keep the Neo4j backup's password in the OS keychain instead of the env file |

## Sync, import and share

| Command | What it does |
|---|---|
| `monk git init` / `status` / `commit [-m MSG]` / `log [NOTE]` / `restore <NOTE> <REV>` / `pull` / `push` / `sync` | Built-in git, opt-in; pulls are reviewed and written like any Monk edit |
| `monk github accounts` / `use [LOGIN] [--host H] [--clear] [--gh-default] [--identity]` | The GitHub CLI's accounts; which one this folder uses for git, gh and terminals ([github.md](github.md)) |
| `monk github repos [OWNER]` / `clone <OWNER/NAME> [DIR]` / `publish [--name N] [--public] [--apply]` | List repositories, clone one as the folder's account, or put the folder on GitHub and push |
| `monk github prs` / `issues` / `import <N\|URL> [--pr] [--apply]` | The repository's open pull requests and issues; one as a note, reviewed |
| `monk conflicts` / `resolve <COPY> --keep original\|copy\|both [--apply]` | Find and settle sync-tool conflict copies |
| `monk import dataview [--folder F] [--keep-original] [--apply]` | Rewrite ` ```dataview ` blocks as ` ```base ` blocks; what cannot be converted is listed and left alone |
| `monk import notion\|logseq\|anytype <PATH> [--into FOLDER] [--apply]` | Import another app's export: links, properties, types, journals and attachments follow |
| `monk publish [-o DIR] [--all] [--open]` | Static site (pages, backlinks, graph, search) from `publish: true` notes |
| `monk export <NOTE> [--pdf] [-o FILE] [--open] [--infographic]` | One note as a self-contained HTML page, or a PDF; `--infographic` makes a one-page summary of a report |
| `monk export --bundle DIR \| --json FILE` | All notes (or `--folder`/`--tag`) as a Markdown bundle with attachments, link-checked, or as JSON |
