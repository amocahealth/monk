---
phase: 3
title: "Release workflow"
status: in-progress
priority: P2
effort: "2d"
dependencies: [1, 2]
---

# Phase 3: Release workflow

## Goal

Pushing a version tag builds every bundle on CI and attaches them, with
checksums, to a draft GitHub release that a person publishes.

## Current state (audit 2026-12-09)

- `.github/workflows/ci.yml`: one `ubuntu-latest` job (fmt, clippy, tests,
  with WebKitGTK and Relate installed). It checks out by hand because the
  repository uses SHA-256 object ids, which `actions/checkout` cannot fetch.
  Any new workflow must reuse that checkout step.

## Steps

1. `.github/workflows/release.yml` on `v*` tags: a matrix of
   `ubuntu-latest`, `macos-latest`, `windows-latest`; the same manual
   SHA-256 checkout; build with the phase 1 script; upload the bundles.
2. A final job writes `SHA256SUMS` and creates a **draft** release with the
   bundles and checksums. Publishing stays manual.
3. Signing: when the secrets from plan.md exist, sign and notarize the macOS
   build and sign the Windows installer; without them, build unsigned and
   say so in the release notes.
4. Add macOS and Windows `cargo build` jobs to `ci.yml` (no tests needing
   Relate unless it installs there), so platform breakage shows on each PR.
5. Docs: README "Install" from a release; `docs/development.md` "Cutting a
   release" (bump `[workspace.package] version`, tag, check the draft,
   publish).

## Tests

- Run the workflow on a throwaway tag in a fork or with
  `workflow_dispatch`, and check every artifact downloads and its checksum
  matches.

## Todo

- [x] release.yml with the SHA-256 checkout (`base64 | tr -d '\n'`, as macOS's `base64` has no `-w0`)
- [x] Draft release with SHA256SUMS (`gh release create --draft --verify-tag`; the tag must match the workspace version)
- [x] Signing when secrets exist (macOS identity + notarization env read by cargo-packager; Windows PFX imported, thumbprint added to the CI checkout's config)
- [x] macOS/Windows build jobs in ci.yml (`cargo build --locked --all-targets`)
- [x] README + development.md ("Cutting a release")
- [ ] Run it: `workflow_dispatch` on GitHub, or a throwaway tag, and check every artifact and checksum (needs a push, which waits for the user)

## Choices

- Linux builds on `ubuntu-22.04`: the `.deb` depends on the glibc of the
  build machine, and Relate 1.6.0 needs glibc 2.35, which 22.04 has.
- macOS: Apple silicon only (`macos-latest`). Intel Macs build from source;
  adding them means a second runner or a cross build with
  `relate-darwin-amd64`.
- Relate is pinned (`RELATE_VERSION`, 1.6.0) and checked against the
  release's `SHA256SUMS`; `scripts/lib/bundled-relate.sh` still checks its
  platform and licence.

## Evidence (2026-12-09, local)

- Both workflow files parse (PyYAML); jobs `check`/`build` and
  `package`/`release`.
- `relate-linux-amd64` 1.6.0 matched its `SHA256SUMS` line and reported
  `{"os":"linux","arch":"x86_64","license":"Apache 2.0 (binary)"}`; its
  newest glibc symbol is `GLIBC_2.35`.
- `monk doctor` exits 0 on a fresh copy of `examples/vault` with the
  bundled Relate, so the Linux check step passes under `pipefail`.
