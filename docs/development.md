# Development

## Setup

```bash
rustup toolchain install stable          # 1.88+ (edition 2024, let-chains)
curl -sSfL https://relatedb.ai/install.sh | bash
relate --version                         # tests were written against v1.5.0
relate telemetry off                     # optional
```

Neo4j is needed only for work on the memory backup (`monk memory
backup|restore`): `docker compose up -d` (see [memory.md](memory.md); it
must be 2026.x). Long-term memory itself is a Relate store and needs only
`relate`.

## The loop

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

All three must pass before a commit. CI will run the same commands, with
`--locked`, plus two more:

```bash
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo deny check        # licences, advisories, bans, sources (deny.toml)
```

The workspace lints (`Cargo.toml`, `[workspace.lints]`) ask for a doc comment
on every public item, `pub(crate)` for what no other crate uses, `<'_>` on
elided lifetimes, and no `unwrap()` outside tests: say why a value is there
with `expect("...")`, or handle its absence. A new dependency's licence must
be on `deny.toml`'s allow list.

Tests in `crates/monk-graph/tests/` drive a real `relate` binary in a temp
directory. Without `relate` on `PATH` they print `skipping:` and pass. CI must
install `relate` so they actually run.

`crates/monk-memory/tests/memory.rs` promotes two vaults into a memory
store in a temporary folder with `relate`, and also backs up into and
restores from a real Neo4j when `MONK_TEST_NEO4J_ENV` names a dotenv file
(`NEO4J_URI`, `NEO4J_PASSWORD`, optionally `NEO4J_HTTP_URI`) for a
**scratch** server; otherwise that test prints `skipping:`. Say so when you
report results: a skipped backup test has not passed. It deletes the nodes it writes, but never point it at a
database you care about.

`crates/monk-embed/tests/model.rs` loads the real embedding model when
`MONK_TEST_MODEL_DIR` names a folder holding it (`monk model fetch` puts it
in `~/.cache/monk/models/potion-base-8M`); otherwise it prints `skipping:`.
Every other semantic test uses the built-in hashed embedder, offline.

Other tests that skip, or are ignored, without something on this machine:

