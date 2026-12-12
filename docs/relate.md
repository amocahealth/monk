# How Monk uses Relate

[Relate](https://relatedb.ai) is the embedded openCypher database behind
both of Monk's graphs. This page says which form of store Monk uses, how it
reaches the store, and why. What the stores hold:
[storage-tiers.md](storage-tiers.md); their schema:
[data-model.md](data-model.md).

## Store forms

Relate opens a store in one of three forms:

- a **directory**: a write-ahead log plus snapshot files;
- a single-file **`.rl` bundle**;
- **`:memory:`**, with nothing on disk.

| Form | What Monk uses it for | Where |
|---|---|---|
| Directory | The live stores: the harness graph, long-term memory, and each mission's store | `<vault>/.monk/graph` (`[graph] path`), `<data dir>/memory/graph` (`[memory] store`) and `<vault>/.monk/missions/<id>/graph` |
| `.rl` bundle | Copies and packs: `monk memory snapshot` runs `relate clone` into one file; `monk pack build` and `compose` write packs ([packs.md](packs.md)); `monk mission pack` exports a mission's memory | `<data dir>/memory/snapshots/<stamp>.rl`; wherever `-o` says |
| `:memory:` | Not used | |

A directory store holds `manifest.json`, `nodes/`, `relationships/` and
`wal/`. Monk passes no `--durability-mode`, so Relate's default, `full`,
applies: each committed write is in the WAL before Relate reports it done.

## Processes

Monk never opens a database inside its own process. It runs the `relate`
binary in one of two ways:

- one `relate query` per call; or
- when the desktop app or `monk watch` owns the harness graph, one
  `relate serve` that the other processes reach over HTTP on loopback.

Only one process may write to a store at a time. Exit code 5 (`conflict`)
means another process holds it. Queries that you or the agent type open the
store `--read-only`. More: [architecture.md](architecture.md#one-writer-per-store),
[ADR 0014](adr/0014-relate-transport.md).

## Restore

`monk memory restore` pulls from Neo4j into a new directory beside the
memory store, then swaps it in. The old store is kept as
`graph.before-restore-<stamp>` ([memory.md](memory.md)).
