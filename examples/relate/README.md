# Relate packs: examples

Seven composable Relate packs, written as Cypher. Each one builds into a
single-file `.rl` bundle. Composed, they answer questions that no single
pack can. The contract and the commands are in
[docs/packs.md](../../docs/packs.md). The packs seed the mission memory
described in [docs/missions.md](../../docs/missions.md). All the content is
original.

| Pack | Holds | Requires |
|---|---|---|
| [`mission-core`](mission-core/) | Schema only: the labels of a mission store (Mission, Role, Task, Artifact, Entity, Fact, Issue, Decision), their key constraints and full-text indexes. `crates/monk-mission/src/schema.cypher` is kept equal to it | none |
| [`story-craft`](story-craft/) | Three structures (three-act, hero's journey, kishōtenketsu) with their beats in order (`NEXT`), and character archetypes | none |
| [`novel`](novel/) | The story bible of *The Lighthouse Archive*: book, parts, a nine-chapter outline, characters, places, plot threads (`SETS_UP`, `PAYS_OFF`), continuity facts, and the story-craft beats each chapter `HITS` | story-craft |
| [`screenplay`](screenplay/) | *Night Ferry*, a short film: acts, seven scenes, characters, locations, and the beats each scene hits | story-craft |
| [`math-foundations`](math-foundations/) | A prerequisite graph of 28 concepts from sets to Hilbert spaces (`REQUIRES`), and three courses (Calculus I, Linear Algebra, Mathematical Methods) with modules, lessons that `TEACH` concepts, objectives and exercises | none |
| [`quantum-physics`](quantum-physics/) | Introduction to Quantum Mechanics: 16 concepts that require maths concepts **by key**, and a ten-lesson course | math-foundations |
| [`university-program`](university-program/) | A BSc Physics programme that puts courses from both packs into semesters (`SCHEDULED_IN`, `PRECEDES`, `REQUIRES_COURSE`) | math-foundations, quantum-physics |
| [`queries/composed.cypher`](queries/composed.cypher) | Nine queries that answer only after composing. Examples: the prerequisite chain from qubit back to sets; the maths lessons due before quantum lesson 3; concepts no lesson teaches; Mara's continuity facts; beats no chapter hits | |

Each pack is a folder:

```
pack.toml       name, version, description, requires
schema.cypher   CREATE CONSTRAINT/INDEX … IF NOT EXISTS
data.cypher     MERGE/CREATE statements
```

## The key contract, in short

- Every node has a `key` of the form `<kind>:<slug>`: `concept:eigenvalue`,
  `lesson:qm-03`, `character:mara-vell`.
- Every node has a label with a uniqueness constraint on `key`.
- Packs meet on shared keys. `quantum-physics` points at
  `concept:hilbert-space` without defining it, and composing with
  `math-foundations` joins the two graphs there.
- Characters, places, concepts and archetypes also carry the `Entity` label,
  so mission sub-agents find them by name.

## Build, inspect, compose

```bash
for p in story-craft novel screenplay math-foundations quantum-physics university-program; do
  monk pack build examples/relate/$p -o /tmp/packs/$p.rl
done
monk pack inspect /tmp/packs/math-foundations.rl /tmp/packs/quantum-physics.rl   # shared keys
cd /tmp/packs
monk pack compose university-program.rl screenplay.rl novel.rl story-craft.rl \
  quantum-physics.rl math-foundations.rl -o all.rl            # the plan: order, counts, conflicts
monk pack compose university-program.rl screenplay.rl novel.rl story-craft.rl \
  quantum-physics.rl math-foundations.rl -o all.rl --apply
relate query --database all.rl --read-only --mode table < /path/to/examples/relate/queries/composed.cypher
```

The inputs can come in any order: compose sorts them by `requires`.

Plain `relate` works without Monk. It reads any built pack, and it loads
the sources into a store directly. A store loaded this way has no `:Pack`
node, so it is not yet a pack:

```bash
relate query --database /tmp/m.rl --read-only --mode table \
  "MATCH (c:Concept)-[:REQUIRES]->(p) RETURN c.key, collect(p.key) LIMIT 5"
relate query --database /tmp/math-store < examples/relate/math-foundations/schema.cypher
relate query --database /tmp/math-store < examples/relate/math-foundations/data.cypher
```

## Seed a mission

```bash
monk mission new curriculum "A first course in quantum mechanics" \
  --seed /tmp/packs/math-foundations.rl --seed /tmp/packs/quantum-physics.rl
monk mission new book "The Lighthouse Archive, written in full" \
  --seed /tmp/packs/story-craft.rl --seed /tmp/packs/novel.rl
```

A brief that names a key, such as `concept:eigenvalue` or `chapter:la-03`,
shows that node, its neighbours and its prerequisites to the sub-agent that
works on it.

## Tests

`crates/monk-graph/tests/pack.rs` builds every pack and checks it, composes
them in several orders, and runs every query in `queries/composed.cypher`.
It skips when `relate` is not on `PATH`.
