# Configuration

Per-vault settings live in `<vault>/.monk/config.toml`. Every key has a
default, so the file can be empty. Unknown keys are an error, so a typo fails
loudly. Relative paths are relative to the vault root.

```toml
[graph]
relate_bin = "relate"        # name on PATH, or an absolute path
path = ".monk/graph"         # Relate store directory

[neo4j]
enabled = false              # phase 2: long-term memory
env_file = ".monk/neo4j.env" # NEO4J_URI / NEO4J_USERNAME / NEO4J_PASSWORD / NEO4J_DATABASE

[agent]                      # phase 3
model = "claude-opus-5-5"
effort = "high"              # low | medium | high | xhigh | max
confirm_writes = true        # false skips approval for `remember` only

[history]                    # earlier note versions in .monk/history/ (ADR 0008)
keep_days = 30               # keep every version this long, then one per note per day
max_mb = 500                 # size cap; the oldest go first, a note's newest stays

[app]                        # the desktop app, `monk capture` and `monk daily`
inbox = "Inbox"              # where captures go as new notes
capture = "note"             # note: a new note per capture | daily: a line in today's daily note
daily_folder = "Daily"       # daily notes, YYYY-MM-DD.md
templates = "Templates"      # offered by the / menu; Daily.md is the daily-note template
capture_hotkey = "CmdOrCtrl+Alt+Space"  # not used yet (phase 4); bind `monk capture` to a system shortcut
```

## Environment variables

| Variable | Used by | Meaning |
|---|---|---|
| `MONK_VAULT` | CLI | Vault root, the same as `--vault` |
| `ANTHROPIC_API_KEY` | agent | Claude API key |
| `ANTHROPIC_AUTH_TOKEN` | agent | Bearer token instead of a key |
| `NEO4J_PASSWORD` | `docker compose` | Password for the local Neo4j container |

## Secrets

- `.monk/neo4j.env` and `.env` are git-ignored: `monk init` writes
  `.monk/.gitignore`, and the repo `.gitignore` covers `*.env`.
- Neo4j credentials never go in `config.toml`. That file is meant to be
  committed with the vault.
- Start from [`.env.example`](../.env.example).

## Neo4j env file

The format `relate push --to` reads, and Monk reads too:

```dotenv
NEO4J_URI=bolt://127.0.0.1:7687
NEO4J_USERNAME=neo4j
NEO4J_PASSWORD=...
NEO4J_DATABASE=neo4j
```

Keep Neo4j on loopback. `docker-compose.yml` binds `127.0.0.1` only.
