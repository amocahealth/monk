# 0008. Note history is content-addressed snapshots in `.monk/history/`

- Status: Accepted
- Date: 2026-12-08

## Context

Obsidian has File recovery (periodic snapshots) and AnyType has version
history. Monk writes to notes (link fixes, moves, trash, later the agent),
and [ADR 0005](0005-vault-edits-are-reviewed-patches.md) noted that there is
no undo. Git solves this for some users, but many vaults are not
repositories, and Monk must not commit to a repository the user owns.

## Decision

- Snapshots live in **`.monk/history/`**: file contents stored once under
  their BLAKE3 hash (`objects/<first 2 hex>/<hash>`), plus an append-only
  log (`log.jsonl`) with one line per snapshot: vault-relative path, hash,
  time and reason (`watch`, `patch`, `move`, `trash`, `save`).
- A snapshot is taken **before every write Monk makes** (patch, move,
  trash, a save in the app) and **by `monk watch`** each time a note's
  content changes. Identical content is stored once.
- **Retention by age and size**, set in `[history]` in the config: keep
  everything for `keep_days`, then one snapshot per note per day, and drop
  the oldest when the store passes `max_mb`. Pruning only removes objects no
  log line refers to.
- `monk history <note>` lists snapshots; `monk restore <note> <when>`
  writes one back as a reviewed patch, so a restore is itself undoable.
- Git stays optional and untouched; built-in git is phase 5.

## Consequences

- `.monk/history/` is the one part of `.monk/` that is not rebuildable:
  deleting it loses old versions, never current notes. It stays
  git-ignored with the rest of `.monk/`.
- Objects are stored uncompressed for now (no new dependency); a vault with
  many large, frequently edited notes may need a lower `max_mb` until
  compression lands.
- Edits made while `monk watch` is not running are only captured at the
  next Monk write, as in Obsidian's File recovery while Obsidian is closed.
