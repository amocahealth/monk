# Composable Relate packs

A **pack** is a Relate store you can reuse and combine with other packs. It
might hold a concept graph for mathematics, the bible of a novel, a set of
story structures, or a mission's memory. Packs are written as readable
Cypher, built into single-file `.rl` bundles, and composed:
`a.rl + b.rl → c.rl`, merged on the keys the packs share.

Packs need no vault and no Neo4j. They are plain Relate stores, so
`relate query --database x.rl` reads any of them. The decision record is
[ADR 0032](adr/0032-composable-relate-packs.md), and the examples are in
[`examples/relate/`](../examples/relate/README.md).

## The contract

A store is a pack when it keeps these rules. `monk pack check` enforces
them.

- **Every node has a `key`**, except the `:Pack` nodes. The key is a string,
  unique across the whole pack, written `<kind>:<slug>`:
  `concept:eigenvalue`, `lesson:qm-03`, `character:mara-vell`.
- **Every node has a label with a uniqueness constraint on `key`.** That
  label is the merge key, as it is for long-term memory
  ([ADR 0029](adr/0029-relate-first-memory-neo4j-backup.md)).
- **A relationship is identified by its start key, its type and its end
  key**, plus an optional `r.key` when two relationships of one type join
  the same pair of nodes.
- **One node describes the pack:**
  `(:Pack {key: 'pack:<name>', name, version, description, requires, schema, built_with, built_at, composed_of})`.
  - `schema` holds the pack's own `CREATE … IF NOT EXISTS` statements, so
    the pack carries its schema with it.
  - A composed pack keeps every input's `:Pack` node and adds its own, with
    `composed_of`. A composed pack is therefore a valid input to another
    compose.
- **Nodes carry their provenance** in `packs`: the names of the packs they
  came from.

**Packs meet on shared keys.** When two packs both use `concept:eigenvalue`,
composing them gives one node. Keep a key's meaning the same in every pack
that uses it. A key that has no `kind:` prefix is only a warning.

Anything an agent treats as an entity (a character, a place, a concept)
also carries the `Entity` label. The mission tools then find it by name or
alias ([missions.md](missions.md)).

## Sources

A pack's source is a folder:

```
<pack>/pack.toml      name, version, description, requires
<pack>/schema.cypher  constraints and indexes, each `IF NOT EXISTS`
<pack>/data.cypher    the data: MERGE and CREATE statements
```

```toml
name = "quantum-physics"
version = "1.0"
description = "Introduction to quantum mechanics: concepts, lessons, exercises"
requires = ["math-foundations@>=1"]
# schema = "schema.cypher"   # the defaults
# data = ["data.cypher"]
```

A requirement is written `name`, `name@1` or `name@>=1.2`.

Statements are separated by `;`. A `;` inside a string or a comment does
not split a statement. Dot-commands such as `.begin` are refused, with the
line they are on.

The `.rl` files are not committed to git. They are built from these
sources, and a test checks that every example builds.

## Commands

| Command | What it does |
|---|---|
| `monk pack build <DIR> [-o OUT.rl] [--force]` | Run the schema, then the data, in a fresh store; write the `:Pack` node; check the contract; write the bundle (default `<name>.rl`) |
| `monk pack check <PATH>` | Check a `.rl` bundle, a store directory or a source folder (a folder is built first, in a temporary place) |
| `monk pack inspect <PATH>...` | Packs, counts by label and type, schema; given several, the keys they share |
| `monk pack compose <IN.rl>... -o OUT.rl [--prefer first\|last] [--name N] [--version V] [--description D] [--force] [--apply]` | Plan a compose (a dry run), then write it with `--apply` |

None of these needs a vault. Inside one, they use its `[graph] relate_bin`.

### How a compose works

1. **Read every input**, read-only. An input without a `:Pack` node is
   refused; `monk pack check` says why.
2. **Resolve the requirements.** A missing or too old requirement is an
   error that names it. Inputs are applied in topological order, with ties
   kept in the order you gave them. A composed input satisfies its own
   requirements.
3. **Merge in memory.** Nodes merge by `key`; their labels and `packs` are
   united. Relationships merge by `(a, type, b, r.key)`.
4. **Report the plan:** the order, the counts, the nodes and relationships
   found in more than one input, and the **conflicts**. A conflict is the
   same key and property with different values in different packs.
   `--prefer last` (the default) keeps the later pack's value, and
   `--prefer first` keeps the earlier one.
5. **Write, with `--apply`:**
   - run the union of the schema statements in a fresh store;
   - write the nodes, then the relationships, in one transaction;
   - write the `:Pack` nodes, the composite's own included;
   - check the contract;
   - write the bundle.

   Nothing is written at `-o` unless every step succeeds. An existing
   output needs `--force`.

Composing is **order-independent** for packs that do not conflict,
**closed** (`compose(compose(a, b), c)` equals `compose(a, b, c)`), and
**idempotent** (composing a pack with itself changes nothing). The tests
check all three.

Every statement takes its values, labels and relationship types as
parameters (`MERGE (x:$(n.label) {key: n.key})`). Nothing is pasted into
Cypher.

### Typed values

Typed values survive a compose: dates, datetimes, local datetimes and
times, durations, points, and `FLOAT32`/`FLOAT64` vectors.

There is one limit: a **list** of temporal values is copied as a list of
strings.

## Example

```bash
monk pack build examples/relate/math-foundations -o /tmp/m.rl
monk pack build examples/relate/quantum-physics -o /tmp/q.rl
monk pack build examples/relate/university-program -o /tmp/u.rl
monk pack compose /tmp/u.rl /tmp/q.rl /tmp/m.rl -o /tmp/all.rl            # the plan
monk pack compose /tmp/u.rl /tmp/q.rl /tmp/m.rl -o /tmp/all.rl --apply    # the bundle

relate query --database /tmp/all.rl --read-only --mode table \
  "MATCH p = (:Concept {key: 'concept:qubit'})-[:REQUIRES*]->(:Concept {key: 'concept:set'})
   RETURN [n IN nodes(p) | n.key] AS chain LIMIT 1"
```

The prerequisite chain runs from the quantum pack into the maths pack. It
exists only after composing.

## Missions and packs

- **A mission starts from packs.** `monk mission new … --seed a.rl --seed b.rl`
  composes them into the mission's memory.
- **A mission's memory is itself a pack.** `monk mission pack <id> -o book.rl`
  exports it, and it composes like any other
  ([missions.md](missions.md)).
