# 0032. Composable Relate packs

- Status: Accepted (2026-12-12, built)
- Date: 2026-12-12

## Context

Monk used `.rl` bundles only for `monk memory snapshot` copies. Domain
knowledge had no reusable form. Examples are a maths concept graph, a
quantum course outline, story structures, and a novel's bible. Long
missions ([ADR 0033](0033-multi-agent-missions.md)) need such knowledge as
seed memory, and they need it combined: a quantum course builds on the
maths concept graph, and a degree programme on both.

Two stores built by different people can be merged only if they agree on
what makes two nodes the same. This choice is hard to change once packs
are shared. So are three others: how a pack says what it depends on,
whether its binaries are committed, and how conflicts are settled.

## Decision

1. **A key contract.**
   - Every node except `:Pack` has a string `key`, unique across the pack,
     written `<kind>:<slug>`.
   - Every node has a label with a uniqueness constraint on `key`.
   - Relationships are identified by `(start key, type, end key, r.key?)`.
   - Packs meet on shared keys (`concept:eigenvalue`), as long-term memory
     merges on identifier keys
     ([ADR 0029](0029-relate-first-memory-neo4j-backup.md)).
2. **A pack describes itself in the store.** A `:Pack` node holds its name,
   version, requirements (`name@>=1`), its own schema statements and how it
   was built. A composed pack keeps every input's `:Pack` node and adds its
   own with `composed_of`, so composing is closed. Nodes record their packs
   in `packs`.
3. **Compose semantics.**
   - Inputs are read-only, ordered by their requirements (ties keep the
     command-line order), and merged in memory.
   - The default is a dry run that reports the plan and every conflict.
     `--prefer last|first` settles conflicts.
   - `--apply` writes a fresh store and checks it, then clones it to the
     bundle. Nothing is written at `-o` unless every step succeeds.
   - Labels, relationship types and values are all parameters; Monk never
     formats them into Cypher.
4. **Sources over binaries.** A pack's source is `pack.toml`,
   `schema.cypher` and `data.cypher`. `monk pack build` produces the `.rl`
   file. The repository commits sources only, and a test builds every
   example.
5. **Packs need nothing else.** They work with no vault, no harness graph
   and no Neo4j.

## Consequences

- Knowledge can be written once and reused: as seed memory for missions,
  in any Relate tool, and in other vaults. A mission's memory exports as a
  pack and composes like any other.
- Key discipline is now a contract. A pack that reuses a key with another
  meaning merges wrongly, and only a conflict report shows it.
  `monk pack inspect a.rl b.rl` lists the shared keys before you compose.
- Typed values survive through a `CASE` on the value's type, but lists of
  temporal values are copied as strings. That is a known limit.
- A raw Relate store with no `:Pack` node cannot be composed until it is
  exported as a pack.
- A later change may compose Relate ontologies (`relate.yaml`) alongside
  packs once that feature is stable.
