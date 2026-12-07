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

## `monk watch [--debounce MS]`

Indexes once, then keeps the harness graph current while you write: after every
burst of changes it re-scans the vault and syncs, with the same incremental,
transactional sync as `monk index`. Stop it with Ctrl-C. A sync that is
interrupted rolls back.

```
indexed 5 notes: 5 added, 0 updated, 0 unchanged, 0 removed
watching /home/me/notes (debounce 500 ms, Ctrl-C to stop)
Projects/Monk.md: 0 added, 1 updated, 0 removed (5 notes, 62 ms)
Spaced Repetition.md: 1 added, 0 updated, 0 removed (6 notes, 82 ms)
```

- **Debounce:** a batch closes once no change has arrived for `--debounce` ms
  (default 500). During a continuous stream of changes, such as a
  `git checkout` or a sync client, it closes after 5 s anyway, so the graph
  never falls far behind.
- **What wakes it:** creating, writing, renaming or deleting a `.md` file, and
  creating, moving or deleting a folder. Writes under `.monk/`, `.git/`,
  `.obsidian/`, `.trash/` and `node_modules/`, editor lock and backup files
  (`.#x.md`, `x.md~`), attachments and metadata-only changes (`touch`) are
  ignored. Saving a file without changing its content prints nothing.
- **Errors don't stop it.** If another process holds the graph store, the sync
  retries 3 times. If it still fails, the error is printed and the next change
  tries again.
- **A rename shows as one note added and one removed**, because ids are paths.
  Rename tracking is planned.
- **Large vaults on Linux:** each folder uses one inotify watch. If `watch`
  fails to start with a watch-limit error, raise the limit:
  `sudo sysctl fs.inotify.max_user_watches=524288`.

## `monk links <NOTE>`

`NOTE` can be an id (`Projects/Monk`), a title or a file name; matching is
case-insensitive. The command prints outgoing links (`(missing)` marks targets
with no note) and backlinks.

## `monk map [NOTE] [-d DEPTH] [--tags] [-f html|mermaid|json] [-o PATH] [--open]`

Draws your notes as a **mind map** and as a **graph**. With `NOTE`, the map
covers everything within `--depth` links of that note (default 2, max 5),
following links in both directions. Without it, the map covers the most
connected notes of the whole vault. `--limit` (default 300) caps the number of
notes; when it cuts, the closest notes are kept and the command says so.
`--tags` adds a node for each tag.

```bash
monk map "Second Brain"            # -> .monk/views/second-brain.html
monk map "Second Brain" --open     # ...and open it in your browser
monk map --tags -o ~/vault-map.html
monk map Monk -d 1 -f mermaid      # paste into a note; Obsidian renders it
monk map Monk -f json | jq '.nodes | length'
```

**HTML** (default): one self-contained file. It loads nothing from the network,
and a Content-Security-Policy enforces that, because it holds your note titles
and links. It is written to `.monk/views/<note>.html` (git-ignored) unless you
pass `-o`.

| View | What you see |
|---|---|
| Mind map | A radial tree: the note in the middle, each ring one link further out. Dashed lines are cross-links outside the tree (toggle them). The *Depth* slider collapses outer rings; `+N` marks hidden children |
| Graph | Force-directed layout of the same notes and every link between them; drag nodes to rearrange |

In both views: colour shows a note's first tag; hollow dashed circles are
missing notes (linked but not written yet). Click a node for details (tags,
links in and out, *Open file*). Double-click a node, or use *Center here*, to
re-center the mind map on it. Scroll to zoom and drag to pan. Keys: `m`/`g`
switch views, `/` searches (Enter jumps to the first match), `f` fits the map
to the screen, `Esc` clears the selection.

**Mermaid** (`-f mermaid`): a `mindmap` block. A mind map is a tree, so only
the shortest-path tree from the note is drawn. Cross-links are dropped, and
characters Mermaid can't hold (brackets, quotes, `#`) are removed from labels.
Missing notes are drawn as clouds, tags as hexagons. Without `NOTE`, the root is
the vault's name. Monk prints the block and never writes it into a note; paste
it where you want it.

**JSON** (`-f json`): `{center, nodes: [{key, label, kind, path, tags, depth}],
edges: [{from, to, kind}], truncated}`. Node keys are the note id, `?name` for
missing notes and `#name` for tags.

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
Relate's code: `validation_error`, `conflict` (another process is writing;
`index` and `watch` retry it 3 times first), `timeout`.

## Planned

`monk ask`, `monk chat`, `monk mcp` (phase 3); `monk promote`, `monk recall`
(phase 2). See [PLAN.md](../PLAN.md).
