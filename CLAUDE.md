# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this is

Monk is a local-first second brain in Rust. It is an Obsidian/AnyType
alternative. A Markdown vault is the source of truth. **Relate** (an embedded
openCypher engine, driven through the `relate` CLI) holds the per-vault *harness
graph*. **Neo4j** (optional, local Docker) is *long-term memory*. A Claude agent
(phase 3) reads freely and writes only after the user approves.

Read before non-trivial work: [PLAN.md](PLAN.md) (what's done and next),
[docs/architecture.md](docs/architecture.md), [docs/data-model.md](docs/data-model.md).

## Commands

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test                       # graph tests need `relate` on PATH, else they skip
cargo run -q -- --vault /tmp/monk-demo index    # after: cp -r examples/vault /tmp/monk-demo && cargo run -q -- init /tmp/monk-demo
relate query "MATCH (n) RETURN count(n)" --database /tmp/monk-demo/.monk/graph --read-only --mode table
```

A change is done when fmt, clippy (no warnings) and test all pass. If `relate`
is missing, say that the graph tests were skipped; don't report them as passing.

## Layout

| Crate | Job |
|---|---|
| `monk-core` | `Note`, `NoteId`, `Link`, `Config` (`.monk/config.toml`). Plain data |
| `monk-vault` | Scan, parse (frontmatter, tags, links), resolve links, watch for changes. **Read-only** on the vault |
| `monk-graph` | `Relate` client, `schema.rs`, `sync_vault`, `index_vault` (scan + sync + lock retry), `queries`, `map` (subgraphs for views) |
| `monk-view` | Render map subgraphs: `map.html` template (offline, CSP-locked), Mermaid mindmap, JSON |
| `monk-cli` | The `monk` binary. Argument parsing and printing only |

## Rules

- **The vault is the source of truth.** Nothing writes to `.md` files except the
  agent's approved-edit path (phase 3, not built yet). The vault projection
  (`Note`, `Tag`, `Missing`, `LINKS_TO`, `TAGGED`) must stay rebuildable with
  `monk index`.
- **Cypher takes values only as `$params`** (`monk_graph::params!`). Never
  `format!` values into a statement. `Relate::transaction` collapses whitespace
  inside statements.
- **Schema changes go in two places:** `crates/monk-graph/src/schema.rs` and
  `docs/data-model.md`. Every label that may be promoted to Neo4j needs a
  uniqueness constraint (it is `relate push`'s merge key).
- **Reads that a user or agent types use `Relate::read_only()`.**
- **One writer per Relate store.** Exit code 5 / `conflict` means another
  process holds it.
- Library crates use `thiserror`; only `monk-cli` uses `anyhow`. No `unsafe`
  (workspace `forbid`). Add new dependencies to `[workspace.dependencies]`.
- User-visible changes update `docs/` (and the README's command table) in the
  same change. Hard-to-reverse decisions get an ADR in `docs/adr/`.
- Tick items in `PLAN.md` when they land.
- Test on a **copy** of `examples/vault`, never in place.
- `map.html` must stay self-contained: no CDN, no remote fonts, no `fetch`. The
  CSP blocks them anyway, and a test asserts there is no `https://` in the page.
  Insert note text with `textContent`, never `innerHTML`.

## Claude API (agent work, phase 3)

Rust has no official Anthropic SDK: use raw HTTPS (`reqwest`) to
`/v1/messages`, and never an OpenAI-compatible shim. Defaults are in
[docs/agent.md](docs/agent.md): `claude-opus-5-5`, adaptive thinking (don't send
`budget_tokens`), explicit `output_config.effort`, streaming, `strict` tools
with `tool_choice: auto` (forced tool choice returns a 400), and handling of
`stop_reason: "refusal"`. API details drift, so load the `claude-api` skill
before writing request code.

## Skills in this repo

- `monk-dev`: implementing a PLAN.md item end to end (code, tests, docs, plan).
- `monk-graph`: querying or changing Monk's graphs (harness schema, Relate CLI, Neo4j promotion).
- `monk-vault-notes`: reading or writing notes inside a Monk vault without breaking its conventions.

The global `relate` skill covers the Relate CLI and Cypher dialect in depth.
