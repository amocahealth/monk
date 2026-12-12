# Long-term memory

Long-term memory outlives any one vault. You choose which notes go there
(*promotion*), and you or the agent read it back (*recall*). It is a local
Relate store shared by all your vaults, the **memory store**. It needs no
server and no setup. Neo4j is optional: a backup, usually on another
machine, that you copy the memory store to and can restore from. Why it is
built this way: [storage-tiers.md](storage-tiers.md),
[ADR 0029](adr/0029-relate-first-memory-neo4j-backup.md).

![Promotion and recall: each named vault promotes a scope of notes into the memory store, a Relate store in the user's data folder, where note keys name the vault and entity keys do not, so vaults meet on shared entities; monk recall and the agent read it read-only; monk memory backup copies it to an optional Neo4j with relate push, and restore pulls it back.](diagrams/promotion.svg)

## Where it lives

`<data dir>/memory/graph`. The data folder is `$MONK_DATA_DIR`, else
`$XDG_DATA_HOME/monk`, `~/.local/share/monk` on Linux,
`~/Library/Application Support/monk` on macOS, `%LOCALAPPDATA%\monk` on
Windows. `monk memory path` prints it. `[memory] store` moves it (a relative
path is taken from `<data dir>/memory`).

Give every vault its own name in memory:

```toml
[memory]
vault = "work"          # this vault's name in memory; default: its folder name
```

Two vaults promoting under one name would each archive the other's notes as
"gone".

`monk memory status` shows what each vault has promoted and when the store
was last backed up. `monk doctor` shows the store and the backup.

## Promote

```bash
monk promote --tag evergreen            # what would change
monk promote --tag evergreen --apply    # write it
```

A scope selects notes by tag (nested tags included), folder (`/` is every
note), id, or a saved query from `[queries]` that returns note ids as `id`.
A note matching any of them is promoted. Name the scopes you reuse:

```toml
[memory.scopes.evergreen]
tags = ["evergreen"]
folders = ["People", "Projects"]
queries = ["decisions"]        # a name in [queries]
bodies = false                 # unset: follows [memory] bodies
```

```bash
monk promote evergreen --apply
```

**Bodies stay in the vault** unless `[memory] bodies`, the scope's `bodies`
or `--with-body` says otherwise. Without them, a note promotes its title,
path, type, tags, aliases, outline (its headings, as `## Plot`), properties
(as a JSON string) and links.

What a promotion writes:

```text
(:Note {key: "<vault>:<id>", vault, source_id, path, title, type, tags,
        aliases, outline, properties, updated_at, promoted_at, [body],
        [archived_at]})
(:Entity {key, kind, name})     one per typed note (`type: Person`)
(:Tag {name})
(:Note)-[:ABOUT]->(:Entity)     the typed note itself
(:Note)-[:MENTIONS]->(:Entity)  a link to a typed note
(:Note)-[:LINKS_TO]->(:Note)    a link between two promoted notes
(:Note)-[:TAGGED]->(:Tag)
```

How it behaves:

- **One transaction.** A promotion applies whole or not at all. If another
  process is writing the store, it waits and tries again.
- **Idempotent.** Promoting the same notes again changes nothing. Notes are
  replaced whole; entities and tags, which vaults share, only gain
  properties.
- **Newer wins.** `updated_at` is the note file's modification time; a
  stored copy that is strictly newer is kept, and the dry run says so.
- **Never deletes a note.** A promoted note that is no longer in the vault
  gets `archived_at` (the time of the promotion that noticed) and stays.
  Promoting it again clears it. Links a promoted note no longer has are
  removed.
- **Entities meet across vaults.** An entity's key is `<type>:<title>`
  lower-cased (`person:frank herbert`), or the note's `entity_key` property.
  The same person in your work and home vaults is one node, with notes from
  both pointing at it.

### Suggestions

Nothing is promoted by default. `monk promote --suggest` lists notes that
look ready for long-term memory, scored from what the vault already says,
and the user picks:

```bash
monk promote --suggest              # numbered, with the reasons
#   1. Projects/Monk (7.0): 5 backlink(s), linked from 5 folders
#   2. Books/Dune (5.0): 2 backlink(s), linked from 2 folders, type Book
monk promote --suggest --pick 1,2           # the usual dry run for those notes
monk promote --suggest --pick 1,2 --apply   # promote them
monk promote --suggest --dismiss 2          # keep it off later lists
```

A note scores for its backlinks (up to a cap), being linked from more than
one top-level folder, being unchanged for a while, its length and having a
`type:`; `[memory.suggest]` sets the weights
([configuration.md](configuration.md)). Notes this vault has promoted, and
dismissed ones (`dismissed.json` beside the store), are left out.

### In the app

The command palette's **Promote this note to long-term memory** shows the
dry run for the open note (new, updated, or kept because the copy in memory
is newer, and whether its body goes) and promotes it on **Promote**.
**Settings › Memory** shows the store, each vault's counts, the backup, the
schedule and the snapshots, with **Back up now**, **Make a snapshot** and
**Open the store's folder**, and the `[memory]` keys below them.

## Recall

```bash
monk recall 'MATCH (n:Note)-[:MENTIONS]->(e:Entity {key: $k})
             RETURN n.vault AS vault, n.source_id AS id' -p 'k=person:frank herbert'
```

Rows print as JSON lines. Recall opens the store read-only, so it refuses
any write. It stops at `[memory] row_limit` rows (`--limit` to change) and
gives up after `[memory] timeout_secs`. `-p name=value` passes a parameter;
the value is read as JSON when it parses (`-p n=3`, `-p 'ids=["a","b"]'`).
`--neo4j` asks the backup instead.

The agent's `recall` tool (in `monk ask`, `monk chat`, the app and
`monk mcp`) reads the same store, read-only.

