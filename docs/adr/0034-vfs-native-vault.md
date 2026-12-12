# 0034. The vault as a live, writable graph (VFS-native mode)

- Status: Accepted (2026-12-12)
- Date: 2026-12-12

## Context

The harness graph is derived from the vault
([ADR 0001](0001-markdown-is-the-source-of-truth.md)), but until now it was
a batch export in three ways:

- **Updates.** Every save, watcher batch or approval re-scanned and re-synced
  the whole vault. One edited note took 1.2 s to reach a 10k-note graph.
- **Granularity.** It stopped at the note: headings were not nodes, links had
  no position, and `[[Note#Heading]]` was only an edge property.
- **Writes.** It was read-only from the graph side. `monk query --write`
  changed the graph directly, and the next `monk index` wiped the change.

Logseq's DB version answers this by leaving files for a database. Monk keeps
the files. The vault should behave like a Cypher database that is always
open: headings and links become nodes and edges when a file changes, Cypher
writes become file edits, and renames keep every link true.

Relate offers three building blocks. None fits as it is:

- **Its Markdown codec** (`--snapshot-format markdown`) makes the engine
  own the files. On the first writable open it adds `type` and `name` to
  every note, sorts the keys, and writes `index.md` and `log.md`. It refuses
  hand edits while a process holds the vault. It reads only links in the
  frontmatter, not the body's wikilinks, headings or tags. An Obsidian vault
  would not survive that.
- **`fs-to-graph`** is a one-shot directory walk. It produces `Folder`,
  `File` and `CONTAINS`, with no Markdown semantics.
- **`Database::open_vfs`** in the `relate` crate runs the engine in-process
  on a caller-supplied file system. That would reverse
  [ADR 0014](0014-relate-transport.md) and
  [ADR 0017](0017-distribution-and-the-relate-dependency.md): Monk never
  opens a database inside its own process. It is also a byte-level storage
  layer, not a Markdown one.

## Decision

The adapter lives in Monk (`monk-graph/src/vfs/`). It still drives the
`relate` binary or `relate serve`.

1. **Live projection, per file.** The parsed vault is kept in memory:
   notes, resolver and attachment index. Each watcher batch, save or
   approved write is projected as a per-file upsert or delete, in one
   transaction. Only the notes whose link resolution can change are
   touched.
2. **A finer projection.** Headings are nodes:
   `(:Note)-[:HAS_HEADING]->(:Heading)`, with `PARENT` edges for the
   outline. Heading and block links also reach their exact target
   (`REFERS_TO`). Links carry their line and enclosing section.
3. **Cypher writes become reviewed file edits.**
   1. A write runs inside a transaction that is always rolled back: over
      HTTP, `/tx` then `DELETE`; through a process, a script with no
      `.commit`.
   2. Inside that transaction, the "before" state is stamped on every
      element (its key list, a copy of each value, and a probe node
      listing element ids). After the write, the created, changed and
      deleted elements are read back.
   3. The delta is mapped through a **closed round-trip table**
      ([vfs.md](../vfs.md)) onto `Patch` and `FileOp`s. These are
      reviewed and applied by `monk-vault/src/edit.rs` like any other edit
      ([ADR 0005](0005-vault-edits-are-reviewed-patches.md)).
   4. The watcher re-projects the edited files. The graph converges from
      the files, never from the write.
4. **Writes that do not round-trip are refused, with reasons.** If any part
   of a write cannot be expressed in Markdown, nothing is written: no
   overlay, no partial plan. Examples are a derived property
   (`word_count`, `hash`), a `Date` node or an extra label on a note.
   Writes to the agent's own labels (`Entity`, `Observation`, `Session`)
   are not projections. They commit to the graph as before
   ([ADR 0013](0013-working-memory-storage.md)). A write that mixes both
   kinds is refused.
5. **Consistency is the engine's job.** Renaming a note or a heading
   rewrites every link that reaches it. This holds from the CLI, the app,
   the agent and a Cypher `SET`, because all of them call one planner
   (`monk-vault/src/refactor.rs`). A rename made outside Monk is noticed by
   the projector, which queues a "fix links" proposal for review.

## Consequences

- Graph freshness is bounded by one file's work, not the vault's size.
  `monk index` from an empty store must still produce the same graph, and a
  test checks the two are equal.
- Cypher is now a way to edit notes, under the same review as every other
  write. Because the table is closed, a query and a file never disagree
  for long.
- A dry run stamps every element of the harness graph inside a
  transaction. On the 10k-note benchmark vault that costs about 2.6 s
  through a process (measured 2026-12-12, Relate 1.6.0). That is acceptable
  for a reviewed write, but not for keystrokes. Stamping only the labels
  the write can reach is the optimisation to make first.
- The spike found two Relate limits that shape the design:
  - a map cannot be a property value, so the "before" state is stamped
    key by key;
  - `WITH <list> OPTIONAL MATCH ()-[r]->()` is very slow (25 s on
    70k edges), so the probe is built in separate statements.
- Relate's Markdown codec stays unused for vaults
  ([storage-tiers.md](../storage-tiers.md)).
