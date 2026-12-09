# 0013. Agent working memory lives in the harness graph, backed by a log

- Status: Accepted
- Date: 2026-12-08

## Context

The agent (phase 3) keeps working memory: sessions, the entities it found
and the observations it made about them, each tied to the notes they came
from. Two places could hold it:

1. The vault's Relate store (`.monk/graph`), under labels `monk index`
   never touches (`Session`, `Entity`, `Observation`).
2. A second Relate store (`.monk/agent/graph`) of its own.

Forces:

- **Queries cross the line.** "What do my notes about X say, and what did
  the agent conclude about X?" joins `Note` to `Entity` and `Observation`.
  Relate queries one store at a time, so a second store means two queries
  joined by hand, and no `graph_query` that spans both.
- **One writer per store.** The agent writes working memory only when the
  user approves a `remember`, at the end of a turn. A sync (`monk watch`,
  the app) holds the writer for well under a second. Sharing the store
  costs a retry at worst, which `index_vault` already does for `conflict`.
- **The vault projection must stay rebuildable** (CLAUDE.md, ADR 0002):
  `rm -rf .monk/graph && monk index` rebuilds `Note`, `Tag`, `LINKS_TO`, ...
  exactly. Working memory is not derived from the vault, so deleting the
  store would lose it.
- **Renames.** Sync keeps a renamed note's node (`sync.rs`), so edges into a `Note` survive renames; a removed note's
  edges go with it.

## Decision

Working memory lives in the vault's harness graph under its own labels
(`Session`, `Entity`, `Observation`; `MENTIONS`, `ABOUT`, `FROM`), with
uniqueness constraints in `schema.rs`. `monk index` never writes or deletes
those labels.

Every approved `remember` is also appended, as one JSON line, to
`.monk/agent/memory.jsonl`, and every session's transcript to
`.monk/agent/sessions/<id>.jsonl`. These logs are the durable record. When
`monk index` finds a graph with no working memory but a non-empty log (a
deleted or rebuilt store), it replays the log, so the rebuild rule holds for
the whole graph: vault plus logs rebuild it.

Observations keep the ids of the notes they came from as a property
(`note_ids`) as well as `FROM` edges, so provenance survives the note's
removal from the vault.

## Consequences

- One `graph_query` can read notes and working memory together.
- `.monk/agent/` must be kept with the vault if the user wants the agent's
  memory to follow it (it is not git-ignored; the user decides).
- The logs only grow. Forgetting is a later feature (a tombstone line the
  replay honours), not a file edit.
- A second store remains possible later: the log format does not depend on
  where it is replayed.
