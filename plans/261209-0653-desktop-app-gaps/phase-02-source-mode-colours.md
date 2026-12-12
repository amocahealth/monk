---
phase: 2
title: "Syntax colours in source mode"
status: superseded
priority: P3
effort: "2d"
dependencies: []
---

# Phase 2: Syntax colours in source mode

> **Superseded (2026-12-11)** by [ADR 0023](../../docs/adr/0023-rust-editor-engine.md):
> the editor engine (`monk_editor::engine`) colours Markdown with
> tree-sitter and draws its own lines, so the transparent-textarea overlay
> below is not built. What is left is the engine-drawn view (PLAN.md,
> phase 4.5).
>
> **Update (2026-12-12):** the engine-drawn view exists, as the code editor's
> view (PLAN.md phase 4.6, `monk-desktop` code view on `CodeEditor`). Notes
> move onto it once Vim runs on `CodeEditor`; that work is phase 2 of
> [the code editor remainder plan](../261212-code-editor-remainder/plan.md).

## Goal

Whole-note source mode (Ctrl+E) colours Markdown (headings, emphasis, links,
tags, frontmatter) and fenced code, as live preview already colours code
blocks.

## Current state (audit 2026-12-09)

- `SourceEditor` (`crates/monk-desktop/src/ui/editor.rs:304-355`) is one
  uncontrolled `<textarea>`; a textarea cannot colour its text.
- Code blocks in live preview are coloured by `monk_editor::highlight`
  (syntect, `highlight.rs:124`, with `css()` for the theme).
- ADR 0009 dropped CodeMirror and said a highlighted source mode "can come
  back as a Rust-side tokenizer".
- Vim mode drives the textarea through `bridge.rs` (`select_in_editor`,
  `replace_in_editor`, `watch_caret`).

## Approach

Keep the textarea for input (so typing, IME, spell check and Vim keep
working) with transparent text over a `<pre>` that shows the same text
coloured. The `<pre>` is rebuilt from the text `oninput` already reads.

## Steps

1. `monk_editor::source_tokens(text) -> Vec<Span>`: Markdown spans
   (frontmatter, headings, emphasis, links, embeds, tags, callout markers,
   fenced code ranges) plus syntect tokens inside fenced code. Pure and
   unit-tested.
2. A component draws the spans in a `<pre>` behind the textarea, the same
   font, padding and wrapping; text inserted as text, never HTML.
3. Scroll sync: the textarea's scroll position copied to the `<pre>`. That
   needs a scroll listener in `bridge.rs` (the only place JavaScript may go).
4. Large notes: tokenize on input with a short debounce, and only the
   visible lines plus a margin if a 10k-line note lags.
5. Colours from the existing theme variables (light and dark).

## Tests

- Unit: span boundaries on the example vault's notes (frontmatter, nested
  emphasis, a link inside a heading, code fences with and without a
  language).
- `dioxus-ssr`: the `<pre>` holds the same text as the textarea; no HTML
  from note text.
- Manual: type fast in a long note; no lost keystrokes; Vim still works.

## Todo

- [ ] `source_tokens` in monk-editor
- [ ] Overlay component
- [ ] Scroll sync in bridge.rs
- [ ] Large-note check
- [ ] Docs: drop the line from "Not there yet"
