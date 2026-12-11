---
name: monk-dev
description: Implement a Monk feature or PLAN.md item end to end — code in the right crate, tests (including end-to-end against real relate), docs, and the plan checkbox. Use for: build the next plan item, add a monk command, implement phase N feature, change the graph schema.
---

# Implementing a Monk change

Monk's rules live in `CLAUDE.md`; this is the order of work that keeps code,
tests, docs and plan in step.

## 1. Locate the work

- Find the item in `PLAN.md`. If it is not there and is more than a small fix,
  add it to the right phase first.
- Decide the crate by job (see the `CLAUDE.md` layout table). Logic never
  goes in `monk-cli`; a new crate (e.g. `monk-memory`, `monk-agent`) is added
  under `crates/`, picked up by the workspace glob, with `[lints] workspace = true`.
- Hard-to-reverse choice (new store, new transport, new external API)? Write
  an ADR from `docs/adr/template.md` before the code.

## 2. Write it

- Graph work: follow the `monk-graph` skill (params only, schema in two places,
  read-only handles).
- Vault parsing: add a unit test in `monk-vault/src/parse.rs` for each new
  syntax, including the "inside a code block is ignored" case.
- Errors: `thiserror` enum in the library, `anyhow` context in the CLI.

## 3. Prove it

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

Then run the real binary on a copy of the example vault and read the output:

```bash
rm -rf /tmp/monk-demo && cp -r examples/vault /tmp/monk-demo
cargo run -q -p monk-cli -- init /tmp/monk-demo && cargo run -q -p monk-cli -- --vault /tmp/monk-demo index
cargo run -q -p monk-cli -- --vault /tmp/monk-demo <your command>
```

If you changed sync, run `index` twice: the second run must report every note
`unchanged`. If `relate` is not installed, the graph tests print `skipping:` —
report that instead of claiming they passed.

## 4. Close the loop

- `docs/`: CLI changes → `docs/cli.md` and the command table in `docs/commands.md`; schema →
  `docs/data-model.md`; config → `docs/configuration.md`; syntax →
  `docs/vault-format.md`.
- Tick the `PLAN.md` checkbox; add follow-ups you discovered as new unchecked items.
- Add a sample note to `examples/vault` when a new syntax needs one (the
  `example_vault_parses` test keeps it honest).
