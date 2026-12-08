# Code review: phase 14 range (7b1831e..04c4936)

## Scope

- Commits: 449f1ec (base views), 749b1bf (tabs/splits/workspaces), f52503b (graph view),
  50b9bc4 (canvas editor), 04c4936 (PDF highlights). About 4.3k LOC over 32 files.
- Reviewed: monk-app `layout.rs views.rs graph.rs canvas.rs pdf.rs panes.rs commands.rs`,
  monk-view `layout.rs`, monk-desktop `actions.rs state.rs session.rs` and
  `ui/{layout,views,graph,canvas,pdf,mod,panels}.rs`, plus the code they call
  (`ui/markdown.rs`, `App::save`/`set_property`, `map::scope`, `Assets::share`, and the
  Dioxus 0.7.10 interpreter and diff code).
- Checks: a clean `git archive 04c4936` export. Another agent was editing the working tree
  during this review (`crates/monk-app/src/chat.rs`). On the export,
  `cargo clippy --all-targets -p monk-app -p monk-desktop -p monk-view -- -D warnings`
  was clean, `cargo fmt --check` was clean, and `cargo test -p monk-app -p monk-view -p monk-desktop`
  passed (graph tests ran, `relate` is on PATH). A throwaway probe test (since deleted)
  confirmed findings 3, 5, 9 and 10.

## Overall assessment

These areas look fine:
- Vault writes all go through approved paths: canvas through `App::save` (hash-checked, with history), cells and cards through `set_property`, PDF highlights through `save` and `apply_op(Put)`. Only `.monk/workspace.json` is written directly.
- No Cypher is built with `format!`. User queries run on `read_only().with_timeout("20s")`, which never uses the HTTP serve transport.
- The CSS is ASCII-only, no new script or `innerHTML` was added, and there are no controlled text inputs.

Two problems need fixing before merge:
- Read-only previews are not read-only. They can edit the wrong note.
- Closing or switching tabs can still throw away unsaved text when the save fails.

## Critical

None found. No unsafe code, no writes outside the vault, no injection.

## High

### 1. A task checkbox in a pane preview edits the *active* note, at the wrong offset
- `crates/monk-desktop/src/ui/layout.rs:193-196` builds `Cx { this: Some(path), ..Cx::new(..) }` with `depth: 0`.
- `crates/monk-desktop/src/ui/markdown.rs:214` disables task boxes only when `cx.depth > 0`.
- The click handler at `markdown.rs:218-220` calls `toggle_task(&ui.note().text, task.bracket)` and `apply_change`. That is the open note in the active pane, not the previewed one.
- The offsets are also relative to `embed::body(..)`, which has the frontmatter stripped.
- `e.stop_propagation()` stops the `pane-preview` click, so the pane is not activated first.
- **What goes wrong:** pane A shows `2026-12-08.md` (live), and pane B previews `2026-12-07.md`. Both come from the same daily template, so `- [ ]` sits at the same byte offset. Ticking a box in B's preview ticks the box in A and autosaves it. B does not change. If the offsets don't line up, the click silently does nothing.
- The same happens in the non-live columns of a stacked pane, which render `Preview` too.
- **Fix:** mark previews read-only. Set `depth: 1` in `Preview`, the same way `HoverPreview` (`markdown.rs:423`) and canvas cards already do. Better, add an explicit `read_only` flag to `Cx` and gate the task box on it. Also, the task handler should check `cx.this.is_none()` before it touches `ui.note()`.
- Add an SSR test that asserts the checkbox in a `pane-preview` is `disabled`.

### 2. Closing or switching tabs throws away unsaved text when the save conflicts or fails
- `actions.rs:98-105` (`show`) and the new `None` branch in `with_layout` (`actions.rs:71-78`) both run `save_now` when the note is Dirty. They then set `Status::Saved` unconditionally and replace `ui.view`.
- `save_now` can leave the status as `Conflict` (a hash mismatch) or `Dirty` (an I/O error, via the `DropGuard`). If the status was already `Conflict` (the banner is showing), no save is attempted at all.
- The note's text is then dropped.
- **What goes wrong:** an external tool (git pull, Syncthing) changes the open note while the user is typing, so the conflict banner shows. The user presses Ctrl+W, clicks another tab, uses Mod+Tab, focuses another pane, or loads a workspace. The local text is gone with no prompt.
- The cause predates this range (the old `open()`), but this range makes it much easier to hit. Tab close, tab cycle, pane focus and workspace load are all new routes into `show` and `with_layout`.
- **Fix:** in `show`, and in the `None` branch of `with_layout`, check the status after `save_now`. If it is not `Saved`, refuse the switch: show an error, keep the view, and roll back the layout change. Alternatively, keep the unsaved text and the conflict state per tab. Add a monk-app or SSR-level test for "close tab while in conflict keeps text".

## Medium

