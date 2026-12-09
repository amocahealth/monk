---
title: "Phase 12: App shell and Relate transport (PLAN.md phase 4, shell)"
status: completed
priority: P2
effort: "5d"
dependencies: [10]
---

# Phase 12: App shell and Relate transport (PLAN.md phase 4, shell)

## Goal

The app owns the harness graph through a long-lived transport instead of one
process per query. Math, Mermaid and code are rendered from bundled Rust-side
renderers. The app gets a vault switcher, settings, onboarding and `monk://`
deep links.

## PLAN.md items covered

- Move graph sync to the embedded or Bolt transport
- Bundled math/Mermaid/highlighting
- Vault switcher, settings, onboarding, deep links

## Decisions first

- **ADR 0014, Relate transport:** C ABI (`librelate_ffi`; conflicts with the
  workspace `forbid(unsafe)` unless confined to a crate with a documented
  exception) vs `relate serve --bolt` plus a Bolt client vs an official Rust
  crate. Scout `relate --help` / `relate serve --help` for v1.5.0 first.
  Recommendation to verify: Bolt via `relate serve`, because it keeps
  `forbid(unsafe)` and can reuse phase 9's Bolt client.
- Renderer choice for math/Mermaid/highlighting (record it in ADR 0014 or a small ADR 0014b):
  - pure-Rust candidates: `syntect` (highlighting), a KaTeX-to-MathML Rust port or `pulldown-latex`
  - Mermaid has no mature pure-Rust renderer, so the options are bundling `mermaid.min.js` locally (allowed by CSP if served from the app, no CDN) or a Rust subset. Decide with evidence.

## Files

- Create: `docs/adr/0014-relate-transport.md`, `crates/monk-graph/src/bolt.rs` (or the transport module), `crates/monk-editor/src/highlight.rs`, `math.rs`, `mermaid.rs`
- Modify:
  - `crates/monk-graph/src/relate.rs` (keep the `Relate` API, swap the transport behind it)
  - `crates/monk-app/src/lib.rs` (one long-lived writer)
  - `crates/monk-desktop/src/{main.rs,open.rs,state.rs,ui/*}` (switcher, settings, onboarding)
  - deep-link registration per OS (`.desktop` file on Linux)
- Docs: `docs/app.md`, `docs/architecture.md`, ADR index

## Steps

1. Scout the Relate CLI transport options. Write ADR 0014.
2. Implement the transport behind `monk_graph::Relate`. The existing graph tests must pass unchanged against both transports.
3. Bundled renderers in `monk-editor` (unit-tested, no GUI). The desktop only shows their output. Check the CSP still passes.
4. Vault switcher (recent vaults in the user config dir), settings view over `.monk/config.toml` (writes go through a reviewed path), first-run onboarding.
5. `monk://open?vault=…&note=…` handler: parse and validate, open only known vaults.

## Tests

- Graph suite against the new transport. Lock behaviour: a second writer gets `conflict`.
- Renderer snapshot tests. Tests assert no `https://` in any output.
- `dioxus-ssr` tests for the switcher, settings and onboarding.
- Deep-link parser refuses unknown vaults and path traversal.

## Success criteria

- App sync latency is measured before and after (record the numbers in the ADR).
- Stylesheet still ASCII-only, compiled in. No network.

## Todo

- [x] Scout relate transports; ADR 0014
- [x] Transport behind Relate; suites green on both
- [x] Highlighting, math, Mermaid renderers (bundled)
- [x] Vault switcher, settings, onboarding
- [x] monk:// deep links
- [x] Docs + PLAN.md ticks

## Outcome

Built 2026-12-08:
- Transport: `crates/monk-graph/src/serve.rs`, with ADR 0014 for the transport and the renderers.
- Vault switcher, settings, onboarding: `monk-app` `recent.rs`, `settings.rs` and `init_vault`; desktop `ui/vaults.rs` and `ui/settings.rs`.
- Deep links: `monk-app/src/deeplink.rs` and `packaging/linux/monk.desktop`.
- Renderers in `monk-editor`: `highlight.rs` (syntect), `math.rs` (math-core read back with roxmltree into an allowlisted MathML tree) and `mermaid.rs` (mermaid-rs-renderer plus an SVG allowlist).

Deviations, and why:

- **Mermaid uses mermaid-rs-renderer, not merman.** merman is safer and more
  complete, but adds 25 MiB, 132 crates and an MPL-2.0 dependency. The
  fallback is permissive and 4.5 MiB, but needs the SVG allowlist pass
  because it emits `javascript:` links and remote `url()` for hostile input.
  Switching later changes only `mermaid.rs`.
- **The 10k-note full index missed its 5 s target** (6.6 s served, 7.9 s
  process, on a loaded machine). Edits got 2.2x faster.
- **`monk://` is registered on Linux only.** macOS and Windows need an app
  bundle or installer (phase 19).
