# The desktop app

`monk-app` is Monk's desktop window. It shows one vault: the files on the
left, the open note in the middle, backlinks and search on the right. It is
all Rust ([ADR 0009](adr/0009-dioxus-desktop-app.md)) and draws with Dioxus
in the system webview. The page loads nothing from the network.

![How the app is layered: the webview window draws state and forwards events through monk-desktop; the logic lives in monk-app and monk-editor, which have no GUI; monk-app writes files through monk-vault, owns the graph's relate serve, and reaches Claude through monk-agent.](diagrams/app.svg)

## Install on Ubuntu

A release's `.deb` installs on Ubuntu 22.04+ (and Debian 12+), on amd64
(AMD, Intel) or arm64 (Snapdragon):
`sudo apt install ./monk_*_$(dpkg --print-architecture).deb`. To build it
yourself, on the architecture you will install it on
([build/ubuntu](../build/ubuntu/README.md)):

```bash
build/ubuntu/deps.sh                        # once: apt libraries, rustup, cargo-deb, relate
build/ubuntu/build.sh                       # builds target/debian/monk_<version>-1_<arch>.deb
sudo apt install ./target/debian/monk_*_$(dpkg --print-architecture).deb
```

It puts `monk-app` and `monk` in `/usr/bin`, Monk in the app grid with its
icon, and registers `monk://` links (no `xdg-mime` step needed). It also
carries a copy of Relate in `/usr/lib/monk/relate`, which Monk uses only when
no `relate` is on `PATH`; `monk doctor` says which one runs ([ADR
0017](adr/0017-distribution-and-the-relate-dependency.md)). The package
recommends `libayatana-appindicator3-1` for the tray icon. Remove it with
`sudo apt remove monk`; vaults are never touched.

Building the package needs `cargo-deb`, `dpkg-dev` (for `dpkg-shlibdeps`),
the build libraries below, and a `relate` for this architecture to bundle:
the one on `PATH`, or set `RELATE_BIN`. `deps.sh` installs all of them. A package depends on the libraries of the Ubuntu release
it was built on, so build on the oldest release you will install it on.

## Install on Arch Linux and CachyOS

Build the package from a checkout and install it with pacman
([build/arch](../build/arch/README.md)). The same scripts build for Arch
Linux ARM on aarch64 (Snapdragon):

```bash
build/arch/deps.sh                    # once: pacman libraries, rustup, relate
build/arch/build.sh --cachyos         # or with no flag for plain Arch (x86-64) or Arch Linux ARM
sudo pacman -U target/arch/monk-*-$(uname -m).pkg.tar.zst
```

`--cachyos` builds for the best CPU baseline this machine runs
(x86-64-v3 or v4), like CachyOS's optimised repositories; the plain build
runs on any x86-64 (or any aarch64). `--cpu znver4`, `znver5` (AMD Zen 4
and 5) or `oryon-1` (Snapdragon X) tune it for one CPU family
([CPU tuning](../build/README.md#cpu-tuning)). The package installs `monk-app`, `monk`, the desktop
entry (with `monk://` links) and icons. It bundles `relate` in
`/usr/lib/monk/` when one is on `PATH` or named by `RELATE_BIN`; without
one, install Relate so `monk index` and the graph view work. Remove it with
`sudo pacman -R monk`; your vaults are untouched.

## Install on macOS and Windows

A release carries `Monk_<version>_aarch64.dmg` (Apple silicon), and
Windows installers for x64 and ARM64 (Snapdragon); on an Intel Mac, build
it yourself. [`build/macos/build.sh`](../build/macos/README.md) and
[`build\windows\build.ps1`](../build/windows/README.md) build the package
for the machine they run on, with `cargo-packager`
(`cargo install cargo-packager --version 0.11.8 --locked`) and a `relate`
for that platform to bundle (on `PATH`, or `RELATE_BIN` / `-RelateBin`).
On Windows, `build\windows\deps.ps1` installs the rest: the MSVC tools,
LLVM and rustup.

| Platform | Package | Installs |
|---|---|---|
| macOS 11+ | `target/packages/Monk_<version>_<arch>.dmg` | `Monk.app`: drag it to Applications |
| Windows 10+ x64, Windows 11 ARM64 | `target\packages\monk-app_<version>_<arch>-setup.exe` | `%LOCALAPPDATA%\Monk`, for your user only, with Start menu and desktop shortcuts and an uninstaller |

Each holds `monk-app`, `monk` and a copy of Relate in one folder
(`Monk.app/Contents/MacOS/`, or the install folder), used only when no
`relate` is on `PATH`. On Windows ARM64 that Relate is the x64 build, which
Windows runs under emulation: Relate has no ARM64 build for Windows yet
([ADR 0037](adr/0037-arm64-packages.md)). To use the `monk` command in a terminal, put it on
`PATH`:

```bash
sudo ln -s /Applications/Monk.app/Contents/MacOS/monk /usr/local/bin/monk   # macOS
```

On Windows, add `%LOCALAPPDATA%\Monk` to your user `Path`. The packages are
not signed yet: macOS asks you to confirm the first open (Control-click,
**Open**), and Windows SmartScreen shows **More info**, **Run anyway**.

There is no AppImage: see [ADR 0017](adr/0017-distribution-and-the-relate-dependency.md).
On other Linux distributions, build from source.

## Build and run

```bash
cargo build -p monk-desktop          # builds target/debug/monk-app
monk app                             # opens the vault around the current folder
monk-app ~/Notes                     # or name the vault
monk-app ~/code/app                  # any folder that is not a vault opens as a project
```

`monk app` starts the `monk-app` binary that sits next to `monk`, or the one
on `PATH`. Without an argument, `monk-app` opens `$MONK_VAULT`, else the
nearest folder above the current one that has a `.monk/`. Only one window can
have a folder open at a time; `.monk/app.lock` enforces it (a project's lock
is in its state folder).

With no vault to open (the first run, say), or one that will not open, the
window shows the **welcome screen** instead, with the reason. It lists the
vaults and folders opened before, and has a folder field: **Open folder**
opens a vault as a vault and any other folder as a [project](#projects), and
**Make it a vault** turns any folder into one (as `monk init` does; the
notes in it are not changed).

**Or load an example** (on the welcome screen and in the vault switcher,
Ctrl+Shift+O) opens an example vault built into the app. **Research
example** is `examples/research-vault`: sleep and memory across
neuroscience and machine learning, with sources, claims, evidence for and
against, hypotheses and concepts ([research.md](research.md)). The app
copies it to `<data dir>/examples/research-vault` (on Linux
`~/.local/share/monk/examples/`), makes the copy a vault and opens that.
Change the copy as you like: loading the example again opens it as you
left it. To start over, move the folder away and load it again.

## Vaults

Every vault and project you open is remembered, newest first (20 at most),
in `recent.json` in your config folder: `$XDG_CONFIG_HOME/monk/` (else
`~/.config/monk/`) on Linux, `~/Library/Application Support/monk/` on macOS,
`%APPDATA%\monk\` on Windows, or `$MONK_CONFIG_DIR`. **Vaults and folders**
(Ctrl/Cmd+Shift+O, or the sidebar button) lists the others, each marked
*vault* or *project*. Each opens in a window of its own, because a window
owns its vault's graph. **Forget** takes a folder off the list and leaves the
folder alone. Deep links (`monk://`) open vaults only.

## Projects

A folder without `.monk/` opens as a **project**: a code workspace, as in
VS Code or Zed ([ADR 0026](adr/0026-projects.md)). Monk writes nothing into
it but your own edits, so `git status` shows only those:

- Its layout, bookmarks, history and trash are in your data folder, under
  `projects/<hash of the folder's path>/` (a `folder.txt` there names the
  folder): `$XDG_DATA_HOME/monk/` (else `~/.local/share/monk/`) on Linux,
  `~/Library/Application Support/monk/` on macOS, `%LOCALAPPDATA%\monk\` on
  Windows, or `$MONK_DATA_DIR`. A moved folder starts afresh.
- The file tree follows `.gitignore` (each folder's, `.ignore`,
  `.git/info/exclude` and your global git excludes), so `target/` and
  `node_modules/` stay out of it, the quick switcher and search. Dotfiles
  such as `.github/` are listed; `.git/` is not. Folders start closed. At
  most 100,000 entries are listed.
- Saves are hash-checked and keep the replaced version in the project's
  history, as in a vault. Deletes go to the project's trash in the data
  folder, not to a `.trash/` in the repository.
- **Search** (Ctrl/Cmd+Shift+F) searches across files: case, whole word and
  regex options, results as they are found (5,000 at most), each opening its
  file at the match. **Replace all…** shows every file's change first;
  nothing is written until you press **Replace in N files**, and a file that
  changed since is left alone. With a regex, `$1` in the replacement is the
  first group.
- A project has no graph, no indexing and no agent: Today, New note, Graph,
  capture, Backlinks, Links, Mentions, Tags, Research and Agent are left out, and
  Settings shows only Appearance, Code and About. Markdown files open in the note
  editor.

Language servers run only in folders you trust (ADR 0026): the first time
one would start, a banner asks, and **Not now** keeps the folder restricted
for the window. The list is `trust.toml` in your config folder; Settings ›
Code shows it ([code-editor.md](code-editor.md#language-servers)).

## Settings

**Settings** (Ctrl/Cmd+, or the sidebar button) edits the commonly changed
keys of `.monk/config.toml`, a page per section: General (attachment and
daily-note folders, capture, and Research: add the research types), Editor (Vim keys, templates, tasks,
history), Graph, AI, Embeddings, Git, Appearance (themes, mode, accent,
zoom and CSS snippets; see [Appearance](#appearance)), Code (language
servers per language, the trusted folders, and the running servers with
their logs; see [code-editor.md](code-editor.md#language-servers)) and About
(the version, AMOCA Inc.'s copyright and the licence; read-only). Each
value is checked against its type and allowed values. Edits on several
pages (all but Appearance and Code, which apply at once and are kept
outside the vault) are saved together: **Review changes** shows the change as a diff of
the file, and **Save** writes it, but only if the file has not changed
since the diff was made. The file's comments and layout are kept. The other
keys are in [configuration.md](configuration.md).

**AI** (also the command palette's *Open AI settings*, and **AI settings**
in the agent panel) sets up the agent ([agent.md](agent.md#model-servers)):

- **Model server**: *Auto* (the default: Claude Code when it is signed in
  on this machine, else the Claude API), *Claude Code* (your Claude
  subscription through Claude Code, with no key and no address;
  [agent.md](agent.md#claude-code)), *Claude API*, *Local server* for LM Studio or Ollama
  on this machine (presets fill in their addresses), or *SGLang*, which the
  app runs itself (Linux with an NVIDIA or AMD GPU; elsewhere the choice is
  disabled and says why). Below it, the page says where requests go and
  where the credentials come from.
- **Model**: type an id, or **Test connection**, which asks the server for
  its models without saving anything and lists them to pick from. If the
  server does not answer, the page says what to do, such as start LM
  Studio's server.
- **API key**: **Save key** keeps it in the system keychain (service
  `com.amoca.monk`), never in the vault, for every vault. A key saved by an
  older build under the service `monk` is moved there the first time it is
  read ([ADR 0024](adr/0024-product-identity-and-license.md)). **Remove key**
  forgets it. For the Claude API,
  `ANTHROPIC_API_KEY` still comes first and `ant auth login` comes after.
  Most local servers need no key. Hidden for Claude Code, which signs in by
  itself.
- **Other agents on this machine**: the Antigravity CLI, the Cursor CLI and
  Grok Build, found or not. Monk does not run them yet, because each writes
  files by itself, past Monk's review ([ADR 0028](adr/0028-claude-code-provider.md)).
- **Limits**: effort (Claude only), answer length, steps per question,
  memory-write confirmation, graph query rows and timeout, and whether a
  local server may be on another machine.
- **SGLang** (in place of the key, when SGLang is chosen): the Python that
  has SGLang, tool-call and reasoning parsers, GPU memory share, context
  length, GPUs and *Start with the app*. **Check install** shows SGLang's
  version and the GPU. **Start** runs the model named under **Model** (a
  Hugging Face model such as `Qwen/Qwen3-8B`, or a folder) with the page's
  values, saved or not; the line below says *Loading* with the seconds
  spent (the first start downloads the model), *Ready*, or why it stopped,
  and **Log** shows its last lines. **Stop**, or closing the window, stops
  it and all its processes. Save the settings so the agent uses it
  ([agent.md](agent.md#sglang)).

A saved AI change or key applies to the next question, in a new
conversation; the vault need not be reopened.

**Embeddings** shows whether the local embedding model is downloaded and
can **Download** it (about 30 MB, checked against pinned digests, as
`monk model fetch` does). Run `monk index` afterwards to embed the notes.

## Deep links

`monk://open?vault=NAME&note=PATH` opens a note from another program (a
browser bookmark, a task manager). `vault` is a vault's folder name, or its
full path, and must be on your recent list: a link can never open a folder
you have not opened in Monk. `note` (or `file`, as in Obsidian) is a path
inside the vault; `.md` may be left out. The app refuses `..`, absolute
paths, hidden folders such as `.monk`, missing files, and symlinks that lead
out of the vault. A link it cannot follow opens the welcome screen with the
reason.

Every package registers the handler: the `.deb` through its desktop entry,
`Monk.app` in its `Info.plist` (macOS sends the link to the app as an
event), and the Windows installer under
`HKEY_CURRENT_USER\Software\Classes\monk` (its uninstaller removes it).
For a build from source on Linux, register it once:

```bash
install -Dm644 crates/monk-desktop/packaging/linux/monk.desktop ~/.local/share/applications/monk.desktop
xdg-mime default monk.desktop x-scheme-handler/monk
xdg-open 'monk://open?vault=Notes&note=Welcome'
```

`monk-app` must be on `PATH`. Anywhere, `monk-app 'monk://open?...'` follows
a link given as the argument.

A link for a vault that a window already has open goes to that window,
which shows the note and comes forward: the new `monk-app` leaves the link
in `app-links/` in your config folder (beside the recent list, not in the
vault, so a sync tool cannot carry it to another machine) and exits. The
window checks it again against the recent list. A link nobody picks up
within 30 seconds is dropped. A link for another vault opens a window of
its own.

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

**Properties** show above the note, each with a field for its type
(`.obsidian/types.json`, the note's type definition, else the value): text,
number, checkbox, date, date and time, a list (`a, b`), or a link
(`[[Note]]`). Text, list and link fields suggest the values other notes use
(and note titles for links). A change is written into the note's
frontmatter on Enter or when the field loses focus, and saved like any
edit; a value that does not fit the type is refused with a message. *Add a
property* adds one; **Edit YAML** opens the `---` block as source.

**Tables** are a grid. Click a cell to edit it (Tab moves on, Enter keeps,
Esc drops the change). The toolbar under the table adds and removes rows
and columns and steps a column's alignment; **Source** edits the Markdown.
A table nobody changed is written back byte for byte; a changed one is
padded so its columns line up.

**Embeds** show what they point to: `![[Note]]` the note's body,
`![[Note#Heading]]` that section, `![[Note#^id]]` that block (three embeds
deep at most; embedded tasks cannot be ticked from there). `![[x.png]]`
shows the image, `![[x.mp3]]` and `![[x.mp4]]` play, and `![[x.pdf]]` (or
`![[x.pdf#page=3]]`) shows the PDF where the webview can. A ` ```base `
block shows its views as tables, with the note as `this`. A missing target
stays a link, marked unresolved.

**Code, math and diagrams** are drawn in Rust: code blocks get syntax
colours (75 languages), `$...$` and `$$...$$` become MathML, and
` ```mermaid ` blocks become pictures. TeX with an error shows as its
source. Block ids (`^id`) are hidden, as in Obsidian.

**Hover** a link for a moment to preview its note; click the preview's title
to open it.

**Source mode** (Ctrl/Cmd+E, or *Source* beside the title) shows the whole
note as one text box, saved like any edit. Ctrl/Cmd+Z undoes and
Ctrl/Cmd+Shift+Z (or Ctrl/Cmd+Y) redoes: typing in one place is one step
(a pause, a click or five seconds of typing starts the next), and the
history lasts while the note stays open in source mode. With
`[app] vim = true` (or Vim keys in Settings), it has Vim's Normal, Insert
and Visual modes: counts; `h j k l w b e 0 ^ $ gg G`; `d c y` with a motion
or doubled; `x X r p P J`; `i a I A o O`; `v V`; `u` and `.`. A change and
what Insert mode typed after it (`cw` and the new word) undo as one step.
Other Ctrl/Cmd chords stay the app's.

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
| Ctrl/Cmd+P | Command palette: every command, with its key |
| Ctrl/Cmd+O | Quick switcher: notes (by title, path or alias) and other files |
| Ctrl/Cmd+N | New note. `Folder/Title` creates it in `Folder/` |
| Ctrl/Cmd+D | Today's daily note (from `Templates/Daily.md` if there is one) |
| Ctrl/Cmd+S | Save now |
| Ctrl/Cmd+E | Source mode on or off |
| Ctrl/Cmd+Shift+F | Search panel (in a project: search across files) |
| Ctrl/Cmd+Shift+L | Outline |
| Ctrl/Cmd+Shift+B | Bookmark the open note, or remove its bookmark |
| Ctrl/Cmd+Shift+O | Other vaults |
| Ctrl/Cmd+, | Settings |
| Ctrl/Cmd+W | Close the tab |
| Ctrl/Cmd+Tab, Ctrl/Cmd+Shift+Tab | Next, previous tab |
| Ctrl/Cmd+\\ | Split right |
| Ctrl/Cmd+G | Graph view, in a new tab |
| Ctrl/Cmd+= (or +), Ctrl/Cmd+-, Ctrl/Cmd+0 | Zoom in, out, back to 100% |
| Ctrl/Cmd+Shift+E | Show or hide the left sidebar |
| Ctrl/Cmd+Shift+R | Show or hide the right panel |
| Ctrl/Cmd+Shift+A | Agent panel |
| Ctrl/Cmd+` | Show or hide the terminal panel (opens a shell if it has none) |
| Ctrl/Cmd+Shift+T | New terminal |
| Esc | Close a dialog |

These are defaults. `[app.hotkeys]` in `.monk/config.toml` changes them, by
command id (the ids are in `crates/monk-app/src/commands.rs`):

```toml
[app.hotkeys]
"pane.outline" = "Mod+Alt+O"   # Mod is Ctrl, or Cmd on macOS
"note.save" = ""               # no key
```

When two commands want one key, the one you set keeps it.

**Tabs and panes.** Opening a file shows it in the current tab;
Ctrl/Cmd+click in the file list opens it in a new tab. A middle click or
the x closes a tab. **Split** puts a new pane beside the current one
(the palette also splits down, moves to the next pane and closes one);
the pane you clicked last is the one files open in, and the others show
read-only previews until you click them. **Stack** shows all of a pane's
tabs at once, as columns that scroll sideways. The layout is kept in
`.monk/workspace.json` and comes back when the vault opens again (tabs of
files gone since are dropped, and so is a saved layout the app cannot
read, without touching the others; a file that is not JSON at all is kept
as `workspace.broken.json` before it is replaced). A note that could not
be saved (it changed on disk, or the write failed) stays on screen: tabs
and panes do not switch away from it until it is saved or reloaded. **Save or load a workspace** (palette)
keeps the current layout under a name and switches between saved ones.

## Appearance

Monk's look is **Marine** by default: navy with a cyan accent and glow in
dark mode, a marine-blue accent in light mode. It follows the system's
light or dark setting. **Settings › Appearance** (also *Open appearance
settings* in the palette) sets, for every vault at once:

- **Theme**: Marine, Classic (Monk's earlier look), a theme installed from
  the store, or one in the vault's `.obsidian/themes/`. Each card shows a
  small preview in the theme's colours.
- **Mode**: System, Light or Dark (the palette's *Switch light and dark mode*
  cycles them).
- **Accent**: the theme's own, one of eight colours, or any `#rrggbb`.
- **Zoom**, and whether the sidebar and right panel are shown.

These apply at once and are kept in `appearance.toml` in your config folder
(see [Vaults](#vaults)), not in the vault.

**Themes from Obsidian.** **Browse themes…** (or *Browse themes* in the
palette) opens the store: Obsidian's list of community themes, with search,
Dark and Light filters, and each theme's screenshot and a live preview.
**Install and use** downloads it from GitHub; **Update** fetches it again,
**Remove** deletes it. Monk takes a theme's colours, fonts, sizes and radii,
which is most of how a theme looks, but not its layout rules or Style
Settings options: Monk's window is not built like Obsidian's. How a theme
is read and which variables apply where is in [themes.md](themes.md).

The store is the only part of the app that goes online by itself, and only
to GitHub: it fetches the list when you open it and the copy is a day old
(or on **Refresh**), a screenshot when you pick a theme, and the theme
when you install it. Nothing from the vault is sent. Offline, the store
shows the list it has; installed themes never need the network.

**Zoom** works as in Notion: Ctrl/Cmd+= (or +) and Ctrl/Cmd+- step from
50% to 200%, Ctrl/Cmd+0 goes back to 100%, and Ctrl/Cmd with the scroll
wheel zooms too (over the graph or a canvas, the wheel zooms the board
instead). When the zoom is not 100% the top bar shows it; click it to
reset. The level is kept between runs, and applies to the welcome screen
too.

**Layout.** The sidebar and right panel each hide with their button
(Ctrl/Cmd+Shift+E and Ctrl/Cmd+Shift+R), and come back from the top bar.
Drag a side's inner edge to resize it, double-click the edge to reset its
width. Folders in the file list fold with their arrow. The top bar shows
where the note is (folder › note) and whether it is saved.

**CSS snippets** restyle the app further: put `.css` files in
`.monk/snippets/` and turn them on under Appearance (the switch writes
`[app] snippets` and takes effect at once; **Reload** reads edited files
again, as does the palette's **Reload CSS snippets**). They come after the
theme, so a snippet wins. A snippet may not load anything: one with
`@import`, `image-set()` or a `url()` other than a `data:` image is refused
with the reason, after its comments and escapes are taken out, and the
page's CSP would block such a load anyway. Monk's class names are not
Obsidian's, so a snippet written for Obsidian's rules does not apply;
one that sets [Obsidian's variables](themes.md#the-names-monk-reads) does.

## Views, panels and files

**The graph view** (Ctrl/Cmd+G, or **Graph** in the sidebar) opens in a
tab of its own. It draws notes and their links from the harness graph:
the best-connected notes of the vault (up to 300), or the notes within
**Depth** links of the note named in **Around a note**. The query box
narrows it with Cypher: a statement that returns note ids as `id`
(`MATCH (n:Note) WHERE 'book' IN n.tags RETURN n.id AS id`), or the name
of a query saved in `[queries]`. Queries run read-only, with a 20 second
limit. **Tags** adds the tags as nodes. The wheel or the buttons zoom,
dragging the background pans, hovering a note lights its links, and a
click opens the note (Ctrl/Cmd+click: in a new tab). The positions are
computed in Rust (`monk_view::layout`), so the page runs no script for it.
The query and the layout run off the window's thread, so a slow query
does not freeze the app.
Without `relate` on PATH the view says so.

**Research** (for a vault with the research types; [research.md](research.md)
has every screen): the sidebar's Research section and the palette open
three tabs.
- **Library**: every `Source` in a sortable table (title, authors, year,
  venue, kind, status, citekey, ids, cited by), with filters and a health
  line (unresolved citekeys, duplicate DOIs, sources without a citekey).
  **Add sources...** reads a `.bib` or CSL-JSON file, pasted text, or a
  Zotero collection (through Better BibTeX on this computer); **Add by DOI
  or arXiv...** looks up a DOI, arXiv id, PubMed id or ISBN. An empty
  Library offers the same as **Import BibTeX or CSL-JSON...**, **From
  Zotero...** and **By DOI, arXiv or PubMed...**; **Export .bib** writes one
  for Pandoc. Each shows what it would write, and writes nothing until
  approved. **Graph** draws the citation graph: cites, co-citation or
  coupling, with a minimum weight.
- **Claims and evidence**: claims with their balance bar (evidence for and
  against, weighed by strength) and flags (unsupported, contested,
  overconfident, no data), a detail with **+ Evidence for** and **+
  Evidence against**, and the provenance down to datasets and sources; a
  board of questions (open, answered, dropped); a board of hypotheses by
  status (drag a card to change it); and the contradictions, each with
  **Open**, **Dismiss** and **Ask the agent...**, which fills the agent
  box for you to send.
- **Bridges**: alike concepts and claims in distant fields, with the
  closest passages, to accept as `same_as` or a "See also" link (reviewed
  before it is written) or dismiss; the concepts with their Wikidata and
  MeSH ids (**Find in Wikidata and MeSH...** asks the network, on that
  click only) and the same concept in other vaults' long-term memory; and
  a field map of links between fields.

Lookups use the network only when their button is pressed and keep the
answer in `.monk/cache/lookup/`. In a note, a citation (`[@walker2017]`)
shows as a chip, "(Walker 2017, p. 4)", that opens the source, and `[@`
completes citekeys. Settings › General › Research adds the research types
to the open vault, and the welcome screen's **For research** box adds them
when it makes a folder a vault.

**The right panel** has eleven panes for the open note:
- **Backlinks**, grouped by what they reach: links to the whole note
  first, then links to each heading (`[[Note#Heading]]`) in outline order,
  then links to a heading the note no longer has, marked "no such heading".
- **Links**: outgoing, including links in properties, and ones to notes not
  created yet.
- **Mentions**: places that name the note without linking to it.
- **Outline**: click a heading to go there. Its **Rename** button renames
  the heading and rewrites every `[[Note#Heading]]` and `(Note.md#Heading)`
  that points at it.
- **Tags**: click one to search for it.
- **Bookmarks.**
- **History**: saved versions. Pick one to see what restoring it would
  change, then **Restore this version**. That writes a hash-checked patch,
  and the current text is saved to the history first.
- **Search.**
- **Problems**: the language servers' diagnostics for open files
  ([code-editor.md](code-editor.md#language-servers)); F8 goes to the next.
- **Agent**: ask Claude about the vault (see below).
- **Research**: by the note's type: a source's citation, ids and who cites
  it; a claim's or hypothesis's balance, evidence and provenance; what a
  piece of evidence supports or opposes; what answers a question; a
  concept's ids and bridges; for any other note, its citations.

**Renames keep links true** ([ADR 0034](adr/0034-vfs-native-vault.md)).
*Rename or move this note* (command palette) takes a new vault path, so
`Archive/Old idea` moves the note too. Renaming a note or a heading shows
the plan first: the move and every note whose links are rewritten, as
diffs. Nothing is written until you apply it, and then each file is
hash-checked and saved to the history first. When notes were renamed
outside Monk, *Fix links to notes renamed outside Monk* plans the same
rewrites for links that still use an old name (like `monk fix-links`).

**The agent panel** (Ctrl/Cmd+Shift+A) is the same agent as `monk ask`,
with the same tools and limits ([agent.md](agent.md)). Type a question and
press Enter (Shift+Enter for a new line). The answer streams in as it is
written, with the tools it called and, folded away, its thinking. When the
agent wants to change a note it stops and shows the change as a diff:
**Approve** writes it (a hash-checked patch, history included), **Edit**
lets you change the text first, and **Reject** sends your reason back to
the agent. Every decision is logged to `.monk/agent/approvals.jsonl`, as
with `monk ask`. Writes that MCP clients queued (`monk mcp`) show up as a
count; **Review** goes through them the same way. **New** starts a
new session. The header shows the model and server in use, and **AI
settings** opens their page. For the Claude API the panel needs
credentials: save a key in AI settings, run `ant auth login`, or set
`ANTHROPIC_API_KEY`. Without them it says so and sends nothing.

Under each answer the panel lists the notes it cites as chips, with the
headings or blocks cited; a click opens the note at the first heading or
block cited. A citation that leads to
no note, heading, block or citekey is shown with a warning sign. A
` ```base ` or ` ```chart ` block in an answer draws live, with **Insert
into note** (adds it to the end of the open note) and **Save as .base**
(shows the new `.base` file first). **Save as note** on the last answer
shows the note it would write in `Answers/`, with the question and its
sources, and writes it when you approve.

The sidebar starts with the vault's name (click it for other vaults) and
a list of actions (search, today's note, new note, graph, commands,
settings), each with its key. Under them it shows bookmarked notes, pinned bases (bookmarked `.base` files)
and recent notes above the file list. Bookmarks live in
`.monk/bookmarks.toml`; recent notes and the layout live in
`.monk/workspace.json`, which git ignores.

- **Quick capture**: the box under the actions. Ctrl/Cmd+Enter puts the text
  in the vault: a new note in `Inbox/`, or a line in today's daily note,
  as `[app] capture` says (see [configuration.md](configuration.md)).
  `[app] capture_hotkey` (default Ctrl/Cmd+Alt+Space) is a system-wide
  key: from any program it brings the window forward with the cursor in
  the box. The tray icon (`[app] tray`) has **Quick capture**, **Today's
  note**, **Show Monk** and **Quit**. Both are read when the app starts.
  Where the system will not have them, the app says why and goes on: a key
  another program holds, a Wayland session (global keys reach only X11
  windows there), or Linux without the AppIndicator library (the tray).
  `monk capture` does the same as the box from a terminal; bind it to a
  desktop shortcut where the global key does not work.
- **`.base` files** open as their views, a tab per view, evaluated over
  the vault ([ADR 0007](adr/0007-base-files-for-database-views.md)). Each
  view type draws its own way: `table` (the first column opens the row's
  note, through a small arrow when that column is a property; click a
  property cell to edit it; Enter or leaving the cell writes the note's
  frontmatter, Esc drops the change), `cards` (a grid, with the view's `image` property as the cover),
  `list`, `kanban` (a column per `groupBy` value; drag a card to another
  column and only that property changes), `calendar` (a month of the
  view's `date` property, Monday first, with undated notes under it) and
  `chart` (Monk's: a bar, line, area, pie, donut, scatter, timeline chart
  or number tiles, drawn in the light or dark colours of the appearance,
  with **Show data** for the numbers; [reports.md](reports.md)).
  Every edit goes through the same hash-checked save as typing, history included.
  A ` ```base ` or ` ```chart ` block in a note draws the same way.
  **Convert Dataview queries** (command palette) shows the ` ```dataview `
  blocks it can rewrite as base blocks, and writes them when you approve.
- **Reports**: **New report** (command palette) picks a kind (briefing,
  study guide, FAQ, timeline, data report, literature review) and the
  notes (a folder, tag, `.base` view, search or names), shows how many
  notes and what Monk counted in them, and sends the request to the agent
  panel. The report comes back as a proposal to approve. A report note
  has a banner: its kind, how many sources changed since it was written
  and which citations lead nowhere, **Regenerate** (the agent proposes an
  edit), a **Document | Infographic** switch that shows the report as a
  one-page summary in place (tiles, charts in the app's look, key
  findings, sources that open their notes), and **Export HTML** and
  **PDF**, which write that page to `.monk/exports/` and open it
  ([reports.md](reports.md)).
- **Images** in the vault open in the window and embed in notes
  (`![[x.png]]`). PDFs open too (below). Audio and video play when embedded
  in a note (see Editing); opened on their own from the file list they are
  not shown yet, nor are `.ipynb` or Parquet files.
- **PDFs** open beside their highlights. The PDF itself is drawn by the
  webview, from the app's `monkfile:` protocol: no PDF library is bundled
  (pdfium needs native libraries, and a Rust renderer would only redraw
  what the webview already shows). The webview does not tell the app
  what you select, so a highlight is typed in: its page, the passage
  (copy it from the page), and your note. Highlights go in a note next
  to the PDF, `x.highlights.md` for `x.pdf`, made the first time (it
  never replaces a file) and added to with the hash-checked save. Each
  one is a quote callout linking to its page (`[[x.pdf#page=3|Page 3]]`),
  so the note reads well in Obsidian too. A highlight's **Page** button
  shows that page. Whether a page shows depends on the webview's PDF
  support (WebKitGTK on Linux may show a link instead).
- **Canvases** (`.canvas`, JSON Canvas) open as boards. Drag a card to
  move it (a group takes the cards inside it along) and its bottom right
  corner to resize it. Double-click a text card or a group to write in
  it; Esc drops the change. Double-click a file card's title to open the
  file in a new tab. **Add card** puts a text card in the middle of the
  view, and the field next to it adds a note or file. Shift+click picks
  more than one card: **Connect** joins two (with an arrow), **Group**
  boxes them. Click a link to pick it and give it a label. **Colour**
  sets one of the six JSON Canvas colours, Delete removes what is picked.
  Drag the background to pan, and use the wheel or the buttons to zoom.
  Every finished change is saved at once through the same hash-checked
  save as a note (history included); keys Monk does not know stay in the
  file, so Obsidian reads it as before. If the file changed on disk in
  the meantime, the board reloads instead of overwriting it.
- **Code files** (`.rs`, `.py`, `.ts`, `.toml`, `Makefile`, `.txt` and other
  text) open in the code editor: colours for 13 languages, several cursors
  (Ctrl/Cmd+D, Alt+click), brackets that close themselves, find and replace
  (Ctrl/Cmd+F, Ctrl/Cmd+H), go to line (Ctrl/Cmd+G). They save like notes,
  hash-checked and with history. In a trusted folder, language servers add
  problems, completion, hover, go to definition (F12), references
  (Shift+F12), rename (F2, reviewed before it is written) and formatting;
  the **Problems** pane lists every open file's errors and warnings. See
  [code-editor.md](code-editor.md).
- **Links**: a wikilink opens its note. A link to a note that does not exist
  creates it, as in Obsidian. Web links open in the browser.

## Terminals and GitHub

**Terminals** (Ctrl/Cmd+`, or **New terminal**, Ctrl/Cmd+Shift+T) open in
a panel under the editor, as in VS Code. The panel can be resized,
maximized and hidden; its programs keep running when it is hidden. Each
terminal runs a profile: your shell, Claude Code (reviewed or full),
`monk chat`, or Codex, Gemini CLI, Aider or OpenCode when installed. Run
several agents at once, each in its own terminal. A hidden terminal that
rang, ended or went quiet after printing gets a mark (●), and **Next
terminal that wants you** goes to it. **Move to an editor tab** puts a
terminal in the editor area, where split panes show several side by side.
In a project, **New agent in a worktree** gives the agent its own git
worktree and branch. See [terminal.md](terminal.md).

**GitHub.** The status bar's account chip (`@login`) shows the GitHub
account this folder uses and opens the switcher: every account the GitHub
CLI is signed in to, **Use here**, **Make gh's default**, **Commit as this
account** and **Add account…**. The right panel's **GitHub** pane lists the
repository's open pull requests and issues (**Import as note** in a vault,
**Check out** in a project, **In terminal**), publishes a folder that is
not on GitHub yet, and clones a repository into a new window. See
[github.md](github.md).

## Security

The window's Content Security Policy allows only Dioxus's own script and its
websocket on `127.0.0.1`, inline styles, `data:` images and fonts (a theme's
embedded fonts), and audio, video
and PDFs from the app's `monkfile:` protocol. That protocol serves only
files the app shared for an embed, by number (never by path), with byte
ranges for seeking. The page fetches nothing: no CDN, no remote fonts, no remote
images (the theme store's downloads are made by the app, not the page, and a
theme brings only checked variables and `data:` fonts; see [themes.md](themes.md)).
Remote images in notes show as links. The page cannot navigate away. Note
text is always inserted as text, never parsed as HTML (a test checks this).
Math is a tree of MathML elements built in Rust from an allowlist, and
Mermaid pictures are SVG rebuilt from an allowlist (no script, no links, no
outside references) and shown as `data:` images.

## Not there yet

These are tracked in [PLAN.md](../PLAN.md) (phases 2.5, 4.5, 4.6, 5 and 7)
and scheduled in the plans it links:

- several vaults in one window (each vault opens a window of its own);
- a global capture key on Wayland (bind `monk capture` to a desktop shortcut instead);
- syntax colours and several cursors inside a note's source mode (code blocks
  are coloured in live preview). Code files have both, in the code editor;
  source mode moves onto the same view once Vim runs there;
- extensions from Open VSX, and signature help, inlay hints and symbols from
  language servers ([code-editor.md](code-editor.md));
- git in the app: status, a sync button and auto-commit while it runs (the
  Git settings page is used by `monk watch` for now);
- PDF highlights made into `Claim` or `Evidence` notes;
- audio, video, `.ipynb` and data files opened on their own from the file
  list.

## Code

| Crate | Job |
|---|---|
| `monk-app` | Vault state behind the window: scan, saves, views (cell edits, board moves), capture, watching, graph sync, projects and workspace trust (`project.rs`), search and replace across files (`grep.rs`), the language servers (`lsp.rs`) and their settings (`code.rs`), the recent-vault list, deep links and their hand-off to an open window, settings, embeds, typed property fields, the media asset server, tabs and splits, the graph view's query and layout, canvas edits, the research views (`research.rs`, `discourse.rs`, `bridges.rs`), the built-in research example (`examples.rs`), terminal profiles, worktrees and the saved terminal list (`terminal.rs`), and GitHub accounts, lists, clone, publish and import (`github.rs`) |
| `monk-term` | Terminal emulation (`alacritty_terminal`), the PTY and its reader thread, screen snapshots, key and mouse encoding, link detection ([terminal.md](terminal.md)). No GUI |
| `monk-github` | The GitHub CLI: accounts, tokens kept in memory only, per-folder bindings, repositories, pull requests, issues, threads as notes ([github.md](github.md)). No GUI |
| `monk-editor` | The editor model: blocks, moves, turn into, live-preview rendering, slash menu, triggers, fuzzy matching, tables, Vim keys, the editor engine (`engine/`: rope, cursors, undo, tree-sitter Markdown) and source mode on it (`source.rs`), and the bundled renderers (syntect highlighting, math-core MathML, mermaid-rs-renderer SVG). No GUI |
| `monk-research` | The research views' logic (citations, imports, lookups, the evidence balance, contradictions, bridges), shared with the CLI ([research.md](research.md)). No GUI |
| `monk-lsp` | The language server client the app's `lsp.rs` drives ([code-editor.md](code-editor.md#language-servers)). No GUI |
| `monk-desktop` | The `monk-app` binary: Dioxus components (`ui/`), signals (`state.rs`), actions on them (`actions/`, a module per area), and `bridge.rs`, which holds the app's only JavaScript (small fire-and-forget calls for focus, carets, selection, scrolling, a terminal's size and the clipboard) |
