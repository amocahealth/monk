# Configuration

Per-vault settings live in `<vault>/.monk/config.toml`. Every key has a
default, so the file can be empty. Unknown keys are an error, so a typo fails
loudly. Relative paths are relative to the vault root.

```toml
[vault]
attachments_folder = ""      # where new attachments go, unless .obsidian/app.json says: "" or / root, ./ note's folder, ./sub, or a folder

[graph]
relate_bin = "relate"        # name on PATH (else the copy a package bundles in ../lib/monk/), or a path
path = ".monk/graph"         # Relate store directory
serve = true                 # the app and `monk watch` keep the store open in `relate serve` (ADR 0014)

[neo4j]                      # the optional backup of long-term memory (docs/memory.md, ADR 0029)
enabled = false              # a Neo4j backup is set up: `monk memory backup|restore`, `monk recall --neo4j`
env_file = ".monk/neo4j.env" # NEO4J_URI / ... ; when it does not exist: <data dir>/memory/neo4j.env

[memory]                     # `monk promote` / `monk recall` / `monk memory` (docs/memory.md)
vault = ""                   # this vault's name in memory; empty: the folder's name
store = ""                   # the memory store; empty: <data dir>/memory/graph; relative: from <data dir>/memory
allow_remote = true          # the Neo4j backup may be on another machine (over TLS only); false: this machine only
bodies = false               # promote note bodies (else titles, tags, properties, links)
row_limit = 1000             # recall returns at most this many rows
timeout_secs = 30            # a recall gives up after this long
backup_every_hours = 0       # `monk watch` and the app back up this often: to Neo4j if set up, else a snapshot; 0: off
keep_snapshots = 10          # snapshots kept, newest first; older ones are removed (0 keeps all)

[memory.suggest]             # `monk promote --suggest`: a note scores the weights of the signals it has
backlink = 1.0               # per note linking to it
max_backlinks = 10           # backlinks counted at most
folders = 2.0                # linked from more than one top-level folder
stable = 2.0                 # unchanged for stable_days
stable_days = 30
long = 1.0                   # at least min_words words
min_words = 150
typed = 1.0                  # has a type:

[memory.scopes.evergreen]    # `monk promote evergreen`; a note matching any of these
tags = ["evergreen"]         # and the tags nested under them
folders = ["People"]         # and everything below; "/" is every note
ids = []                     # note ids
queries = []                 # names in [queries] that return note ids as `id`
# bodies = true              # overrides [memory] bodies for this scope

[agent]                      # `monk ask` / `monk chat` / the app's agent panel (docs/agent.md)
provider = "auto"            # auto (Claude Code if signed in on this machine, else the Claude API; the CLI always uses the API) | claude-code (its own sign-in, e.g. a Claude subscription; ADR 0028) | anthropic (the Claude API) | local (LM Studio, Ollama; ADR 0021) | sglang (started by the app; ADR 0022)
base_url = ""                # empty: ANTHROPIC_BASE_URL or the Claude API; local: http://localhost:1234; sglang: http://127.0.0.1:30000 (always this machine)
allow_remote = false         # let a local base_url name another machine (your notes' excerpts go there)
model = "claude-opus-5-5"    # claude-code: passed if it names a Claude model; local: the server's model id (Test connection lists them); sglang: the Hugging Face model or folder it loads
effort = "high"              # low | medium | high | xhigh | max (Claude API only)
confirm_writes = true        # false skips approval for `remember` only; file edits always ask
max_tokens = 64000           # output cap per response (always streamed)
max_steps = 25               # model calls per question, tool round trips included
query_rows = 200             # rows a graph_query / recall tool call returns at most
query_timeout_secs = 10      # a graph_query tool call gives up after this long

[mission]                    # `monk mission` (docs/missions.md, ADR 0033)
max_parallel = 3             # sub-agents at once (`run --parallel` overrides)
max_tasks = 200              # most tasks a plan may hold
budget_tokens = 2000000      # a new mission's token budget (input + output + cache writes)
context_chars = 60000        # characters of memory put in front of each sub-agent
max_revisions = 1            # review and revision rounds per piece
max_steps = 40               # model calls per sub-agent run
model = ""                   # sub-agents' model; empty: [agent] model
effort = ""                  # sub-agents' effort when a role sets none; empty: [agent] effort

[sglang]                     # the SGLang server the app runs when [agent] provider = "sglang" (Linux GPU; docs/agent.md#sglang)
python = "python3"           # the Python that has SGLang: a name on PATH or a virtual environment's bin/python
tool_call_parser = ""        # --tool-call-parser; empty: picked from the model's name (qwen, llama3, deepseekv3, ...)
reasoning_parser = ""        # --reasoning-parser, e.g. qwen3 or deepseek-r1; empty: none
mem_fraction = 0.0           # --mem-fraction-static, the GPU memory share for weights and cache, 0..1; 0: SGLang's choice
context_length = 0           # --context-length; 0: the model's own
tp_size = 1                  # --tp-size, GPUs to split the model over
extra_args = []              # more launch_server arguments, as given
autostart = false            # start it when the app opens the vault

[embed]                      # semantic search and link suggestions (ADR 0012)
model = "potion-base-8M"     # the local model (`monk model fetch` once) | "hash" (lexical, no download) | "off"
model_dir = ""               # where the model files are; empty: $XDG_CACHE_HOME/monk/models/<model>
chunk_chars = 1200           # a chunk grows by paragraphs up to about this many characters
suggest_min_score = 0.8      # `monk suggest-links` threshold, 0..1 (0.5 is unrelated)

[history]                    # earlier note versions in .monk/history/ (ADR 0008)
keep_days = 30               # keep every version this long, then one per note per day
max_mb = 500                 # size cap; the oldest go first, a note's newest stays
save_interval_secs = 300     # app saves keep one version per note per 5 min (0: every save)

[git]                        # built-in git (ADR 0010); `monk git init` turns it on
enabled = false              # let Monk commit to the vault's repository
bin = "git"                  # name on PATH, or an absolute path
auto_commit_minutes = 10     # `monk watch` commits this often; 0 turns it off
auto_push = false            # push after each automatic commit (pulls are never automatic)

[github]                     # GitHub through the GitHub CLI (ADR 0036, github.md)
bin = "gh"                   # name on PATH, or an absolute path; which account a
                             # folder uses is kept in <data dir>/github.toml, not here

[publish]                    # `monk publish`
title = ""                   # site title; empty uses the vault folder's name
home = ""                    # note shown on the home page (must be published)
out = ".monk/site"           # under .monk/ or outside the vault; replaced on each run

[app]                        # the desktop app, `monk capture` and `monk daily`
inbox = "Inbox"              # where captures go as new notes
capture = "note"             # note: a new note per capture | daily: a line in today's daily note
daily_folder = "Daily"       # daily notes (unless .obsidian/daily-notes.json says otherwise)
templates = "Templates"      # offered by the / menu; Daily.md, Weekly.md, Monthly.md are the periodic-note templates
capture_hotkey = "CmdOrCtrl+Alt+Space"  # system-wide key: the app comes forward in quick capture; needs Mod or Alt; "" turns it off; read at start
tray = true                  # an icon in the system tray: quick capture, today's note, show, quit; read at start
vim = false                  # Vim keys in whole-note source mode (Ctrl+E)
snippets = []                # CSS snippets turned on, by name: .monk/snippets/<name>.css

[app.hotkeys]                # command id = key; "Mod" is Ctrl, or Cmd on macOS; "" unbinds
# "pane.outline" = "Mod+Alt+O"

[periodic]                   # `monk today/daily/week/month`, when Obsidian's settings don't say
daily_format = "YYYY-MM-DD"  # file names, in moment.js tokens
weekly_folder = ""           # empty: the daily folder
weekly_format = "gggg-[W]ww" # Sunday-first weeks; GGGG-[W]WW for ISO (Monday-first) weeks
monthly_folder = ""          # empty: the daily folder
monthly_format = "YYYY-MM"

[tasks]                      # `monk done`
done_date = true             # add `✅ YYYY-MM-DD` to a task marked done

[zettel]                     # `monk new --zettel`, unless .obsidian/zk-prefixer.json says otherwise
folder = ""                  # empty: the vault root
format = "YYYYMMDDHHmm"

[vfs]                        # the vault as a live, writable graph (docs/vfs.md, ADR 0034)
on_rename = "propose"        # links left on a name renamed outside Monk: propose a fix for review | off: only say so

[queries]                    # saved read-only Cypher, by name
reading = "MATCH (n:Note)-[:TAGGED]->(:Tag {name: 'book'}) RETURN n.id AS id"  # `monk map --query reading`
```

