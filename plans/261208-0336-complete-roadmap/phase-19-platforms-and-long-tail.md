---
title: "Phase 19: Mobile, canvas drawing, slides, audio, imports, encryption, accessibility (PLAN.md phase 6, part 2)"
status: pending
priority: P3
effort: "12d"
dependencies: [14, 18]
---

# Phase 19: Mobile, canvas drawing, slides, audio, imports, encryption, accessibility (PLAN.md phase 6, part 2)

## Goal

Finish phase 6's long tail and check phase 6's exit criteria (now written
in PLAN.md).

## Current state (audit 2026-12-09)

- Nothing built for these items: no ADR 0016, no `monk-mobile`, no Roam or
  Evernote importer (`monk-vault/src/import/` has `anytype.rs`, `logseq.rs`,
  `notion.rs`), no slides, no recorder, no translations.
- Ready to build on: the canvas editor (`monk-app/src/canvas.rs`), the import
  framework and its dry-run report (`import/mod.rs`), the offline
  `monk export` page (a template for slides), and the media asset server
  (`monk-app/src/assets.rs`) for recorded audio.
- Accessibility: the app's components carry about 40 `aria-` attributes
  today; there is no audit or contrast check.

## PLAN.md items covered

- Mobile app (Dioxus mobile): capture, read, edit
- Canvas drawing cards; slides from a note; audio recorder
- Import from Roam and Evernote
- Optional encryption at rest
- Accessibility pass and translations

## Decisions first

- **ADR 0016, encryption at rest:** weighed against "plain files are the
  source of truth".
  - Options: OS disk encryption only (document it); an encrypted vault
    folder via age-encrypted files with a decrypted view in memory (breaks
    Obsidian compatibility for that vault); or `.monk/` only (graph, history).
  - Recommendation to verify: `.monk/` and history encryption opt-in; note
    files stay plain unless the user picks an "encrypted vault" that Obsidian
    cannot open, clearly labelled.

## Prerequisites (blocked here)

- **Mobile:** Android SDK/NDK (`ANDROID_HOME`) or Xcode are not installed on
  this machine. The code can be written against the `monk-app` core and
  compiled for the host, but an emulator/device run is recorded as blocked,
  with the install command, until a toolchain exists.

## Files

- Create:
  - `docs/adr/0016-encryption-at-rest.md`
  - `crates/monk-mobile/` (Dioxus mobile shell over `monk-app`)
  - `crates/monk-vault/src/import/{roam.rs,evernote.rs}` (ENEX XML, Roam JSON)
  - `crates/monk-editor/src/slides.rs`
  - `crates/monk-i18n` or a `fluent` setup in `monk-desktop`
- Modify:
  - canvas model (drawing cards: freehand strokes as SVG paths in a JSON Canvas `file` node or a Monk extension key that Obsidian ignores)
  - `monk-desktop` (audio recorder via the webview's MediaRecorder, saved as an attachment through `FileOp`; the recorder needs the microphone permission, never network)
- Docs: parity statuses, `docs/app.md`, `docs/vault-format.md`

## Steps

1. ADR 0016, then implement the chosen option.
2. Imports: Roam JSON → notes (block refs → `^id`, `((uid))` → `[[Note#^id]]`). Evernote ENEX → Markdown (HTML → MD, attachments decoded). Both write through `FileOp` with a dry-run report.
3. Slides: split on `---` → offline HTML deck (self-contained, CSP-locked, no CDN).
4. Canvas drawing cards in the canvas editor.
5. Audio recorder.
6. Accessibility: keyboard reachability, ARIA roles, contrast check. Translations: fluent bundles, English + one more locale to prove the path.
7. Mobile shell: capture/read/edit on the `monk-app` core.

## Tests

- Import fixtures (small Roam JSON, small ENEX) → expected Markdown.
- Slides output has no `https://`.
- Encryption round trip, plus a wrong-key error.
- `dioxus-ssr` accessibility assertions (labels present).

## Success criteria

- The phase 6 exit criteria are written in PLAN.md and checked. Mobile is recorded as blocked on the toolchain, if still true.

## Todo

- [ ] ADR 0016 + encryption implementation
- [ ] Roam + Evernote import
- [ ] Slides from a note
- [ ] Canvas drawing cards
- [ ] Audio recorder
- [ ] Accessibility pass + translations
- [ ] Mobile shell (device run blocked until a toolchain exists)
- [ ] Docs + PLAN.md ticks
