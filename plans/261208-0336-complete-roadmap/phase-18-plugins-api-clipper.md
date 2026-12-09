---
title: "Phase 18: WASM plugins, local HTTP API, web clipper (PLAN.md phase 6, part 1)"
status: pending
priority: P3
effort: "8d"
dependencies: [10, 14]
---

# Phase 18: WASM plugins, local HTTP API, web clipper (PLAN.md phase 6, part 1)

## Goal

Third parties extend Monk safely:
- capability-scoped WASM plugins
- a loopback HTTP API with a token
- a browser clipper that saves pages as `Bookmark` notes

## PLAN.md items covered

- WASM plugin API (wasmtime), capability-scoped
- Local HTTP API on loopback with a token
- Web clipper browser extension → local API → `Bookmark` notes

## Current state (audit 2026-12-09)

- Nothing built: no `monk-plugin` or `monk-api` crate, no `clipper/`, no ADR 0011.
- The app's command registry exists: `monk_app::commands` (palette commands,
  `Hotkeys`, chord parsing), so plugin commands register there rather than
  in a new registry.
- Approved writes already have one path for every caller: `monk mcp` queues
  proposals in `.monk/agent/pending/` (`monk-agent/src/pending.rs`) and
  `monk proposals review` or the app's approval queue applies them. Plugin and
  API proposals should join that queue, not build a second one.
- `Bookmark` is not yet a shipped type in `examples/vault/.monk/types/`;
  the clipper step adds it.

## Decisions first

- **ADR 0011, plugin runtime:** WASM components (WIT) on wasmtime.
  - Capabilities: `read-notes`, `propose-patch`, `add-command`, `add-view`, `network` (off unless granted per plugin).
  - Plugins never write files. They return proposals that the user approves (ADR 0005).
  - Resource limits: fuel/epoch, memory.

## Files

- Create:
  - `docs/adr/0011-plugin-runtime.md`
  - `crates/monk-plugin/` (host, WIT world, capability checks, limits)
  - `crates/monk-api/` (axum on 127.0.0.1 only, bearer token in `.monk/api-token`, created 0600)
  - `clipper/` (WebExtension MV3, a manifest + content script, no remote code)
- Modify: CLI `monk plugin list|install|enable|disable`, `monk api serve`; app command registry (plugin commands)
- Docs: `docs/plugins.md`, `docs/api.md`, README

## Steps

1. ADR 0011 + WIT world. Build a sample plugin (a word count command) as a test fixture.
2. Host: load, check the manifest capabilities, run with limits, and route `propose-patch` to the approval flow.
3. HTTP API:
   - read endpoints (search, read, links)
   - write endpoints that create *proposals*, plus a `POST /capture` that uses the capture path
   - token check, loopback bind, CORS only for the extension origin
4. Clipper: page title, URL and selection (or readable text) → `POST /bookmark` → `Bookmark` note via `monk new Bookmark` (phase 3 types).

## Tests

- Plugin: a denied capability traps. A fuel exhaustion stops the plugin. A proposal is not applied without approval.
- API: missing or wrong token → 401. Bind address is loopback only. The bookmark endpoint creates a note through `FileOp`.
- Clipper: `web-ext lint`, if available.

## Success criteria

- The sample plugin adds a palette command in the app and a CLI command.
- No plugin or API call can write a file without an approval record.

## Risks

- Security surface. Run an `ak-security` review of the API and plugin host before ticking.

## Todo

- [ ] ADR 0011 + WIT world
- [ ] monk-plugin host + sample plugin
- [ ] monk-api (loopback, token)
- [ ] Web clipper extension
- [ ] Security review
- [ ] Docs + PLAN.md ticks
