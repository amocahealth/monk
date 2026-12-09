# 0014. Long-running processes write to the harness graph through `relate serve`

- Status: Accepted
- Date: 2026-12-08

## Context

`monk_graph::Relate` ran every statement as its own `relate query` process.
Each one opens the store, takes the writer lock, runs, checkpoints and exits.
That is simple and works without anything running. It has two costs once
something stays up, as the desktop app and `monk watch` do:

- **Latency.** A save in the app syncs one note, which takes several
  statements. Each pays for a process start and a store open.
- **One writer.** While the app syncs, `monk index`, `monk mv` or the agent
  gets `conflict` (exit code 5) and retries. The app does the same while they run.

Relate v1.5.0 offers three ways to keep the store open:

| Option | What it needs | Verdict |
|---|---|---|
| The C library (`librelate_ffi`) in process | FFI calls, so `unsafe`, which the workspace forbids | Rejected: it would be the only `unsafe` in Monk |
| `relate serve --bolt` plus a Bolt client | A Bolt (PackStream) client. Monk has none; phase 9 reaches Neo4j over its HTTP Query API | Rejected: a protocol to implement and maintain for no gain over HTTP |
| `relate serve --http` (Neo4j HTTP Query API v2) | `reqwest`, already a dependency, and JSON | Chosen |

Facts found by running `relate serve` (v1.5.0):

- `--http PORT` serves `/db/neo4j/query/v2`: implicit transactions, and
  managed ones under `/tx`, `/tx/{id}`, `/tx/{id}/commit`, with `DELETE` to roll back.
  Schema statements work inside a transaction.
- The server holds the writer lock. A `relate query` that writes gets
  `conflict`; `relate query --read-only` still works while the store is served.
- **`accessMode: "Read"` is not enforced**: a write sent with it succeeds.
- Errors carry GQL status codes (`42xxx` syntax, `22xxx` data). Bad
  credentials get 401. A request without a JSON content type is refused
  (a CSRF guard), including a commit with no body.
- After `SIGKILL` the writer lock is released; after `SIGTERM` the server
  checkpoints first.
- `--auth USER:PASSWORD` is visible in the process list; `RELATE_AUTH` in the
  environment is not visible to other users.

## Decision

1. **`Relate` keeps its API and picks a transport per call.** A writable
   handle first looks for `<store>.serve.json` next to the store (for
   `.monk/graph` that is `.monk/graph.serve.json`). If a server answers,
   `query` and `transaction` go over HTTP (a transaction is one managed
   transaction, rolled back on any error). Otherwise they run the process as
   before. Read-only handles **always** use `relate query --read-only`,
   because the server would not refuse a write sent to it.
2. **Long-running processes own a server.** The desktop app and `monk watch`
   start one with `serve_unless_served` (`[graph] serve`, on by default), on
   a free loopback port with a random 128-bit password passed in
   `RELATE_AUTH`. The discovery file holds port, pid, user and password and
   is written `0600`. Every other `monk` command started meanwhile writes
   through that server instead of waiting for the lock. A second app window
   or watcher finds the running server and does not start another.
3. **The server dies with its owner.** On Unix it runs under a small `sh`
   wrapper that also reads the owner's stdin pipe. Each line on it is a
   signal to send. End of file, which happens however the owner exits, sends
   `SIGTERM`. Dropping the `Server` removes its own discovery file, asks for
   `SIGTERM`, and escalates to `SIGKILL` after two seconds.
4. **A stale discovery file is harmless.** If the server was killed, the
   file points at a closed port (connection refused), at a port another
   server now holds (401 for our password), or at some other program (no
   Query API answer). All three count as "not served" and the call falls
   back to the process. A store deleted under its server is not served
   either: writes to the server would land in the deleted files.
5. **`MONK_RELATE_SERVE=1`** runs every writable handle in a process through
   a server of its own. It exists for development, to run the graph suite
   on the HTTP transport:
   `MONK_RELATE_SERVE=1 cargo test -p monk-graph`.

## Consequences

Measured with `cargo test --release -p monk-graph --test bench_10k --
--ignored --nocapture`, 12 cores, the machine also running other builds.
"Per edit" is the mean of 20 one-note saves, each followed by a sync.
That is what the app does on save.