## Trusted folders (`trust.toml`)

Language servers run code from the folder they serve (build scripts,
procedural macros), so they start only in a folder you trust
([ADR 0026](adr/0026-projects.md)). The list is in the user's config folder,
beside `recent.json`; trusting a folder trusts what is inside it.

```toml
trusted = ["/home/me/code/app"]   # canonical paths
```

## Terminals (`terminal.toml`)

Your own terminal profiles, for every vault and project, in the same
config folder ([terminal.md](terminal.md#your-own-profiles)). Monk never
reads profiles from a vault or a project.

```toml
[[profile]]
id = "claude-plan"                 # stable id
name = "Claude Code (plan mode)"   # what menus show
program = "claude"                 # omit for your shell
args = ["--permission-mode", "plan"]
agent = true                       # offered as an agent, worth a worktree
note = "Plans before it edits"     # the menu's tooltip
```

## GitHub accounts (`github.toml`)

Which GitHub account each folder uses, in the user's data folder (not the
config folder, and never a vault). The account switcher and `monk github
use` write it; see [github.md](github.md).

```toml
[folders."/home/me/work-notes"]
host = "github.com"
login = "work-me"
```

## Code (`code.toml`)

The code editor's language servers, for every vault and project, in the
same config folder; Settings › Code edits it
([code-editor.md](code-editor.md#language-servers)). Without the file, every
server found on `PATH` is used.

```toml
servers_enabled = true                 # false: no language server starts

[servers.rust]                         # by language id
command = "/opt/rust-analyzer/bin/rust-analyzer"   # instead of PATH
args = []

[servers.rust.settings.rust-analyzer]  # what the server asks for, by section
check.command = "clippy"

[servers.python]
disabled = true                        # no server for Python
```

## Projects (the data folder)

A folder without `.monk/` opens as a project, and Monk keeps its layout,
bookmarks, history and trash in the user's data folder instead of the
folder: `projects/<hash>/` under `$MONK_DATA_DIR`, else
`$XDG_DATA_HOME/monk/`, `~/.local/share/monk/` (Linux),
`~/Library/Application Support/monk/` (macOS) or `%LOCALAPPDATA%\monk\`
(Windows). See [app.md](app.md#projects).

## Appearance (`appearance.toml`)

The desktop app's look is the same for every vault, so it is kept in the
user's config folder (`~/.config/monk/` on Linux, beside `recent.json`; see
[app.md](app.md#vaults)), not in `.monk/config.toml`. Settings › Appearance
writes it; a missing or broken file means the defaults.

```toml
theme = "marine"             # marine | classic | an installed theme's id | vault:<folder> (.obsidian/themes/)
mode = "system"              # system | light | dark
accent = ""                  # "" keeps the theme's accent; or "#rrggbb"
zoom = 1.0                   # 0.5 .. 2.0, in the app's zoom steps

[sidebar]
open = true
width = 248                  # 180 .. 480

[panel]                      # the right panel
open = true
width = 300                  # 220 .. 520
```

Installed themes are in `themes/<id>/` in the same folder, and the theme
store's cached list is `themes/community.json` ([themes.md](themes.md)).

## Environment variables

| Variable | Used by | Meaning |
|---|---|---|
| `MONK_VAULT` | CLI | Vault root, the same as `--vault` |
| `ANTHROPIC_API_KEY` | agent | Claude API key |
| `ANTHROPIC_AUTH_TOKEN` | agent | Bearer token instead of a key |
| `MONK_DATA_DIR` | CLI, app | The user's data folder (project state, long-term memory), instead of `$XDG_DATA_HOME/monk` or the platform's |
| `NEO4J_URI`, `NEO4J_USERNAME`, `NEO4J_PASSWORD`, `NEO4J_DATABASE`, `NEO4J_HTTP_URI` | memory backup | Override the Neo4j env file, key by key |
| `NEO4J_PASSWORD` | `docker compose` | Password for the local Neo4j container (tests, trying out the backup) |

## Secrets

- `.monk/neo4j.env` and `.env` are git-ignored: `monk init` writes
  `.monk/.gitignore`, and the repo `.gitignore` covers `*.env`. The shared
  `<data dir>/memory/neo4j.env` is outside every vault.
- Neo4j credentials never go in `config.toml`. That file is meant to be
  committed with the vault.
- Start from [`.env.example`](../.env.example).

## Neo4j env file

The Neo4j backup's address and credentials, in the format `relate push` and
`relate pull` read. Monk reads the vault's `[neo4j] env_file` when it
exists, else `<data dir>/memory/neo4j.env`, which every vault shares:

```dotenv
NEO4J_URI=neo4j+s://memory.example.org   # TLS for a server on another machine
NEO4J_USERNAME=neo4j
NEO4J_PASSWORD=...
NEO4J_DATABASE=neo4j
# NEO4J_HTTP_URI=https://memory.example.org:7473   # only when the Query API is not on the default port
```

The process environment overrides the file, key by key. Monk talks to
Neo4j's HTTP Query API: `bolt://host:7687` maps to `http://host:7474`,
`bolt+s://` and `neo4j+s://` to `https://host:7473`; for other ports set
`NEO4J_HTTP_URI`.

A server on another machine is reached only over TLS (`neo4j+s://`,
`bolt+s://`, `https://`); plaintext works on this machine only.
`docker-compose.yml` binds a local test server to `127.0.0.1` only.
