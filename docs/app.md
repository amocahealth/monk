# The desktop app

`monk-app` is Monk's desktop window. It shows one vault: the files on the
left, the open note in the middle, backlinks and search on the right. It is
all Rust ([ADR 0009](adr/0009-dioxus-desktop-app.md)) and draws with Dioxus
in the system webview. The page loads nothing from the network.

## Build and run

```bash
cargo build -p monk-desktop          # builds target/debug/monk-app
monk app                             # opens the vault around the current folder
monk-app ~/Notes                     # or name the vault
```

`monk app` starts the `monk-app` binary that sits next to `monk`, or the one
on `PATH`. Without an argument, `monk-app` opens `$MONK_VAULT`, else the
nearest folder above the current one that has a `.monk/`. The folder must be
a Monk vault (`monk init` first). Only one window can have a vault open at a
time; `.monk/app.lock` enforces it.

On Linux the build needs the WebKitGTK and GTK development packages, e.g.
on Debian/Ubuntu:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev
```

macOS and Windows use the system webview and need nothing extra.

## Editing

A note is a column of Markdown blocks: paragraphs, headings, list items,
quotes, code, tables. Every block is rendered (wikilinks, tags, embeds,
callouts, tasks, highlights), except the one you click. That block becomes
its Markdown source in a plain text box, as in Obsidian's live preview.

| In a block | Does |
|---|---|
| `/` | Slash menu: headings, lists, to-do, quote, code, callout, table, divider, date and time, link, and every note in the templates folder |
| `[[` | Link to a note (fuzzy over titles, paths and aliases); `]]` is added |
| `#` | A tag already used in the vault |
| ↑ ↓, Enter or Tab, Esc | Move in a menu, take an item, close it |
| Esc, or Ctrl/Cmd+Enter | Stop editing the block |

Each block has a handle (⠿) on its left. Drag it to move the block, or
click it for **turn into**, **duplicate**, **move up/down** and **delete**.
A click on a task's box ticks it. Clicking under the last block starts a new
one.

The frontmatter is shown as a table of properties above the note. To change
it, edit the `---` block, which works like any other block.

## Saving

The note is saved 0.6 s after you stop typing (Ctrl/Cmd+S saves at once).
The status line shows *Edited*, *Saving…* or *Saved*.

- A save writes only if the file is still the version the app read
  (hash-checked, atomic), and the version it replaces goes to
  `.monk/history/` first, so `monk history` and `monk restore` can undo it
  ([ADR 0008](adr/0008-history-snapshots.md)). While you type, the app keeps
  one version per note per 5 minutes (`[history] save_interval_secs`), like
  Obsidian's file recovery; a version written by another program is always
  kept.
- When another program changes the open note and you have no unsaved
  edits, the app loads the new version. If you have unsaved edits, the status
  line shows **Changed on disk since you opened it** with two choices:
  - **Load the disk version** drops your edits.
  - **Keep mine** writes them over the disk version. That version is still
    saved in the history first.
- The file list, backlinks and search follow changes made outside the app.
  While it runs, the app also brings the harness graph up to date after
  every change, so `monk watch` is not needed alongside it. It keeps the
  graph open in `relate serve` meanwhile, so `monk` commands run beside the
  app write through it instead of waiting for the lock
  ([ADR 0014](adr/0014-relate-transport.md)).

## Everything else

| Key | Does |
|---|---|
| Ctrl/Cmd+O or P | Quick switcher: notes (by title, path or alias) and other files |
| Ctrl/Cmd+N | New note. `Folder/Title` creates it in `Folder/` |
| Ctrl/Cmd+D | Today's daily note (from `Templates/Daily.md` if there is one) |
| Ctrl/Cmd+Shift+F | Search panel |
| Esc | Close a dialog |

- **Quick capture**: the box under the buttons. Ctrl/Cmd+Enter puts the text
  in the vault: a new note in `Inbox/`, or a line in today's daily note,
  as `[app] capture` says (see [configuration.md](configuration.md)).
  Outside the app, `monk capture` does the same; bind it to a system
  shortcut.
- **`.base` files** open as their views (tabs over a table) and are
  evaluated over the vault ([ADR 0007](adr/0007-base-files-for-database-views.md)).
- **Images** in the vault open in the window and embed in notes
  (`![[x.png]]`). Other files (PDF, `.canvas`) are listed but not shown yet.
- **Links**: a wikilink opens its note. A link to a note that does not exist
  creates it, as in Obsidian. Web links open in the browser.

## Security

The window's Content Security Policy allows only Dioxus's own script and its
websocket on `127.0.0.1`, inline styles, and `data:` images. Nothing is
fetched: no CDN, no fonts, no remote images. Remote images in notes show as
links. The page cannot navigate away. Note text is always inserted as text,
never parsed as HTML (a test checks this).

## Not there yet

These are tracked in [PLAN.md](../PLAN.md), phase 4:

- several vaults in one session (vault switcher);
- a tray icon and a global capture hotkey;
- tabs and split panes;
- the outline, tags and bookmarks panes;
- editing base cells, and the board, cards and calendar views;
- the canvas editor, the PDF viewer and the graph view in the app;
- source-mode syntax highlighting and Vim mode.

## Code

| Crate | Job |
|---|---|
| `monk-app` | Vault state behind the window: scan, saves, views, capture, watching, graph sync |
| `monk-editor` | The editor model: blocks, moves, turn into, live-preview rendering, slash menu, triggers, fuzzy matching. No GUI |
| `monk-desktop` | The `monk-app` binary: Dioxus components (`ui/`), signals (`state.rs`), actions on them (`actions.rs`), and `bridge.rs`, which holds the app's only two lines of JavaScript |