### 3. One invalid layout in `workspace.json` erases all saved workspaces and the recent list
- `Workspace.layout` and `saved` changed from `serde_json::Value` to the typed `Layout` (`panes.rs:265-271`).
- `App::workspace()` (`panes.rs:182-187`) maps any parse error to `Workspace::default()`.
- The next `touch_recent` or `save_layout` writes that default back. Both run on every tab open.
- The probe showed `{"saved":{"bad":{"direction":"up"}}}` fails the whole document with `unknown variant 'up'`.
- **What goes wrong:** a hand edit, a newer Monk build with a new `Direction` variant, or `"tabs": [1]` causes every named workspace and the recent list to disappear on the next click.
- **Fix:** deserialize leniently, so that a bad `layout` becomes `None` and bad `saved` entries are skipped. For example, read into `serde_json::Value` and convert each entry. Also refuse to save over a file that failed to parse.

### 4. In the PDF form, the "Highlight page" field can show one page while another is saved
- `ui/pdf.rs:115-121` is uncontrolled: `initial_value: "{shown}"`. Dioxus maps that to `defaultValue`, which no longer repaints once the user has typed in the field.
- Meanwhile `typed_page` is overwritten by the "Page" go field (`:77-81`) and by every highlight's page button (`:96-99`).
- **What goes wrong:** the user types 3 in "Highlight page", clicks the "Page 7" button of an existing highlight to compare, then clicks "Add highlight". The field still shows 3, but the highlight is written as page 7.
- **Fix:** don't write `typed_page` from navigation. Default the form to the shown page only when the form field is untouched, for example by bumping `form` (the key) when navigating with an untouched form, or by keeping a separate "form page was edited" flag.

### 5. Sidecar highlights don't read back what was written
- `pdf.rs:106-109` ends a highlight's note at the first line starting with `#` or `>`, and the rest of that note is skipped. The probe showed:
  - The note `"#important this matters\nsecond"` reads back as `""`. A `#tag` at the start of a line is common Obsidian style.
  - The note `"> quoted reply\nmine"` reads back as `""`.
  - A quote containing `[!quote] ... #page=9` splits into two highlights, and the quote text is lost on read.
- The file itself is intact. Only the side panel shows the wrong data, but `parse_highlights` is the only reader.
- **Fix:** end the note only at a `#`-heading (`# `, `## `, ...) or at the next `> [!quote]`. `highlight_block` should escape a quote line that starts with `[!` (or prefix it with a zero-width space). Add round-trip tests for these inputs.

### 6. The graph view runs relate and lays out the graph on the UI thread, on every mount
- `ui/graph.rs:68-90`: `run()` calls `s.app.graph_view` synchronously, from `use_hook` during the first render and from every control change.
- That means several `relate query` processes with a 20 s timeout, then `positions()` at O(n² · 220) (`monk-view/src/layout.rs`). `n` is up to 301 notes plus one node per tag, and the tags are not capped.
- `GraphView` remounts every time its tab is shown again, because `ShownView` moves between panes. So each switch back to the Graph tab reruns the whole-vault query.
- **What goes wrong:** a slow typed query freezes the window for up to 20 s. A large vault with Tags on pauses on every tab switch.
- **Fix:** run `graph_view` with `spawn_blocking`/`use_resource`, show "Loading..." meanwhile, and cache the last `Laid` per `GraphQuery`. Cap tag nodes, or count them toward `limit`.

### 7. Base table rows can no longer always be opened
- `ui/views.rs:66-82`: only column 0 opens the note, and only when it is not editable. The old table made the whole row clickable.
- **What goes wrong:** a view whose `order` starts with a `note.*` column (an editable cell) has no way to open its rows.
- **Fix:** always render an open affordance, such as a title or open cell (`row.title`) or a row-level button, independent of which columns are editable.

### 8. Board drag-and-drop is likely dead on Windows (not run)
- Dioxus desktop installs its file `drag_drop_handler` unless `with_disable_drag_drop_handler(true)` is set (`dioxus-desktop-0.7.10/src/webview.rs:411`).
- Its own doc says: "On Windows the drop handler must be disabled for HTML drag and drop APIs to work" (`config.rs:163`).
- monk-desktop never sets that option, and the board (`ui/views.rs:254-279`) is the first HTML5 drag-and-drop in the app.
- **Fix:** set the option on Windows, or move cards with pointer events, the way the canvas already does.

## Low

