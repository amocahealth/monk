# CLI reference

```
monk [--vault PATH] <COMMAND>
```

`--vault` (or `MONK_VAULT`) picks the vault. Without it, Monk walks up from the
current directory to the nearest folder that contains `.monk/`.

## `monk init [PATH]`

Makes `PATH` (default `.`) a vault. It creates `.monk/config.toml` and
`.monk/.gitignore`. If the folder has no Markdown at the top level, it also adds
a `Welcome.md`. Running it again does nothing. Existing notes are never touched.

## `monk index`

Scans the vault and syncs the harness graph. Notes whose files haven't changed
(same BLAKE3 hash) are skipped. Links and tags are rebuilt every time. The sync
is one transaction.

```
indexed 5 notes: 1 added, 1 updated, 3 unchanged, 0 removed
11 links (1 to missing notes), 10 tag uses
```

Files that can't be read (for example, not UTF-8) are reported as warnings and
skipped.

## `monk links <NOTE>`

`NOTE` can be an id (`Projects/Monk`), a title or a file name; matching is
case-insensitive. The command prints outgoing links (`(missing)` marks targets
with no note) and backlinks.

## `monk search <TEXT> [-l N]`

Full-text search over titles and bodies, best match first, with scores.

## `monk stats`

JSON counts: `notes`, `tags`, `missing`, `links`, `missing_links`.

## `monk query <CYPHER> [--write]`

Runs one openCypher statement against the harness graph and prints one JSON
object per row. It is **read-only** unless you pass `--write`. Vault-derived
labels (`Note`, `Tag`, `Missing`) are overwritten by the next `monk index`, so
writing to them is rarely useful.

```bash
monk query "MATCH (m:Missing)<-[:LINKS_TO]-(n) RETURN m.name AS wanted, count(n) AS refs ORDER BY refs DESC LIMIT 10"
monk query "MATCH (n:Note) WHERE NOT EXISTS { (n)--() } RETURN n.id AS orphan"
```

## `monk doctor`

Checks the vault, the `relate` binary and its version, Neo4j reachability (if
enabled), and whether Claude credentials are set. Exits non-zero if any check
fails.

## Exit codes

`0` success, `1` any error (the message says which). Graph errors include
Relate's code: `validation_error`, `conflict` (another process is writing),
`timeout`.

## Planned

`monk ask`, `monk chat`, `monk mcp` (phase 3); `monk promote`, `monk recall`
(phase 2); `monk watch` (phase 1.x). See [PLAN.md](../PLAN.md).
