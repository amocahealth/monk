# 0023. Source mode runs on a Rust editor engine: a rope, cursors, undo and tree-sitter Markdown

- Status: Accepted
- Date: 2026-12-11

## Context

[ADR 0009](0009-dioxus-desktop-app.md) dropped CodeMirror and, with it, four
things in source mode: syntax colours, Vim mode, several cursors, and speed
on large notes. Vim came back as a state machine over the textarea's text
(`monk_editor::vim`), with its own stack of whole-text copies for `u`. Three
problems remained:

- **Undo did not hold.** The webview's own undo is lost whenever Rust draws
  the textarea again (a reload from disk, a mode switch) or writes into it
  (`setRangeText`), and Vim's stack copied the whole note for every change.
- **No colours, no cursors.** A `<textarea>` can show neither, and a
  tokenizer kept beside it would be a second Markdown parser.
- **Large notes.** Every key copied and diffed the whole note.

Those are an editor's model: text with cheap edits, cursors that follow
changes, grouped undo, and syntax that stays up to date as the text changes.
That model is pure logic, so it belongs in a GUI-free crate with the rest of
the editor (ADR 0009).

## Decision

- **`monk_editor::engine`** is the source editor's model:
  - **Text:** a rope (`ropey`, line breaks `\n` only), with byte offsets on
    `char` boundaries, as everywhere in Monk.
  - **Cursors:** any number of selections, kept sorted and merged. Carets
    land on grapheme boundaries (`unicode-segmentation`), so a letter with
    its accent or an emoji with its skin tone moves as one.
  - **Edits:** every edit is a `ChangeSet`. Edits from outside the engine
    are checked (inside the text, forwards, on character boundaries) and
    refused with an `EditError`. Each edit returns the change sets it made,
    so the app keeps its own copy of the text (the one it saves) in step.
  - **Undo:** grouped. Typing in one place is one step until a pause, a
    cursor move, another kind of edit, or five seconds of typing. A host can
    hold a group open (Vim's Insert mode). The history keeps 1,000 steps.
  - **Syntax:** tree-sitter's Markdown grammars (`tree-sitter-md`).
    - The note is cut into regions that parse the same alone as in the whole
      note: a region starts after a blank line, at column 0, outside
      frontmatter, fences and HTML blocks, and never at a `---` line.
    - Each region's tree is kept by a hash of its text, so an edit parses
      only the region it touched.
    - A property test checks region parsing against one parse of the whole
      note.
  - **Display:** lines in chunks (one per top-level block) with classes,
    selections and carets. A chunk's id comes from its text, so a view
    redraws only what changed. Text is inserted as text nodes, never HTML.
  - **Input:** a sync protocol (`engine::input`) for a hidden textarea that
    takes keys, input methods and the clipboard while the engine draws the
    text.
- **`monk_editor::vim::drive`** runs Vim on the engine. Vim's changes are
  undoable edits, `u` is the engine's undo, and one Insert-mode session
  (with the change that began it, as in `cw`) is one step.
- **Source mode today (`monk_editor::source`).** The textarea stays the
  input surface: it types, selects, scrolls and handles input methods. The
  engine is its model:
  - It keeps the undo history: Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y,
    and Vim's `u`.
  - It runs Vim.
  - It says what to write back into the textarea.
- **Next: an engine-drawn view.** It draws `display` chunks, with the
  hidden-textarea input sync, and brings Markdown colours and several
  cursors to source mode. It needs someone to run the GUI and try it (mouse
  hit-testing, input methods, scrolling), so it lands on its own.

## Consequences

- The editing logic is unit-tested and property-tested in `monk-editor`.
  The property tests run every command, outside edits, reloads and undo
  over text with CRLF, tabs, accents, CJK and emoji. They check that the
  app's copy of the text equals the engine's, that cursors stay valid, and
  that undoing everything gives back the start.
- This supersedes ADR 0009's consequences for source mode: Vim and undo are
  back, and colours and cursors are next, without a second parser.
- Three new dependencies: `ropey`, `tree-sitter` with `tree-sitter-md` (C
  code compiled by `cc`), and `unicode-segmentation`.
- Known limits, tracked in PLAN.md:
  - A region is parsed again whole on each edit inside it. Incremental
    parsing inside a region (`Tree::edit`) waits for a note that needs it.
  - Vim still works on a copy of the text for each key.
  - Columns count graphemes, not display width (CJK is two columns wide).