### Queries worth keeping

```cypher
// What connects my vaults: entities more than one vault mentions
MATCH (n:Note)-[:ABOUT|MENTIONS]->(e:Entity)
WITH e, collect(DISTINCT n.vault) AS vaults WHERE size(vaults) > 1
RETURN e.key, vaults

// Everything about one entity, with where it came from
MATCH (n:Note)-[r:ABOUT|MENTIONS]->(:Entity {key: $k})
RETURN n.vault, n.source_id, type(r), n.updated_at ORDER BY n.updated_at DESC

// Notes that left their vault
MATCH (n:Note) WHERE n.archived_at IS NOT NULL
RETURN n.vault, n.source_id, n.archived_at

// Full-text over promoted titles (and bodies, when promoted)
CALL db.index.fulltext.queryNodes('monk_note_text', $q) YIELD node, score
RETURN node.key, score ORDER BY score DESC LIMIT 20
```

## Snapshots

```bash
monk memory snapshot        # → snapshots/<time>.rl next to the store (<data dir>/memory/snapshots/ by default)
```

A snapshot is a `relate clone` of the store in one file, which `relate`
opens like a store (`relate query --database <file>.rl --read-only ...`).
Take one before large promotions. The store itself is curated and cannot be
rebuilt from any one vault. Each new snapshot removes all but the newest
`[memory] keep_snapshots` (10).

```bash
monk memory restore --from-snapshot <data dir>/memory/snapshots/<time>.rl            # what it holds
monk memory restore --from-snapshot <data dir>/memory/snapshots/<time>.rl --apply    # replace the store
```

A restore from a snapshot works like one from Neo4j (below): a new store
beside the current one, checked against the constraints, put in place only
with `--apply`, and the replaced store kept.

### Scheduled backups

```toml
[memory]
backup_every_hours = 24   # 0: off
keep_snapshots = 10
```

While `monk watch` or the app runs, they check every ten minutes whether a
backup is due. It goes to Neo4j when a backup is set up (`[neo4j]
enabled`), else it is a snapshot. The time is recorded in `schedule.json`
beside the store, and a lock (`graph.schedule.lock`) keeps two processes
from backing up at once. `monk memory status` and Settings › Memory show
the next run.

## Back up to Neo4j (optional)

