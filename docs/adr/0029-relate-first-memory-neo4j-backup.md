# 0029. Long-term memory is a local Relate store; Neo4j is an optional remote backup

- Status: Accepted
- Date: 2026-12-12
- Supersedes in part: [0003](0003-neo4j-for-long-term-memory.md)

## Context

[ADR 0003](0003-neo4j-for-long-term-memory.md) put long-term memory in a
local Neo4j: Docker on loopback, promotions staged in a scratch Relate store
and merged with `relate push`, recall over Neo4j's HTTP Query API. That
works, but it makes the part of Monk that spans vaults and years depend on
a server the user must install, start and keep running. Everything else in
Monk is local and embedded, and Relate already has what memory needs:
openCypher, transactions, uniqueness constraints, full-text and vector
indexes, read-only snapshots beside a writer.

What a server adds is still worth having, but as a copy rather than the
original: a backup on another machine, which survives the loss of this
one, and Neo4j's Browser and Bloom for exploring it. `relate push` copies a
store into Neo4j, `relate pull` copies a subgraph back, and `relate clone`
copies a store into one file.

## Decision

- **The memory store is a Relate store** at `[memory] store`, by default
  `<data dir>/memory/graph` (`$MONK_DATA_DIR`, `$XDG_DATA_HOME/monk`, …).
  It belongs to the user, not to a vault, so every vault promotes into the
  same one. Its schema is long-term memory's (`Note.key = <vault>:<id>`,
  `Entity.key`, `Tag.name`, their uniqueness constraints) plus a full-text
  index on `Note.title` and `Note.body`.
- **`monk promote` writes it directly**, in one transaction, with
  Neo4j-promotion's rules: newer wins on `updated_at`, notes replaced
  whole, entities and tags only gain properties, a promotion's
  relationships stamped with its `promoted_at` and stale ones removed,
  notes that left the vault archived, never deleted. A dry run reads the
  store and says what would change. A write retries while another process
  holds the store.
- **Recall reads it read-only**: `monk recall`, the agent's `recall` tool
  and `monk mcp`. No Neo4j is needed for any of them.
- **Neo4j is an optional backup**, usually on another machine:
  `monk memory backup` (`relate push`, then removal of the relationships
  pushed notes no longer have), `monk memory restore --from-neo4j`
  (`relate pull` into a new store beside the current one; it replaces it
  only with `--apply`, and the old one is kept). `monk recall --neo4j`
  queries the backup. `[neo4j] enabled` now means "a backup is set up".
- **TLS off this machine.** A Neo4j on another machine is reached only over
  `neo4j+s://`, `bolt+s://` or `https://`; plaintext is loopback only, and
  Monk never passes `--allow-plaintext`. `[memory] allow_remote` now
  defaults to true (a remote backup is the point); set to false, it keeps
  the backup on this machine.
- **Credentials** come from the vault's `[neo4j] env_file` when it exists,
  else `<data dir>/memory/neo4j.env`, shared by every vault; the process
  environment overrides both.
- **Snapshots**: `monk memory snapshot` clones the store into
  `<data dir>/memory/snapshots/<time>.rl`.

## Consequences

- Long-term memory works on a fresh install with no Docker, no server and
  no credentials. The Phase 2 exit check (two vaults meet in one memory,
  traceable to their notes) now runs in every `cargo test` with `relate`.
- One writer per store applies to the memory store too: two promotions at
  once wait for each other (retried on `conflict`).
- Moving from the old setup is one command: point `[neo4j]` at the old
  Neo4j and run `monk memory restore --from-neo4j --apply`.
- The memory store is not rebuildable from any one vault: it is curated.
  Its protection is the backup and snapshots, so `monk doctor` shows when
  it was last backed up.
- Neo4j tooling (Browser, Bloom) works on the backup, which is as fresh as
  the last `monk memory backup`.
- A backup sends titles, tags, properties and links to the server (bodies
  only when promoted); hence TLS, opt-in, and an explicit command.
- Not yet: the backup password in the OS keychain (it lives in the env
  file), and scheduled backups.
