---
phase: 3
title: "Chat in shared vaults"
status: pending
priority: P3
effort: "4d"
dependencies: []
---

# Phase 3: Chat in shared vaults

## Goal

People who share a vault can talk in it (AnyType's chat in a space), with
messages stored as Markdown and synced like any note.

## Blocked by

[Roadmap phase 17](../261208-0336-complete-roadmap/phase-17-p2p-sync-and-shared-vaults.md)
(P2P sync, shared vaults, roles). Do not start until it lands. Parity row:
"Chat in a space", status `later`.

## Approach to confirm when unblocked

- A channel is a folder (`Chats/<channel>/`) with one Markdown file per day;
  each message is an appended line with author, time and text. The files are
  the source of truth, so chats survive without Monk and sync through
  phase 17's CRDT.
- Appends go through `FileOp::Put` like any write; viewers (phase 17 roles)
  can read but not post.
- `[[links]]` and `#tags` in messages join the graph like any note.

## Steps (outline)

1. Extend ADR 0015 (or a new ADR) with the chat file format and how
   concurrent appends merge.
2. `monk-app`: channel list, message list, post; author from the device key.
3. App pane; CLI `monk chat-room` only if it proves useful.
4. Docs: `docs/vault-format.md`, `docs/app.md`, parity row.

## Tests

- Two in-process peers post at once; both files converge with both messages.
- A viewer's post is refused.

## Todo

- [ ] Unblocked by roadmap phase 17
- [ ] Format decided
- [ ] Channel model in monk-app
- [ ] App pane
- [ ] Docs + parity