A Neo4j **2026.x** server is needed: `relate push` writes with the Query
API's `application/vnd.neo4j.query.v1.2` format, which Neo4j 5.26 and
2025.x reject with HTTP 415. Aura and self-hosted servers both work.

1. Put the server's address and credentials in `<data dir>/memory/neo4j.env`,
   which every vault shares (or in a vault's `[neo4j] env_file`, by default
   `.monk/neo4j.env`, which wins for that vault). See `.env.example`:

   ```bash
   NEO4J_URI=neo4j+s://memory.example.org      # TLS for another machine
   NEO4J_USERNAME=neo4j
   NEO4J_PASSWORD=...
   NEO4J_DATABASE=neo4j
   ```

   Or keep the password out of the file, in the OS keychain:

   ```bash
   monk memory login --uri neo4j+s://memory.example.org --user neo4j
   ```

   It reads the password from standard input (not shown at a terminal),
   saves it in the keychain as `neo4j-backup:<host>`, and writes only
   `NEO4J_URI` and `NEO4J_USERNAME` to the env file (removing a password
   that was there). The password is looked up in this order:
   `NEO4J_PASSWORD` in the environment, then the env file, then the
   keychain. `monk memory status` and Settings › Memory say which one is
   used.

2. Turn it on in the vault you back up from:

   ```toml
   [neo4j]
   enabled = true
   ```

3. Back up:

   ```bash
   monk memory backup            # relate push's plan
   monk memory backup --apply    # push; the time is recorded beside the store
   ```

The backup pushes the whole memory store. Notes are replaced whole (newer
wins); entities and tags only gain properties; the relationships the pushed
notes no longer have are removed. Nothing else is deleted in Neo4j.

**Transport.** A Neo4j on another machine is reached only over TLS
(`neo4j+s://`, `bolt+s://`, `https://`). Plaintext (`bolt://`, `neo4j://`,
`http://`) works only on this machine. `[memory] allow_remote = false`
keeps the backup on this machine. Monk talks to Neo4j over its HTTP Query
API: `bolt://host:7687` maps to `http://host:7474` (`bolt+s` to
`https://host:7473`); with other ports, set `NEO4J_HTTP_URI` to the Query
API's address.

### Restore

```bash
monk memory restore --from-neo4j            # what Neo4j holds, beside what the store holds
monk memory restore --from-neo4j --apply    # replace the store
```

The restore pulls `Note`, `Entity` and `Tag` with their relationships into a
new store beside the current one (`relate pull`), checks it against the
uniqueness constraints, and only with `--apply` puts it in place. The store
it replaces is kept as `graph.before-restore-<time>`.

### Moving from a local Neo4j (before ADR 0029)

Promotions used to go straight into a local Neo4j. To bring that memory
into the memory store, keep the old `[neo4j]` settings and run
`monk memory restore --from-neo4j --apply` once. After that, the Neo4j can
stay as the backup, or be replaced by a remote one.

### Neo4j Browser and Bloom, on the backup

- Browser (`https://<server>:7473`, or `http://127.0.0.1:7474` locally):
  `:schema` shows the three `monk_*` constraints.
  `MATCH p=(:Note)-[:MENTIONS]->(:Entity) RETURN p LIMIT 100` draws the
  people and things your notes talk about.
- In a result, click the `Note` label and set its caption to `title`;
  return `n.vault` alongside to see which vault each note came from.
- Bloom (Neo4j Desktop or Aura): a perspective with `Note`, `Entity` and
  `Tag`, searching `Entity.name` and `Note.title`, makes a good map of
  long-term memory. Bloom is not in the community Docker image.
- Treat the backup as read-only: edit notes in the vault, promote, back up
  again. Hand edits in Neo4j are overwritten by the next backup.

### A local Neo4j for trying it out

`docker compose up -d` in this repository starts `neo4j:2026.10-community`
on `127.0.0.1` (set `NEO4J_PASSWORD` in `.env` first). It is what the
backup tests use (`MONK_TEST_NEO4J_ENV=<env file> cargo test -p
monk-memory`); for real backups, use a server on another machine.