| Test | Runs when |
|---|---|
| `crates/monk-app/tests/app.rs`, `chat.rs` | `relate` is on `PATH` |
| `crates/monk-git/tests/pull.rs` | `git` is installed |
| `crates/monk-lsp/tests/rust_analyzer.rs` | `rust-analyzer` is on `PATH` |
| `crates/monk-agent/tests/live.rs` | `#[ignore]`d: it calls the Claude API; `cargo test -p monk-agent --test live -- --ignored` with credentials |
| `crates/monk-graph/tests/bench_10k.rs` | `#[ignore]`d: the [benchmark](#benchmark) |

The desktop app (`cargo build -p monk-desktop`, see [app.md](app.md)) needs
the WebKitGTK and GTK development packages on Linux
(`libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev` on Debian/Ubuntu). Its
components are tested without a window by rendering them to HTML
(`crates/monk-desktop/src/ui/tests.rs`).

Try changes on a copy of the example vault, never on `examples/vault` itself
(its `.monk/` is git-ignored, but keep it clean):

```bash
cp -r examples/vault /tmp/monk-demo && cargo run -q -p monk-cli -- init /tmp/monk-demo
cargo run -q -p monk-cli -- --vault /tmp/monk-demo index
```

## Benchmark

`crates/monk-graph/tests/bench_10k.rs` indexes a synthetic 10,000-note vault
(about 38k links, 2k to missing notes, 30k tag uses). It is ignored by
default:

```bash
cargo test --release -p monk-graph --test bench_10k -- --ignored --nocapture
```

`MONK_BENCH_NOTES` changes the size and `MONK_BENCH_DIR` keeps the vault and
store for profiling. Targets: a full index under 5 s, a no-op re-index under
1 s. Measured 2026-12-08 (Linux, 12 cores, Relate 1.5.0, release build),
with typed properties and the index-version check:

| Step | Time |
|---|---|
| Scan only | 0.28 s |
| Full index into an empty store | 4.33 s |
| No-op re-index | 0.57 s |
| One note edited | 1.01 s |

Each `relate` process costs about 0.15 s to open a 10k-note store, so a sync
makes at most two: one read and one transaction.

Measured again 2026-12-12 (Relate 1.6.0, release build, on a loaded
machine), with headings, `REFERS_TO`, link lines and the live projector
([vfs.md](vfs.md)). `MONK_BENCH_SERVE=1` runs every write through one
`relate serve`, as the app and `monk watch` do:

| Step | By process | Through `relate serve` |
|---|---|---|
| Full index into an empty store | 6.12 s | 7.37 s |
| No-op re-index | 1.16 s | 0.48 s |
| One note edited (`monk index`) | 1.76 s | 0.58 s |
| One note edited, live (`LiveVault::apply`; target 300 ms) | 965 ms | 111 ms |
| Write-back plan (one property, dry run) | 5.29 s | 5.47 s |

The full index now misses its 5 s target: headings and their edges add to
what a full sync writes (5.47 s before them, measured the same day), and the
machine was under load. The
live per-file path, which `monk watch` and the app use for every save,
meets its target through `relate serve`.

`INDEX_VERSION` in `crates/monk-graph/src/sync.rs` marks what a sync writes.
**Bump it** whenever parsing, link resolution or the graph projection
changes: every graph indexed before is then rewritten in full on its next
sync (`monk index`, `monk watch` and the app alike), so notes whose files did
not change pick up the new reading too.

## Conventions

- **Errors**: library crates use `thiserror` enums; only `monk-cli` uses
  `anyhow`. Never `unwrap()` outside tests, except on invariants, and then add a
  comment or an `expect("why")`.
- **Cypher**: every value is a `$param`, built with `monk_graph::params!`.
  Statements are `const` strings or literals next to their caller, never
  `format!`-ed.
- **Schema changes**: edit `monk-graph/src/schema.rs` **and**
  `docs/data-model.md` together. Every label that may be promoted needs a
  uniqueness constraint.
- **The vault is read-only** to everything except `Vault::apply_patch` (a
  `Patch`) and `Vault::apply_op` (a `FileOp`: move, trash, restore, put),
  which write a change the user has reviewed (ADR 0005). New write paths go
  through them ([architecture.md](architecture.md#writing-notes-monk_vaultedit)).
- **No `unsafe`** (`forbid` at the workspace level). This is why Monk talks to
  Relate as a process or over `relate serve`'s HTTP API rather than through
  its C library ([ADR 0014](adr/0014-relate-transport.md)).
- **Dependencies**: add them to `[workspace.dependencies]` and reference them
  with `.workspace = true`.
- **Docs**: user-visible behaviour changes update `docs/` in the same commit,
  including any [diagram](#diagrams) that shows the changed behaviour.
  Architecture decisions get an ADR in `docs/adr/`.

## Adding a CLI command

1. Put the logic in a library crate (`monk-graph::queries`, `monk-vault`, …)
   with a test.
2. Declare the subcommand in `crates/monk-cli/src/cli.rs` (clap), and
   handle it from `main.rs` or the module for its area (`research.rs`,
   `types.rs`, `setup.rs`, …); it should only parse arguments and print.
3. Document it in `docs/cli.md` and in the command table in `docs/commands.md`.

## Relate tips

- `relate query "…" --database .monk/graph --mode table` is the quickest way to
  look inside a vault's graph by hand. Stop `monk` first, or add `--read-only`.
- `EXPLAIN <statement>` prints plan notifications with remedies.
- Exit codes: `5` means another process holds the store (one writer only), and
  `6` means the statement was rejected. While the app or `monk watch` runs,
  the store is served (`.monk/graph.serve.json`): `monk` commands write
  through the server, and a raw `relate query` needs `--read-only`.
- Run the graph suite on the HTTP transport too:
  `MONK_RELATE_SERVE=1 cargo test -p monk-graph` serves every writable handle
  in the test process. Both runs must pass.

## Packaging

`scripts/package.sh` builds the package for the machine it runs on
([ADR 0017](adr/0017-distribution-and-the-relate-dependency.md)). On Linux
it runs `scripts/package-deb.sh`, which builds the Ubuntu/Debian package on
amd64:

1. checks the tools (`cargo-deb`, `dpkg-shlibdeps`) and the `relate` it will
   bundle (`$RELATE_BIN` or the one on `PATH`): a Linux x86_64 build that
   reports an Apache licence (`scripts/lib/bundled-relate.sh`);
2. stages `relate` and a licence notice in `target/release/bundled/`;
3. builds `monk` and `monk-app` with `--release --locked`;
4. runs `cargo deb -p monk-desktop --no-build`, which reads
   `[package.metadata.deb]` in `crates/monk-desktop/Cargo.toml` and writes
   `target/debian/monk_<version>-1_amd64.deb`.

On macOS and Windows (Git Bash) it checks `relate` the same way against the
host's platform and architecture, stages it as
`target/release/bundled/relate-<target triple>[.exe]` (the name
cargo-packager expects of an external binary), builds, and runs
`cargo packager --release -p monk-desktop`, which reads
`[package.metadata.packager]` and writes `target/packages/`: `Monk.app` and
a `.dmg` on macOS, an NSIS `-setup.exe` on Windows. `monk-desktop/build.rs`
builds `packaging/icons/monk.ico` into `monk-app.exe`, and a release build
on Windows opens no console window.

cargo-packager also builds the `.app` layout on Linux, which is a quick way
to check the bundle's contents after changing the config (the binaries in
it are Linux ones):

```bash
cargo packager --release -p monk-desktop --formats app --out-dir /tmp/pk
find /tmp/pk/Monk.app
```

On Arch Linux and CachyOS, `scripts/package-arch.sh` runs `makepkg` on
`crates/monk-desktop/packaging/arch/PKGBUILD`, which builds this working
tree (not a tarball, so it is not an AUR package) into
`target/arch/monk-<version>-1-x86_64.pkg.tar.zst`. It sets its own
`RUSTFLAGS`, because CachyOS's `makepkg.conf` asks for
`target-cpu=native`: `x86-64` by default, or the best of `x86-64-v3`/`v4`
the CPU runs with `--cachyos` (`MONK_MARCH` overrides). Each baseline
builds in its own `target/arch-<march>/`. The package's `check()` runs
`monk --version`. Inspect it with `pacman -Qip` and `pacman -Qlp`.

Check a package without installing it:

```bash
dpkg-deb --info target/debian/monk_*_amd64.deb      # control fields, Depends
dpkg-deb --contents target/debian/monk_*_amd64.deb  # files and modes
```

The icons come from `crates/monk-desktop/packaging/icons/`: `monk.svg` is the
source, and `render.py` (Pillow) draws the PNG sizes and `monk.ico` from the
same shapes.
The app embeds the 64 px PNG as its window and tray icon.

## Cutting a release

`.github/workflows/release.yml` turns a version tag into a draft GitHub
release. For each platform (Ubuntu 22.04, macOS on Apple silicon, Windows)
it checks out by hand (the repository uses SHA-256 object ids), checks the
tag against `[workspace.package] version`, downloads the pinned Relate
(`RELATE_VERSION`) and checks it against Relate's `SHA256SUMS`, runs
`scripts/package.sh`, and on Linux unpacks the `.deb` and runs `monk doctor`
and `monk index` on a copy of `examples/vault` with the bundled Relate. A
last job writes `SHA256SUMS` and creates the **draft** release; nothing is
published by CI.

1. Bump `version` in `[workspace.package]` (root `Cargo.toml`), run
   `cargo check` so `Cargo.lock` follows, and commit.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.
3. When the workflow is done, open the draft release, download each
   package, check it against `SHA256SUMS`, install it, and open a vault and
   a `monk://` link.
4. Publish the draft.

**Signing.** Without secrets the packages are unsigned, and the release
notes say so. With these repository secrets the workflow signs:

| Secret | For |
|---|---|
| `APPLE_SIGNING_IDENTITY` | The Developer ID identity (`Developer ID Application: …`); turns signing on |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` | The identity's `.p12`, base64-encoded, and its password |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | Notarization (an app-specific password) |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | A code-signing `.pfx`, base64-encoded, and its password; turns signing on |

cargo-packager reads the macOS identity and the Windows certificate
thumbprint from its config only, so the workflow adds them to the CI
checkout's `crates/monk-desktop/Cargo.toml` (never to the repository).

To try the workflow without a release, run it by hand (**Actions**,
**release**, **Run workflow**): it builds the packages as workflow
artifacts and skips the release job.

## Diagrams

The pictures in the docs are hand-written SVG files in
[docs/diagrams/](diagrams/), listed in [docs/README.md](README.md#diagrams).
Edit them as text, like code. Each one:

- **Stands alone.** Styles are inline in a `<style>` element; there are no
  external fonts, images, scripts or links. Fonts are the system's
  (`-apple-system, "Segoe UI", Helvetica, Arial` and a monospace stack).
- **Says in words what it shows.** `<title>` names it and `<desc>` describes
  it in full sentences, for screen readers and for reviewers reading a diff.
  The Markdown that embeds it gives alt text too.
- **Draws on a white card** (an opaque rounded `rect` first), so it reads the
  same in GitHub's light and dark themes.
- **Uses the shared colours**, one per part of the system:

  | Part | Fill | Stroke |
  |---|---|---|
  | Vault, `monk-vault`, foundation | `#e8f5e9` | `#2e7d32` |
  | Harness graph, Relate, `monk-graph` | `#e3f2fd` | `#1565c0` |
  | Long-term memory, Neo4j | `#f3e5f5` | `#6a1b9a` |
  | Agent, Claude | `#fff3e0` | `#e65100` |
  | Desktop app | `#e0f2f1` | `#00695c` |
  | Git, publishing, checks | `#fffde7` | `#b28704` |
  | You, binaries | `#eceff1` | `#455a64` |
  | Refusals, stops | `#ffebee` | `#c62828` |

- **Is checked by eye.** After an edit, check it parses and look at it:

  ```bash
  python3 -c 'import sys, xml.dom.minidom as x; [x.parse(f) for f in sys.argv[1:]]' docs/diagrams/*.svg
  xdg-open docs/diagrams/indexing.svg      # macOS: open
  ```

  Text must not run past its box or across a line. A label that sits on a
  line gets a white halo (`paint-order: stroke; stroke: #ffffff`).

A diagram that disagrees with the code is a bug, like a wrong sentence. When
a change alters what a diagram shows (a crate dependency, a step of
indexing, the write path, the `.monk/` layout), update it in the same change.
