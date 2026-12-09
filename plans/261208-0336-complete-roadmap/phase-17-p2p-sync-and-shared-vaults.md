---
title: "Phase 17: Peer-to-peer sync and shared vaults (PLAN.md phase 5, P2P)"
status: pending
priority: P3
effort: "10d"
dependencies: [16]
---

# Phase 17: Peer-to-peer sync and shared vaults (PLAN.md phase 5, P2P)

## Goal

Devices sync directly, end-to-end encrypted, with concurrent edits merged by a
CRDT. Vaults can be shared with viewer/editor roles. Monk runs no server.

## PLAN.md items covered

- Peer-to-peer device sync with E2E encryption (CRDT)
- Shared vaults: invites, viewer/editor roles

## Current state (audit 2026-12-09)

- Nothing built: there is no `monk-sync` crate and no ADR 0015.
- What it builds on exists: `FileOp::Put` and `Vault::apply_op` (hash-checked,
  history first), conflict copies and `monk conflicts resolve`, and `monk
  watch`'s debounced change events.
- Conflict copies already exist for file-sync tools and git pulls (PLAN.md
  phase 5, first half), so the CRDT fallback reuses them rather than adding
  a new path.

## Decisions first

- **ADR 0015, P2P sync:** Loro vs Automerge for the per-note CRDT; iroh for
  transport (QUIC, hole punching, relays). Resolve with evidence:
  - Relays: a public relay is "a server we don't run". Is that acceptable, or must users self-host one?
  - Size and licence of each crate, and maturity at the current versions.
  - How a CRDT state maps back to Markdown on disk. The file stays the source
    of truth: the CRDT doc is a cache in `.monk/sync/`, rebuilt from the file
    when missing. Applied remote changes are written through `FileOp::Put`
    (ADR 0005), never directly.
  - Roles: a capability token per peer (signed by the vault owner key). Viewers
    receive but never send ops; an editor's ops are verified by signature.
- ADR 0015 must say how conflicts that a CRDT cannot express (a rename racing
  an edit, binary files) fall back to phase 16's conflict copies.

## Files

- Create: `docs/adr/0015-peer-to-peer-sync.md`, `crates/monk-sync/` (`doc.rs` CRDT ↔ Markdown, `net.rs` iroh, `keys.rs`, `roles.rs`, `apply.rs` → `FileOp`)
- Modify: CLI `monk sync p2p init|pair|invite|join|status|run`; `monk watch` hooks to emit local ops
- Docs: new `docs/sync.md` section, `docs/configuration.md`, threat-model notes in `docs/architecture.md`

## Steps

1. Spike both CRDTs on a Markdown note (concurrent edits merge to the same text on both sides). Record the results in ADR 0015.
2. Keys and pairing: a device key, a vault key, pairing by a ticket/QR string.
3. Local op log from watch events. A remote op is applied → resulting text → `FileOp::Put` with a hash check and a history snapshot.
4. Transport over iroh. Encrypted by QUIC/TLS with peer keys. The relay choice is configurable.
5. Shared vaults: invite token with a role. Viewer is read-only (local writes are not broadcast and are flagged). Editor ops are signature-checked.
6. Fallbacks to conflict copies.

## Tests

- In-process two-peer and three-peer tests (iroh in local mode, no internet). Concurrent edits converge, a viewer's ops are refused, and a revoked editor's ops are refused.
- Property test: random interleavings converge.

## Success criteria

- Two local processes sync two copies of `examples/vault` with concurrent edits and no lost text.
- No file write bypasses `apply_op`.

## Risks

- **High complexity and security surface.** Run `ak-security` review before ticking.
- CRDT ↔ Markdown drift. Mitigated by rebuilding the CRDT from the file on a hash mismatch.

## Todo

- [ ] CRDT spike + ADR 0015
- [ ] monk-sync crate: keys, pairing, op log
- [ ] iroh transport
- [ ] Apply remote ops via FileOp::Put
- [ ] Shared vaults: invites + roles
- [ ] Conflict-copy fallbacks
- [ ] Convergence + role tests; security review
- [ ] Docs + PLAN.md ticks