| Vault | Transport | Full index | No-op re-index | Per edit |
|---|---|---|---|---|
| 2,000 notes | process | 0.95 s | 0.17 s | 277 ms |
| 2,000 notes | served | 1.10 s | 0.09 s | 118 ms |
| 10,000 notes | process | 7.86 s | 0.73 s | 1,172 ms |
| 10,000 notes | served | 6.57 s | 0.48 s | 533 ms |

A single small statement costs about 20 ms as a process and about 1 ms
inside the server (about 11 ms per `curl` call end to end). The full-index
target of under 5 s at 10,000 notes was missed in both runs while the
machine was loaded (scan time doubled between runs). Watch it on an idle
machine.

- Saves in the app sync in less than half the time, and `monk` commands run
  beside the app or `monk watch` without `conflict`.
- Graph tests run on both transports, and both must pass.
- A raw `relate query` that writes still gets `conflict` while a server runs.
  That is Relate's lock, and the right answer.
- Monk relies on two server behaviours it cannot check: write refusal (not
  enforced today, hence decision 1) and how fast the lock is released on
  shutdown. Recheck both when upgrading Relate.
- Windows has no wrapper. There the server is stopped by `Drop` or by
  `kill`. A crash can leave the server running until the next start.

## Bundled renderers

The desktop app also needed math, Mermaid and code highlighting, which
`docs/parity.md` promised as "rendered in Rust, bundled". The CSP rule
(nothing remote, no script but Dioxus's) rules out KaTeX, mermaid.js and
highlight.js in the page. The candidates were measured on 2026-12-08
(release profile, stripped; "+size" is what one call adds to an empty
binary):

| Job | Chosen | +size | Why, and what was set aside |
|---|---|---|---|
| Highlighting | syntect 5.3, `default-syntaxes` + `regex-fancy` (pure Rust, no onig) | 2.2 MiB | 75 grammars; 16 ms for a 200-line block (53 ms the first time). Output is scopes, mapped to ten token classes, so the app's CSS owns the colours. TypeScript and TOML are missing (`two-face` could add them later) |
| Math | math-core 0.9, its MathML read back with roxmltree 0.21 | 0.3 MiB | Rendered every test formula and escaped `<`, `\text{<script>}` and bad colours correctly. pulldown-latex wrote `<mo><</mo>`; latex2mathml failed `cases`, `aligned` and `\le` |
| Mermaid | mermaid-rs-renderer 0.3, no default features | 4.5 MiB | Pure Rust, permissive licences, 33 crates. merman 0.12 was safer and covers 34 diagram families, but adds 25 MiB, 132 crates and an MPL-2.0 dependency; flowmaid is GPL-3.0 |

Decisions:

1. **Nothing a renderer emits reaches the page as markup.** Highlighting is
   `(class, text)` runs drawn as spans. Math is parsed into a tree that keeps
   only MathML Core elements and presentation attributes (no `style`,
   `class`, `id` or `href`; `menclose` and other non-Core elements become
   `mrow`), drawn as Dioxus elements with text as text.
2. **Mermaid SVG is rebuilt from an allowlist** of drawing elements before
   it is shown: no `script`, no `foreignObject`, no `on*` attributes, `<a>`
   unwrapped, `href` only to `#id`, and `url(...)` only to `#id`, in
   attributes and in `<style>` (which also loses `@import` and
   `@font-face`). mermaid-rs-renderer does emit `javascript:` links and
   remote `url()` fills for hostile input, so this pass is required, not
   defence in depth. The SVG is then shown as an `<img>` `data:` URL, where
   an SVG runs nothing.
3. **Rendering stays off the page and is cached** by source (highlighting
   128 blocks, diagrams 64), because every keystroke draws the note again.
   Code blocks over 64 KiB stay plain.

Consequences: the app binary grows by about 7 MiB. mermaid-rs-renderer reads
the system's fonts once on the first diagram (about 0.2 s), and covers fewer
diagram types than mermaid.js; switching to merman later changes only
`monk-editor/src/mermaid.rs` and needs a decision on its size and licence.