9. **`Layout::retain` can make the wrong pane active** (`monk-app/src/layout.rs`, `retain`). It looks the active pane up by value (`position(|p| *p == a)`). After a split, two panes are often identical: the probe showed pane 1 active, then retain made pane 0 active. Track the index while filtering instead.
10. **`Layout::split` does not call `fix()`** (`layout.rs` `split`). With an out-of-range `active`, `panes.insert(active + 1, ..)` panics ("insertion index (is 6) should be <= len (is 1)", confirmed in the probe). No current caller passes an unfixed layout, but every other mutator calls `fix()` first, so add `self.fix()` there too.
11. **When a note fails to read, the layout and the view disagree** (`actions.rs:117`). `with_layout` has already stored the new tab when `show` returns early on a read error. The strip then highlights a tab the pane is not showing, and the dead tab is saved to `workspace.json`. Roll back the layout on error, or use `View::Other` with the error.
12. **Clicks inside a preview do two things** (`ui/layout.rs:67`, `ui/views.rs` card, list, calendar and open-cell handlers). These handlers don't stop propagation. A click opens the note in the *active* pane, then the `pane-preview` handler selects the preview pane. The user ends up looking at the base, and the other pane's tab has been replaced. Base cells in previews are also fully editable, which contradicts the "read-only preview" doc. Either stop propagation in preview context or render `base_body` read-only there.
13. **Canvas drag preview and saved move round differently** (`ui/canvas.rs:112-113` computes `(x + d).round()`, `monk-app/src/canvas.rs:73-82` computes `x + d.round()`). For integer coordinates they match. With fractional coordinates, which JSON Canvas allows, the card jumps by up to 1 unit on drop. The group-membership tests in `shown_rect` and `move_node` are otherwise identical (same `node(id)`, same `inside` rectangle, same nested-group behaviour). A shared `monk_app::canvas::moved_rect(node, group, dx, dy)` used by both would make that a guarantee. A unit test asserting they agree would too.
14. **Duplicate ids in a hand-edited `.canvas` panic debug builds.** Duplicate node or edge ids become duplicate Dioxus keys (`CardView key: n.id`, `Edges key: e.id`). The same goes for duplicate tabs in a hand-edited `workspace.json`. Dioxus `debug_assert!`s unique keys (`dioxus-core-0.7.10/src/diff/iterator.rs:95-114`) and misdiffs in release. Dedupe on parse, or key by index plus id.
15. **Self-embeds in previews resolve against the wrong note** (`markdown.rs:315-317`). `![[#heading]]` resolves against `ui.note()` even when `cx.this` is set. Previews and canvas file cards make this reachable. Prefer `cx.this`.
16. **Some PDF names break the sidecar.** `sidecar_head` (`pdf.rs:44`) writes `source: "[[{pdf}]]"` without YAML escaping, so a PDF name containing `"` or `\` breaks the frontmatter. A name containing `|` or `]]` breaks the page links.
17. **`PdfView` keeps state across PDFs** (`ui/pdf.rs:20-25`). Going straight from one PDF to another reuses the component, so the page and the typed passage and note carry over. `CanvasView` handles this with its `shown_path` reset; do the same here.

## Test gaps

- The new desktop tests are SSR render checks. Nothing tests the state behaviour of `with_layout`: save before switching, the conflict path, or the `None` branch.
- Nothing checks that previews are inert.
- Nothing checks that `shown_rect` and `move_node` agree.
- There are no PDF round-trip tests for `#` or `>` notes.

## Plan follow-ups

Phase 14's checklist marks all items done. The features are in place, but findings 1, 2 and 3 should be fixed before the "Tabs / splits / stacked / workspaces" item counts as production-ready. Findings 4 and 5 affect "PDF viewer + highlight sidecar".

## Unresolved questions

- Finding 8 comes from the Dioxus docs. It was not run on Windows.
- Is a click in a preview meant to edit at all? Findings 1 and 12 assume previews are read-only, as the module doc says.

## Resolution (2026-12-08)

Fixed, with tests where the behaviour is testable without a window:

1. Task boxes tick only in the live note (`Cx::live()`: depth 0 and no `this`); previews and agent answers render at depth 1. SSR test `a_previewed_notes_task_boxes_cannot_be_ticked`.
2. `settle()` in `actions.rs`: `with_layout`, `show` and `restore_version` refuse to switch away from a note that is in conflict or failed to save; the layout stays as it was.
3. `workspace.json` is read entry by entry; a non-JSON file is kept as `workspace.broken.json` before it is replaced. Test `a_bad_entry_in_the_workspace_file_loses_only_itself`.
4. Both PDF page fields are keyed by the shown page, so they redraw when a page button changes it.
5. Sidecar lines that would misread (a quote line starting `[!`, a note line that is a heading or a `> [!` callout) are written with a leading `\` and read back without it; only real headings (`#`..`######` plus a space) end a note. Test `awkward_text_reads_back_as_written`.
6. Partly: the query and layout run on a worker thread with a round counter, so the window keeps answering. Not done: caching the result across tab switches, and a cap on tag nodes.
7. An editable first column gets an open arrow.
8. `with_disable_drag_drop_handler(cfg!(windows))`. Still not run on Windows.
9, 10. `retain` tracks the active pane by position; `split` calls `fix()` first. Unit tests added.
11. `show` returns whether it showed the file; `with_layout` rolls the layout back if not.
13. The drag preview rounds the move, as `move_node` does.
14. Canvas cards and edges are keyed by position and id; `Layout::fix` drops repeated tabs in a pane.
15. `![[#heading]]` resolves against `cx.this` when set.
16. The YAML `source` is escaped; a PDF name with `|`, `[`, `]` or `#` gets a Markdown page link instead of a wikilink.
17. `PdfView` is keyed by its path.

Not changed: 12. `.preview { pointer-events: none; }` (`monk.css`) already keeps clicks inside a preview from reaching its handlers in the webview; the click lands on `pane-preview`, which selects the pane. SSR tests cannot check CSS, which is why the probe saw the handlers.
