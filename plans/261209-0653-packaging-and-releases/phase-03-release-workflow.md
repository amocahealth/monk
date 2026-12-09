---
phase: 3
title: "Release workflow"
status: pending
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

- [ ] release.yml with the SHA-256 checkout
- [ ] Draft release with SHA256SUMS
- [ ] Signing when secrets exist
- [ ] macOS/Windows build jobs in ci.yml
- [ ] README + development.md
