# CLI reference

```
monk [--vault PATH] <COMMAND>
```

`--vault` (or `MONK_VAULT`) picks the vault. Without it, Monk walks up from the
current directory to the nearest folder that contains `.monk/`.

`monk --version` prints the version, then "Monk by AMOCA Inc." and the
copyright line; `monk --help` ends with the copyright line. HTTP requests
Monk makes (the Claude API, model downloads, Neo4j, `relate serve`) send
`User-Agent: Monk/<version> (AMOCA Inc.)`.

## `monk init [PATH] [--preset PACK]`

Makes `PATH` (default `.`) a vault. It creates `.monk/config.toml` and
`.monk/.gitignore`. If the folder has no Markdown at the top level, it also adds
a `Welcome.md`. Running it again does nothing. Existing notes are never touched.

`--preset research` also adds a type pack (see `monk types packs`) to the new
vault, as `monk types add` would: it creates the pack's type definitions and
templates and adds its property types to `.obsidian/types.json`, never
changing a key already there. On a folder that is already a vault it only
points at `monk types add`, which shows what it writes first.

## `monk index [--full]`

Scans the vault and syncs the harness graph. Notes whose files haven't changed
(same BLAKE3 hash) are skipped. Links and tags are rebuilt only where they can
have changed: for notes that changed, and for notes linking to a name (path,
file name or alias) that a new, removed, renamed or re-aliased note has or had.
`--full` rewrites every note and every link and tag, also for files that did
not change. A graph indexed by a version of Monk that reads files
differently is rewritten like that on its own, by any sync (the CLI,
`monk watch` or the app), and says so. The sync is one transaction, and a
sync with nothing to change writes nothing. Syncs from several processes take
turns through `.monk/sync.lock`, so one never writes an older scan over a
newer one.

```
indexed 5 notes: 1 added, 1 updated, 2 unchanged, 0 removed, 1 renamed
  renamed Concepts/Second Brain -> Archive/Second Brain Method
11 links (3 to missing notes), 10 tag uses
2 note(s) link to a renamed note by its old name; `monk fix-links` shows the fix
```

The last line appears only when some link still uses a renamed note's old
name (see [Renames](#renames)).

Files that can't be read (for example, not UTF-8) are reported as warnings and
skipped.

When an embedding model is set up (`[embed]`, `monk model fetch`), the index
also embeds the chunks of notes that changed, for semantic search:

```
embeddings: 3 chunk(s) embedded, 41 kept, 1 removed
```

Without a model this step is skipped silently. `monk watch` does the same
after every change.

## `monk watch [--debounce MS]`

Indexes once, then keeps the harness graph current while you write: after every
burst of changes it re-scans the vault and syncs, with the same incremental,
transactional sync as `monk index`. Stop it with Ctrl-C. A sync that is
interrupted rolls back.

While it runs it keeps the store open in `relate serve` (`[graph] serve`,
[ADR 0014](adr/0014-relate-transport.md)). Other `monk` commands write through
it instead of waiting for the store's lock, and each sync is faster.

```
indexed 5 notes: 5 added, 0 updated, 0 unchanged, 0 removed, 0 renamed
watching /home/me/notes (debounce 500 ms, Ctrl-C to stop)
Projects/Monk.md: 0 added, 1 updated, 0 removed, 0 renamed (5 notes, 62 ms)
Spaced Repetition.md: 1 added, 0 updated, 0 removed, 0 renamed (6 notes, 82 ms)
Projects/Monk.md, Archive/Monk.md: 0 added, 0 updated, 0 removed, 1 renamed (6 notes, 58 ms)
  renamed Projects/Monk -> Archive/Monk
2 note(s) link to a renamed note by its old name; `monk fix-links` shows the fix
```

- **Debounce:** a batch closes once no change has arrived for `--debounce` ms
  (default 500). During a continuous stream of changes, such as a
  `git checkout` or a sync client, it closes after 5 s anyway, so the graph
  never falls far behind.
- **What wakes it:** creating, writing, renaming or deleting a `.md` file, and
  creating, moving or deleting a folder. Writes under `.monk/`, `.git/`,
  `.obsidian/`, `.trash/` and `node_modules/`, editor lock and backup files
  (`.#x.md`, `x.md~`), attachments and metadata-only changes (`touch`) are
  ignored. Saving a file without changing its content prints nothing.
- **Errors don't stop it.** If another process holds the graph store, the sync
  retries 3 times. If it still fails, the error is printed and the next change
  tries again.
- **Renames and moves are tracked.** See [Renames](#renames) below. The
  old-name hint is printed again only when the number of notes it applies to
  changes.
- **Auto-commit:** with built-in git on (`monk git init`), it commits every
  `[git] auto_commit_minutes` and, with `auto_push`, pushes.
- **Large vaults on Linux:** each folder uses one inotify watch. If `watch`
  fails to start with a watch-limit error, raise the limit:
  `sudo sysctl fs.inotify.max_user_watches=524288`.

## Renames

A note's id is its path, so moving or renaming a file changes its id. When a
sync sees a note vanish and a note with **exactly the same content** appear,
it treats that as a rename: the graph node keeps its identity (and anything
attached to it, such as future agent memory), gets the new id, and remembers
the old one in `former_ids`. `monk index` and `monk watch` print
`renamed <old> -> <new>`.

A note **edited and moved in one step** is a rename too, printed with
`(edited)`, when all of these hold:

- it kept its file name (a move) or its folder (a rename);
- at least half of its body is unchanged: the share of three-word sequences
  the two versions have in common, out of the longer one (git's default
  threshold for renames);
- no other vanished or appeared note is as close a match.

It is not a rename (but one note removed and one added) when:

- the file changed folder *and* name *and* content in one step;
- more than half of the body changed;
- either version has fewer than 8 three-word sequences of its own, not
  counting text it shares with other notes in the new note's folder: a
  short note, or one that is mostly a template (daily notes), says too
  little to tell it apart from another;
- one sync sees more than 250,000 candidate pairs (a checkout replacing a
  whole folder): then only identical content counts;
- several vanished or appeared notes match equally well, so the pairing
  would be a guess.

Old names still work in `monk links` and `monk map`: a name that matches no
current note is looked up among former names.

## `monk fix-links [--apply]`

Links still written with a renamed note's old name, such as `[[Second Brain]]`
after `Concepts/Second Brain.md` became `Archive/Second Brain Method.md`, point
at nothing. `monk fix-links` indexes, then shows the change to each note as
a unified diff (three lines of context, the line number on the left):

```
Projects/Monk.md
  @@ -8,5 +8,5 @@
      8   # Monk
      9
     10 - A local-first second brain written in Rust. See [[Second Brain]] for the
     10 + A local-first second brain written in Rust. See [[Second Brain Method]] for the
     11   idea behind it.
Welcome.md
  @@ -9,5 +9,5 @@
     ...
+2 -2 line(s) in 2 note(s) would change; run `monk fix-links --apply` to write them
```

Every command that shows a change before writing it (`fix-links`, `mv`,
`restore`, `git restore`, `git pull`, `conflicts resolve`) uses this form.

Without `--apply` it writes nothing. With `--apply` it writes each note, then
re-indexes. The rules (see
[ADR 0005](adr/0005-vault-edits-are-reviewed-patches.md)):

- **Only broken links change.** A link is rewritten only if it resolves to no
  note today and its name is the former id or former file name of exactly one
  note. A link that now reaches a different note is left alone.
- **Only the link target changes.** Headings (`#Part`), display text
  (`|shown`), the embed `!` and every other byte of the file stay as they were.
  Links in code blocks and inline code are not touched.
- **The new name is as short as works:** the file name when it alone reaches
  the note, otherwise the full path. Markdown links (`[x](path.md)`) get the
  full path, written the way the old link was: spaces as `%20`
  (`[x](My%20Note.md)`, Obsidian's style), or as they are inside angle
  brackets (`[x](<My Note.md>)`).
- **Your edits win.** If a note changed after `fix-links` read it, it is
  skipped with a warning. Run the command again.
- **Writes are atomic:** a temporary file next to the note, with the note's
  permissions, renamed over it.

## `monk mv <NOTE|PATH> <TO> [--apply]`

Move or rename a note, an attachment or a folder and fix the links to it, in
one reviewed step. The first argument is a note's id, file name or alias, or
the vault path of any file or folder (`Attachments/cat.png`, `Projects/`);
`TO` is a vault-relative path. A folder (`Archive/`, or one that exists)
keeps the name, and a note gets `.md` if it is missing:

```
$ monk mv "Knowledge Graph" Concepts/Graphs
move Concepts/Knowledge Graph.md -> Concepts/Graphs.md
Books/Dune.md
  @@ -12,4 +12,4 @@
     ...
     15 - Ecology as the hidden protagonist. Compare with [[Knowledge Graph]]: everything
     15 + Ecology as the hidden protagonist. Compare with [[Graphs]]: everything
     16   is connected to everything else.
...
+4 -4 line(s) in 3 note(s) would change; run again with --apply to move and write them
```

- **Every link keeps reaching the note it reaches now.** Monk resolves every
  link as it is today and as it would be after the move; only links whose
  answer changes are rewritten. That covers links to the moved note
  (`[[Projects/Monk]]` after `Projects/` → `Archive/`) and links to *another*
  note that the move would take over (moving a note to `Plan.md` pins
  `[[Plan]]` elsewhere to `[[B/Plan]]`). A link by file name or alias that still
  works is left alone.
- Rewrites follow the `fix-links` rules below: only the target changes, the
  shortest name that works, never inside code, Markdown links in the style
  they were written (`%20` or `<...>`).
- **Attachments** resolve like notes: by exact path, else by the shortest
  path that ends with the link's (`![[cat.png]]`, `![[img/cat.png]]`).
  Wikilinks get the shortest name that still works; Markdown links
  (`![](img/cat.png)`, `[pdf](<Files/a b.pdf#page=2>)`) get the full new
  path. A note keeps its `.md` extension and nothing else can take one.
- **A folder** moves with everything in it, hidden files included (not
  `.git`, `.obsidian` and the other folders Monk skips, nor symbolic links,
  which are reported and left). The destination must not exist yet: folders
  are not merged. The dry run lists every file.
- Only links are rewritten. A plain path in a property
  (`cover: Attachments/dune.svg`), a canvas's file cards and a `.base`
  filter such as `file.inFolder("Projects")` keep the old path, as in
  Obsidian.
- With `--apply`: the files are moved (never over an existing file, and only
  if they have not changed since they were read), the graph is re-indexed so
  each note keeps its identity as a rename, then the link fixes are written
  and the graph is re-indexed again. If a file could not be moved, the link
  fixes are not written and the command says so. A moved folder is then
  removed, with its subfolders, where they are empty; moving a single file
  keeps its folder.

## `monk rm <NOTE|PATH> [--apply]`

Move a note or any other file (an attachment, a `.base`) to `.trash/` at the
vault root, as Obsidian does. The file keeps its path inside the trash
(`Projects/Old.md` → `.trash/Projects/Old.md`; `Old 1.md`, ... if that is
taken). The dry run names the notes that link to it, whose links will then
point at a missing note. `.monk/trash.jsonl` records where each file came
from and when.

## `monk trash list` / `monk trash restore <PATH> [--to PATH] [--apply]`

`list` shows what is in `.trash/`, most recently deleted first, with the
original path when it differs. `restore` moves a file back to where it came
from (or to `--to`), never over an existing file. Monk does not empty the
trash; delete files from `.trash/` yourself when you are sure.

## `monk history <NOTE>` / `monk restore <NOTE> <VERSION> [--apply]`

Monk keeps earlier versions of notes in `.monk/history/`
([ADR 0008](adr/0008-history-snapshots.md)): `monk watch` saves each new
version of a note it sees, and every write Monk makes (`fix-links`, `mv`,
`rm`, `restore`, a save in the desktop app) saves the version it replaces
first. App saves of the app's own earlier saves are throttled to one version
per note per `[history] save_interval_secs` (default 300).

```
$ monk history Graphs
Concepts/Graphs.md
    1  2026-12-08 01:00:00  watch      281 B  ad07fbe0da36  (current)
    2  2026-12-08 00:59:58  watch      269 B  7cfb86092e15
```

`monk restore Graphs 2` (or a hash prefix of at least 4 characters, `7cfb`)
shows the lines that would change; `--apply` writes them, after saving the
current version, so a restore can itself be undone. `NOTE` may also be the
path of a note that no longer exists; restoring it creates the file again.
Retention is set by `[history]` in the config; `monk index` and `monk watch`
prune old versions.

## `monk git …`: built-in git

Opt-in per vault ([ADR 0010](adr/0010-sync-with-git-and-file-sync-tools.md)).
Monk drives the `git` program; your remote, SSH keys and credential helpers
work as they do for `git`. Monk never asks for a password (it sets
`GIT_TERMINAL_PROMPT=0`).

| Command | What it does |
|---|---|
| `monk git init` | Make the vault a repository (or adopt the one it is), exclude `.trash/` and Monk's local state in `.git/info/exclude`, and set `[git] enabled = true` |
| `monk git status` | Branch, upstream, ahead/behind, uncommitted changes |
| `monk git commit [-m MSG]` | Commit every change (the default message lists the files) |
| `monk git log [NOTE] [-n N]` | Commits, newest first; with `NOTE`, those that changed it (following renames) |
| `monk git restore <NOTE> <REV> [--apply]` | Put a note back as it was in a commit, as a reviewed patch |
| `monk git pull [--apply]` | Fetch and show what the upstream changes; `--apply` writes it and records the merge |
| `monk git push` | Push to the upstream |
| `monk git sync [--apply]` | Commit, fetch, show incoming changes; `--apply` pulls them and pushes |

**Pulls are reviewed writes.** Git never touches the working tree. Monk
computes the merge with `git merge-tree`, lists each incoming file, and with
`--apply` writes them through `monk_vault::edit`: hash-checked, atomic, the
replaced version saved to `.monk/history/` (reason `sync`), deletions moved to
`.trash/`. Then it records a fast-forward or a merge commit.

![A reviewed git pull: start from a clean tree and fetch; compute the merge with git merge-tree, which touches no files; review every incoming file; write each through monk-vault as a FileOp, hash-checked and saved to history; record the merge with git plumbing; re-index.](diagrams/git-pull.svg)

```
$ monk git sync
committed 653f2b2bb1b6  monk: Welcome.md
origin/main brings 2 change(s) (merge)
  M Concepts/Second Brain.md  (+2 -0)
  C Welcome.md: both changed it; theirs goes to Welcome (conflicted copy origin-main 2026-12-08 0816).md
run again with --apply to write these changes (each replaced file is saved to the history first)
```

- **Conflicts never put markers in a note.** If both sides changed a file,
  yours stays and theirs is written next to it as a conflict copy, which
  `monk conflicts` settles. If one side deleted a file the other changed,
  the changed version is kept.
- A pull needs a clean tree, so commit first (`sync` does). If a file changes
  between the preview and `--apply`, it is skipped and the merge is not
  recorded; run `monk git sync --apply` again.
- An upstream that changes `.git/`, `.trash/` or Monk's local state is
  refused; Monk names the paths and you pull with `git` yourself.
- The branch needs an upstream: push it once with `git push -u origin main`.
- `monk watch` commits every `[git] auto_commit_minutes` (default 10) while
  it runs, and pushes too with `auto_push = true`. It never pulls.

## `monk github …`: GitHub accounts, repositories, pull requests and issues

Through the GitHub CLI (`gh`), signed in with `gh auth login`; Monk keeps
no GitHub token ([ADR 0036](adr/0036-github-through-gh.md),
[github.md](github.md)). Every subcommand takes `--folder DIR` (default:
the vault, else the current folder).

| Command | What it does |
|---|---|
| `monk github accounts` | Every account gh is signed in to, by host (`*` gh's active one), and the one this folder uses, and why |
| `monk github use [LOGIN] [--host H]` | Make this folder (and the folders in it) use an account for `monk git` pushes and pulls, gh and Monk's terminals. Without `LOGIN`, show the account in use |
| `monk github use --clear` | Drop this folder's own account: gh's active one (or a folder above's) holds again |
| `monk github use … --gh-default` | Also make it gh's active account for its host (`gh auth switch`), for every terminal on this computer |
| `monk github use … --identity` | Also set the repository's `user.name` and `user.email` (in `.git/config`) to the account's name and no-reply address |
| `monk github repos [OWNER]` | Repositories of `OWNER`, or of the folder's account |
| `monk github clone <OWNER/NAME> [DIR]` | Clone into a new folder `NAME` in `DIR` (default: here), as the folder's account, over SSH when gh uses SSH |
| `monk github publish [--name N] [--public] [--apply]` | Create a private (or public) repository from the folder, add it as `origin`, and push. Starts git and makes a first commit when needed. Shows what it will do until `--apply` |
| `monk github prs` / `monk github issues` | The repository's open pull requests (draft, checks) or issues, cached in `.monk/cache/github/` |
| `monk github import <N\|#N\|URL> [--pr] [--apply]` | Show an issue or pull request, with its comments, as a note in `GitHub/` (or as an update of the note already imported from it); `--apply` writes it |

```
$ monk github use work-me
/home/me/work-notes now uses @work-me
/home/me/work-notes uses @work-me (bound to this folder)
$ monk git push
github: as @work-me
```

`monk git pull`, `push` and `sync`, and `monk watch`'s automatic push, run
as the folder's account over HTTPS (a token from gh, given to git by
environment, never on its command line). An SSH remote keeps using your SSH
key. If a folder is bound to an account gh no longer has, they stop with
an error instead of pushing as someone else.

## `monk conflicts` / `monk conflicts resolve <COPY> --keep original|copy|both [--apply]`

Sync tools keep both versions of a file two devices changed. `monk conflicts`
lists the copies it recognizes, with the file each one copies:

| Tool | Copy name |
|---|---|
| Syncthing | `Plan.sync-conflict-20261208-153000-ABCDEFG.md` |
| Dropbox, Nextcloud, ownCloud, Obsidian, `monk git pull` | `Plan (… conflicted copy …).md` |

`resolve` settles one, dry run first:

- `--keep original`: the copy goes to `.trash/`.
- `--keep copy`: the original gets the copy's content (a patch), then the copy
  goes to `.trash/`. If the original is gone, the copy is renamed to it.
- `--keep both` (notes only): the copy's lines that the original lacks are
  added after the lines they replace (a line union, like git's
  `merge=union`), then the copy goes to `.trash/`. Tidy the result by hand.

## `monk publish [-o DIR] [--all] [--open]`

Builds a static site from the notes whose properties say `publish: true`
(`--all` takes every note except `publish: false`). Host the folder anywhere:
it loads nothing from elsewhere.

- One page per note, with its tags and the published notes that link to it;
  a home page (`[publish] home`, then a list of every page), a graph page
  (the `monk map` views, each node opening its page) and client-side search.
- **Nothing private leaks.** A link to a note that is not published shows
  only its text: no link, path or content. `%%comments%%` are dropped (an
  unclosed `%%` hides the rest of the note). HTML in a note is shown as text.
  Frontmatter is not shown.
- Embedded and linked attachments (images, PDFs, other files) are copied to
  `assets/`; `.base` and `.canvas` files are not published.
- Every page carries a Content-Security-Policy that allows only the site's
  own files; remote images in notes become links.
- Every page names its maker in a `<meta name="generator" content="Monk by
  AMOCA Inc.">` tag; nothing about Monk is shown on the page.
- The output (default `[publish] out`, `.monk/site/`) must be under `.monk/`
  or outside the vault, and is replaced on each run. Monk refuses a non-empty
  folder it did not make (it leaves a `.monk-site` marker in its own).

## `monk export <NOTE> [-o FILE] [--pdf] [--open] [--infographic]`

Renders one note as a single self-contained HTML page (style inside, images
as `data:` URIs, links to other notes as text), with a print stylesheet.
Default output: `.monk/exports/<note>.html`. `--pdf` prints it with a local
headless Chromium-family browser (Chromium, Chrome, Edge, Brave; or the one
`MONK_BROWSER` names) to `.monk/exports/<note>.pdf`. Without one, open the
HTML and print it.

Its ` ```base ` and ` ```chart ` blocks are run when the page is made and
shown as tables and chart images "as of" that day; a Cypher chart reads
the harness graph, read-only.

`--infographic` makes a one-page summary instead (for a report; any note
works): kind, title and date, a summary callout, number tiles, the charts,
the key findings with their citations as chips, and the sources
([reports.md](reports.md#infographic)). Default output:
`.monk/exports/<note>.infographic.html` (or `.pdf`).

## `monk export --bundle DIR | --json FILE [--folder F] [--tag T]`

Exports many notes: all of them, or those in `--folder` (and below) or with
`--tag` (or a tag nested under it).

`--bundle DIR` copies the notes as they are, with every attachment they link,
embed or name in a property, to `DIR`, a new or empty folder outside the
vault. It then opens the copy and resolves every link again: links to notes
left out of the bundle are listed, and a link that worked in the vault but
not in the bundle fails the command.

`--json FILE` (`-` for stdout) writes one JSON document:

```json
{"format": "monk-export", "version": 1, "notes": [
  {"id": "Books/Dune", "path": "Books/Dune.md", "title": "Dune", "type": "Book",
   "tags": ["book"], "aliases": [], "properties": {"rating": 5},
   "links": [{"target": "Frank Herbert", "to": {"note": "People/Frank Herbert"},
              "kind": "link", "heading": null, "block": null, "alias": null, "property": "author"}],
   "tasks": [{"line": 12, "mark": " ", "status": "todo", "text": "reread", "due": "2026-12-20", "...": "..."}],
   "blocks": [{"id": "edges", "line": 8, "text": "..."}],
   "word_count": 120, "body": "# Dune\n..."}]}
```

A link's `to` is `{"note": id}`, `{"file": path}` for an attachment, or
`null` when nothing has that name. `version` changes only when a field
changes meaning or goes away.

## `monk import notion|logseq|anytype <PATH> [--into FOLDER] [--apply]`

Imports an unzipped export into the vault folder `FOLDER` (default
`Notion`, `Logseq` or `AnyType`). Lists every file it would create and
anything it skips; creates them only with `--apply`, never over an existing
file, then re-indexes. Links between imported pages become `[[wikilinks]]`
to where the pages land, and attachments are copied with their links.

| From | What happens |
|---|---|
| Notion ("Markdown & CSV") | The 32-character ids go from file and folder names. A database's row pages get their `Key: Value` lines as properties (`Yes`/`No` as checkboxes, numbers, dates as `YYYY-MM-DD`, relations as links, `Tags` as a list), and each database becomes a `.base` table over its rows (`_all.csv` is used when present) |
| Logseq (the graph folder) | Page properties (`key:: value` at the top) become frontmatter, `alias::` → `aliases`, `tags::` → `tags`. A block's `id::` becomes a `^id`, so `((uuid))` and `{{embed ((uuid))}}` become `[[Page#^uuid]]` links and embeds. `TODO`/`DOING`/`DONE`/`CANCELED` become tasks, `SCHEDULED`/`DEADLINE` their `⏳`/`📅` dates. `a___b.md` goes to `a/b.md`. Journals become the vault's daily notes (by its daily-note settings) and links to journal titles follow them. `.org` pages are skipped |
| AnyType ("Markdown", with properties) | Frontmatter is kept; the object's `Type` (or `Object type`) becomes `type:`, and each type gets a `.monk/types/<Type>.toml` with its properties' kinds, from `*.schema.json` files when the export has them, else from the values. Object ids after names are dropped; `files/` is copied |

The importers were built from each app's documented export and tested on
small hand-made exports; check a large import with the dry run first.

## `monk import dataview [--folder F] [--keep-original] [--apply]`

Rewrites ` ```dataview ` blocks as ` ```base ` blocks that give the same
rows ([vault-format.md](vault-format.md#dataview-queries)): `TABLE` and
`LIST` (`WITHOUT ID`, `AS`), `FROM` (tags, folders, `[[links]]`, `and`,
`or`, `-`), `WHERE`, `SORT`, `GROUP BY`, `LIMIT` and the common functions.
Each converted block is checked by parsing it as a base. A block that
cannot be converted (`TASK`, `CALENDAR`, `FLATTEN`, `dataviewjs`, an
unknown function) is listed with its line and left as it is. Prints the
diffs; `--apply` writes them (hash-checked, the old versions in
`.monk/history/`) and re-indexes. `--keep-original` keeps each old block in
a `%%` comment above the new one. `--folder` limits it to one folder.

## `monk import bib <FILE> [--into FOLDER] [--apply]`

Reads a BibTeX, BibLaTeX or CSL-JSON file (as Zotero, Mendeley, JabRef and
Paperpile export them) into `Source` notes, in the `Source` type's folder
(default `Sources`, or `FOLDER`), and an `Author` note for each author the
vault has no note for. Shows each file with its diff and a summary
(`8 new, 1 updated, 15 new authors`); writes only with `--apply`, then
re-indexes.

A work the vault already has (same citekey, DOI, arXiv id, PubMed id or
ISBN) only gets the properties it leaves empty, and its abstract if it has
none; a value that differs is kept and reported as a `note:`. Importing the
same file twice changes nothing. An entry that cannot be read is reported
by line (`line 19: ...`) and the rest are imported. A missing citekey is
made from the first author, year and first title word (`walker2017sleep`).
No network. See [research.md](research.md).

## `monk cite <ID> [--apply]`

Adds the work a DOI, arXiv id, PubMed id or ISBN names (a link to one
works too) as a `Source` note, or fills the one the vault has. Network:
only the identifier is sent, to doi.org (DOIs, and arXiv through its
DataCite DOI), NCBI or Open Library, with Monk's user agent; the answer is
kept in `.monk/cache/lookup/`, so asking again stays offline. Shows the
note; writes only with `--apply`.

## `monk contradictions [--all] [-f text|json]`

Lists contradictions among claims and evidence, most severe first: a note
that both supports and opposes one target; a hypothesis whose `status` goes
against its evidence; evidence against a claim newer than all its support;
a claim both supported and opposed. Evidence weighs by `strength` (weak or
unrated 1, moderate 2, strong 3). Contradictions dismissed in the app
(`.monk/research/dismissed.toml`) are left out unless `--all`. JSON rows:
`{kind, target, why, severity, for, against, notes, key, dismissed}`.

## `monk provenance <NOTE> [-f text|json]`

Where a claim (or any note) comes from: its balance and flags, then a tree
of the evidence for and against it, what that was derived from, the
experiments that produced it and the protocols and datasets they used, down
to the sources. A note reached twice is expanded once (`, above` the second
time).

```text
Sleep consolidates declarative memory (Claim)
  for 6, against 0, net +6
  supports Sleep after learning improves recall (Evidence)
    derived from Overnight recall result (Result)
      derived from Overnight recall dataset (Dataset)
      ...
```

## `monk bridges [--min X] [-f text|json]` / `--link N [--apply]` / `--dismiss N`

Suggests bridges between fields: concepts, claims and hypotheses whose text
is alike (at least `--min`, default 0.6) but which are in different fields,
or three or more links apart in one; and notes that carry the same Wikidata
or MeSH id but are not `same_as`. Each line names both notes, their fields,
the similarity and the distance, then the closest passage from each. Notes
are compared with the `[embed]` model on this computer (the hashed model
gives lower similarities: try `--min 0.3`). `--link N` shows the
`same_as: [[...]]` write for suggestion N and writes it with `--apply`;
`--dismiss N` stops suggesting it.

## `monk concepts [list]` / `monk concepts lookup <NOTE> [--pick N [--apply]]`

`monk concepts` (or `monk concepts list`) lists every concept and field with its fields (or the
field its links put it in), Wikidata and MeSH ids and `same_as` links.

`lookup` searches Wikidata (`wbsearchentities`, then each item's MeSH id,
P486) and MeSH for the note's title. Network: only the title is sent;
answers are cached in `.monk/cache/lookup/`. `--pick N` shows the write
that sets `wikidata` and `mesh` from candidate N; `--apply` writes it.

## `monk canvas <FILE> [-f text|html|json] [-o PATH] [--open]`

A JSON Canvas (`.canvas`): its cards, the notes and files on it (with
`(missing)` for what is gone) and its edges. `-f html` draws it as one
offline page (pan with the mouse, zoom with the wheel; default
`.monk/views/canvas-<name>.html`); `-f json` prints what the graph stores.

## `monk links <NOTE>`

`NOTE` can be an id (`Projects/Monk`), a title or a file name; matching is
case-insensitive. The command prints outgoing links (`(missing)` marks targets
with no note), then links that are property values by property and position
(`items: 1. Books/Dune` for a collection), then backlinks.

## `monk attachments [--orphans] [-f text|json]`

Every file that is not a note, a `.base` or a `.canvas`, with the notes that
link, embed or name it in a property (`cover: Attachments/dune.svg`).
`--orphans` lists only the unused ones. The last line says where new
attachments go ([vault-format.md](vault-format.md#attachments)).

## `monk mentions <NOTE> [--link [N,...]] [--apply]`

Places where other notes use the note's title or an alias as plain words
(case-insensitive, whole words; not in links, code, URLs, tags or
`%%comments%%`), numbered, with the line. `--link` plans turning all of them
into links, `--link 1,3` only those; `[[Name]]` when the words match the
name exactly, else `[[Name|words]]`. Writes with `--apply`.

## `monk merge <INTO> <FROM> [--apply]`

Appends FROM's text to INTO (FROM's properties are added where INTO has
none, and lists such as `tags` are joined), points every link to FROM at
INTO, keeping `#Heading` and `#^block` parts since that text now lives in
INTO, and moves FROM to `.trash/`. Shows the new text and every link change;
writes only with `--apply`. If a note changed since it was read, nothing is
trashed.

## `monk extract <NOTE> <HEADING> [--title T] [--apply]`

Moves the section under HEADING (to the next heading of the same or a higher
level) into a new note in the same folder, named T or the heading, and puts
`[[New note]]` in its place. Links to that heading now go to the new note;
links to headings and blocks inside the section get the new note's name.
Refuses if the new note exists. Writes only with `--apply`.

## `monk outline <NOTE> [-f text|json]`

The note's headings, indented by level, with their line numbers; headings in
code blocks and comments are left out.

## `monk random [--open]`

Prints the path of a random note; `--open` opens it with the system's
default app.

## `monk map [NOTE] [-d DEPTH] [--limit N] [--tags] [--tag T] [--folder F] [--query NAME] [-f html|mermaid|json] [-o PATH] [--open]`

(With `--cites`, the citation graph: see below.)

Draws your notes as a **mind map** and as a **graph**. With `NOTE`, the map
covers everything within `--depth` links of that note (default 2, max 5),
following links in both directions. Without it, the map covers the most
connected notes of the whole vault. `--limit` (default 300) caps the number of
notes; when it cuts, the closest notes are kept and the command says so.
`--tags` adds a node for each tag.

Filters limit which notes appear:

| Filter | Keeps |
|---|---|
| `--tag T` | Notes tagged `T` or a tag nested under it (`--tag project` keeps `#project/alpha`) |
| `--folder F` | Notes anywhere under folder `F` |
| `--query NAME` | Notes whose ids the saved query `NAME` returns in a column `id` (`[queries]` in the [config](configuration.md)); it runs read-only |

Repeat `--tag` or `--folder` to allow any of several values. Different filters
combine: a note must pass all of them. A missing note appears when a note in
the map links to it. A centered map always shows its center note, and walks
only through notes that pass.

```bash
monk map "Second Brain"            # -> .monk/views/second-brain.html
monk map "Second Brain" --open     # ...and open it in your browser
monk map --tags -o ~/vault-map.html
monk map Monk -d 1 -f mermaid      # paste into a note; Obsidian renders it
monk map Monk -f json | jq '.nodes | length'
monk map --tag project --folder Work   # project notes filed under Work/
monk map --query reading -f mermaid    # a saved query as the scope
```

**HTML** (default): one self-contained file. It loads nothing from the network,
and a Content-Security-Policy enforces that, because it holds your note titles
and links. It is written to `.monk/views/<note>.html` (git-ignored) unless you
pass `-o`.

| View | What you see |
|---|---|
| Mind map | A radial tree: the note in the middle, each ring one link further out. Dashed lines are cross-links outside the tree (toggle them). The *Depth* slider collapses outer rings; `+N` marks hidden children |
| Graph | Force-directed layout of the same notes and every link between them; drag nodes to rearrange |

In both views: colour shows a note's first tag; hollow dashed circles are
missing notes (linked but not written yet). Click a node for details (tags,
links in and out, *Open file*). Double-click a node, or use *Center here*, to
re-center the mind map on it. Scroll to zoom and drag to pan. Keys: `m`/`g`
switch views, `/` searches (Enter jumps to the first match), `f` fits the map
to the screen, `Esc` clears the selection.

**Mermaid** (`-f mermaid`): a `mindmap` block. A mind map is a tree, so only
the shortest-path tree from the note is drawn. Cross-links are dropped, and
characters Mermaid can't hold (brackets, quotes, `#`) are removed from labels.
Missing notes are drawn as clouds, tags as hexagons. Without `NOTE`, the root is
the vault's name. Monk prints the block and never writes it into a note; paste
it where you want it.

**JSON** (`-f json`): `{center, nodes: [{key, label, kind, path, tags, depth}],
edges: [{from, to, kind}], truncated}`. Node keys are the note id, `?name` for
missing notes and `#name` for tags.

### `monk map --cites [cites|co-citation|coupling] [--min-weight N]`

The citation graph instead, read from the vault (no graph store needed):
`cites` draws each note and the sources it cites (`[@key]` citations and
`cites`/`sources` properties); `co-citation` joins sources cited by the
same note, weighted by how many notes do; `coupling` joins notes that cite
the same sources. `--min-weight` leaves out lighter pairs. Sources are
labelled `Walker 2017`; a citekey no note has is a missing node. Formats
and `--out` as above; HTML goes to `.monk/views/cites.html` (or
`co-citation.html`, `coupling.html`).

## `monk capture [TEXT]`

Put a thought into the vault in one step. With `[app] capture = "note"` (the
default) each capture is a new note in the inbox folder, titled by its first
line, with a `created` property. With `"daily"` it becomes a line in today's
daily note. Without `TEXT` it reads standard input, so it can be bound to a
system shortcut or used in a pipe:

```
$ monk capture "Call the printer people"
created Inbox/Call the printer people.md
$ echo "Read about CRDTs" | monk capture
created Inbox/Read about CRDTs.md
```

## `monk types [-f text|json]`

List note types: the ones defined in `.monk/types/` and the ones notes use
(`type: Book`), with how many notes have each and the properties a
definition expects, with the relation a link property carries
(`supports  link, multiple, SUPPORTS`). Notes in the templates folder are
not counted.

```
$ monk types
Book (4 notes)  folder Books, template Templates/Book.md
  author    link, required
  status    text, required
  rating    number
...
Collection (1 note)
  items  link, multiple, required
```

## `monk types packs` / `monk types add <PACK> [--apply]`

`packs` lists the type packs Monk ships. `add` adds one to the vault: a type
definition per type in `.monk/types/`, a template per type in
`<templates>/<Pack>/` (`Templates/Research/` by default), and the property
types they declare in `.obsidian/types.json`. It only creates: a definition
or template the vault already has is kept (`keep`) and its own property
types win. Without `--apply` it lists what it would create and shows the
`types.json` diff; adding a pack twice does nothing.

```
$ monk types add research --apply
create .monk/types/Source.toml
create Templates/Research/Source.md
...
added 27 file(s); new types: Source, Author, Concept, Field, Question, ...
```

The research pack is described in [research.md](research.md).

## `monk new <TYPE> <TITLE> [--var NAME=VALUE]... [--apply]` / `monk new --zettel [TITLE]`

Create a note of a type: in the type's `folder`, from its `template` (or
`Templates/<TYPE>.md` if there is one), with `type:` set and every property
the type lists (empty). Templates are filled as described in
[vault-format.md](vault-format.md#templates): `{{title}}`, `{{date}}`,
`{{type}}`, `{{prompt:Question}}` and the rest. A prompt is answered with
`--var "Question=answer"`, or asked on the terminal; one left unanswered
stays empty, with a warning. If the type names property types
`.obsidian/types.json` does not list, they are added, so Obsidian shows the
same types; keys already there are never changed. The dry run shows the
note and the `types.json` diff; `--apply` creates them and re-indexes. An
existing note is never replaced: the command refuses.

`--zettel` makes a unique note instead, named by the time
(`202612091430 TITLE.md`): folder, name format and template come from
Obsidian's unique note creator (`.obsidian/zk-prefixer.json`), else
`[zettel]`. A name already taken moves on a minute.

## `monk check [-f text|json]`

Check every note (except templates) against its type and the vault's
property types, and the definitions against `types.json`:

```
$ monk check
Books/Bad.md: author: Book requires author
Books/Bad.md: rating: should be a number, is "great"
Error: 2 problem(s) found
```

It reports unreadable type files, definitions that disagree with
`types.json` (`types.json` wins), notes of an undefined type (when the vault
defines any), missing required properties and values of the wrong type. The
exit status is 1 when it finds anything, so it can run in CI or a git hook.

## `monk today` / `monk daily [DATE]` / `monk week [DATE]` / `monk month [DATE]`

Print the path of the daily, weekly or monthly note holding today (or
`DATE`), creating it first if needed from its template. Folders, name
formats and templates follow Obsidian: the Periodic Notes plugin's settings
for each period it enables, else the core Daily notes settings
(`.obsidian/daily-notes.json`) for days, else Monk's `[app] daily_folder`,
`[periodic]` and `Templates/Daily.md`, `Weekly.md`, `Monthly.md`
([configuration.md](configuration.md)). In the template, `{{date}}` is the
first day of the period and `{{title}}` the note's name.

```
$ monk week 2026-12-09
Daily/2026-W50.md
```

## `monk day [DATE] [-f text|json]`

What is on a day (`YYYY-MM-DD`, `today`, `tomorrow`, `yesterday`): its
daily note, notes whose date properties or links name it, and tasks due,
scheduled, started or done on it.

```
$ monk day 2026-12-15
2026-12-15
  due          Tasks/Write the types guide.md
  due          Daily/2026-12-07.md:9  [ ] Draft the [[Write the types guide|types guide]] 📅 2026-12-15
```

## `monk tasks [QUERY] [-f text|json]`

List tasks (`- [ ]` items, see
[vault-format.md](vault-format.md#tasks)), soonest due first, as
`PATH:LINE  [mark] text`. QUERY combines:

| Term | Keeps |
|---|---|
| `status:open` (default), `status:all`, `status:todo`, `status:done`, `status:in_progress`, `status:cancelled`, `status:other` | Tasks with that status; open is anything not done or cancelled |
| `due:DATE`, `due:before:DATE`, `due:after:DATE` | Due on, before or after DATE (`YYYY-MM-DD`, `today`, `tomorrow`, `yesterday`) |
| `due:none`, `due:any` | Without or with a due date |
| `path:FOLDER` | Tasks in notes under that path |
| other words | Tasks whose text holds them all (any case) |

## `monk done <TASK> [--apply]`

Mark a task done: `[ ]` becomes `[x]` and, with `[tasks] done_date` (the
default), `✅ YYYY-MM-DD` is added (before a `^block-id`). TASK is
`PATH:LINE` or words that match exactly one open task; when several match,
they are listed. The dry run shows the diff; `--apply` writes it, after a
history snapshot, only if the note did not change since.

## `monk base <FILE> [--view NAME] [--block N] [-f table|json|csv|svg]`

Evaluate a database view of an Obsidian `.base` file over the vault
([ADR 0007](adr/0007-base-files-for-database-views.md)) and print it. The
first view is used unless `--view` names another. FILE may also be a note:
then the view comes from its ` ```base ` block (the first, or the `--block`th,
counting from 1), and `this` in the block's expressions is that note. What
Monk evaluates is in [vault-format.md](vault-format.md#database-views-base).

```
$ monk base Reading.base
All books (table): 4 of 4 notes
Name                          author                 Status       Rating      finished
----------------------------  ---------------------  -----------  ----------  ----------------
Dune.md                       [[Frank Herbert]]      done         5           2026-11-28
...
----------------------------  ---------------------  -----------  ----------  ----------------
Filled: 4                                                         Average: …  Latest: 2026-12-03
```

The table ends with the view's summaries under their columns. A grouped view
(`groupBy`, such as a kanban board) prints each group as `# label (count)`
with that group's summaries, then its rows. A view with a `date` (a
calendar) adds the notes per day, and those without a date. `-f csv` adds the
summaries as a last row. `-f json` has everything: `rows`, `summaries`,
`groups` (indexes into `rows`), `days`, `undated` and `warnings`. A chart
view (`type: chart`) prints its numbers; `-f svg` prints the chart as SVG,
and `-f json` has it under `chart`.

## `monk chart <NOTE> [--block N] [-f table|json|svg] [-o FILE] [--dark]`

Runs a note's ` ```chart ` block (the first, or the `--block`th, counting
from 1; [vault-format.md](vault-format.md#charts)) and prints its numbers
as a table, its data as JSON, or the chart as SVG (`--dark` for dark
colours). A `cypher:` block runs on the harness graph, read-only, capped at
`[agent] query_rows`; a statement that writes is refused. `-o` writes to a
file.

```
$ monk chart Dashboard.md -f svg -o sources.svg
```

## `monk app`

Open the desktop app on the vault. It starts the `monk-app` program next to
`monk` (or on `PATH`); build it with `cargo build -p monk-desktop`. See
[app.md](app.md).

## `monk search <QUERY> [-l N] [-f text|json]`

Searches the notes with Obsidian's search syntax and prints each match with
up to three matching lines (and their line numbers). Notes whose title holds
the words come first, then those with the most matching lines. `-l` caps the
notes shown (default 10).

| Query | Matches notes where |
|---|---|
| `spice melange` | both words appear, in the path or the text (case is ignored) |
| `"the spice must flow"` | the phrase appears |
| `spice OR melange` | either appears (`a b OR c` is `(a b) OR c`) |
| `-draft`, `-(a OR b)` | the word, or the group, does not |
| `(a OR b) c` | parentheses group |
| `/\bspice\w*/` | a regular expression matches (Rust `regex` syntax, size-limited) |
| `file:dune` | the file name holds `dune` |
| `path:Books/` | the vault path holds `Books/` |
| `content:monk` | the text (not the path) holds `monk` |
| `line:(spice water)` | one line holds both |
| `block:(spice water)` | one paragraph (or heading) holds both |
| `section:(arrakis spice)` | one section, a heading to the next, holds both |
| `tag:#book`, `tag:book` | the note has the tag, or one nested under it (`book/scifi`) |
| `task:reread`, `task-todo:`, `task-done:call` | a task (open, done) holds the words; alone, has one |
| `match-case:Monk`, `ignore-case:` | the part after it matches with case, or without |
| `[author]` | the property is set |
| `[author:herbert]`, `[status:(read OR reading)]` | a value (or a list item) holds the text |
| `[status:null]` | the property is empty or absent |

Everything else is a word: `foo:bar` with an unknown operator is searched as
written. Quote a value to keep its spaces or parentheses. The search reads
the files, not the graph, so it works before `monk index`. The desktop app's
search uses the same syntax.

### `monk search --semantic [-l N] [-f text|json] <TEXT>`

Finds notes by meaning: the text is embedded and compared with every chunk
of every note (a heading's section, split into paragraphs of about
`[embed] chunk_chars`). One line per note, best first, with the passage that
matched and its score (0.5 is unrelated, 1 identical):

```
0.68  Books/Dune.md  Dune
      Ecology as the hidden protagonist. Compare with [[Knowledge Graph]]: ...
```

It indexes and embeds first, so it never reads a stale graph. It needs an
embedder: `monk model fetch` once for the local model, or `[embed] model =
"hash"` for a lexical one with no download ([ADR 0012](adr/0012-embedding-provider.md)).
Notes in the templates folder (`[app] templates`) are left out. Put the flags
before the text: everything after the first word is the query.

## `monk suggest-links [--min-score S] [--per-note N] [-l N]` / `--pick N,... [--apply]` / `--dismiss N,...`

Lists note pairs whose meaning is close (the mean of their chunk vectors
scores at least `--min-score`, default `[embed] suggest_min_score` = 0.8) and
that are not linked either way, numbered best first, at most `--per-note`
(default 3) for each note and `-l` (default 20) in all:

```
  1. 0.85  Write the types guide → Welcome to Monk
  2. 0.83  Knowledge Graph → Welcome to Monk
```

The pairs are stored as `SUGGESTED_LINK` edges. `--pick 2` shows the patch
that adds `- [[Welcome]]` under `## Related` in the first note (the heading
is made at the end when missing); with `--apply` it is written as a reviewed
patch (history first) and the suggestion is marked `applied`. `--dismiss 1`
marks a pair `dismissed`: it is never suggested again. Numbers refer to the
last listing and keep naming the same pairs until the next one, however many
you pick or dismiss in between. A number already settled is refused. A pair
the note has linked since the listing is marked `applied` with no edit. A
patch skipped because the note changed leaves its pairs open. A note whose
name holds `#`, `|`, `^`, `[` or `]` is linked with a Markdown link
(`[Title](path.md)`), because a wikilink cannot hold those characters.

## `monk model fetch` / `monk model status`

`fetch` downloads the local embedding model, Model2Vec `potion-base-8M`
(about 30 MB), from Hugging Face at a pinned revision, checks each file's
BLAKE3 digest, and keeps it in the user cache
(`$XDG_CACHE_HOME/monk/models/potion-base-8M`, or `[embed] model_dir`). Files
already there and intact are not fetched again. Monk downloads nothing on its
own. `status` says where the model is and what the graph's chunks were
embedded with. Both work outside a vault.

## `monk stats`

JSON counts: `notes`, `tags`, `missing`, `links`, `missing_links`.

## `monk query <CYPHER> [--param NAME=VALUE]... [--write [--apply]]`

Runs one openCypher statement against the harness graph and prints one JSON
object per row. It is **read-only** unless you pass `--write`. `--param`
gives a `$parameter`: `VALUE` is read as JSON when it parses (`5`, `true`,
`["a","b"]`), else as text. Repeat it for more.

`--write` writes **to your notes through the graph** ([vfs.md](vfs.md)).
Monk first brings the graph up to date, then tries the statement in a
transaction it rolls back. It shows what the statement changed as file
edits (a diff, new notes, renames, trashes), or lists the changes that do
not round-trip to Markdown and why. `--apply` writes the edits, hash-checked
and with the old versions saved to `.monk/history/`, then re-indexes. A
refused write exits with an error and writes nothing. A write that touches
only the agent's working memory (`Entity`, `Observation`, `Session`) is
written to the graph, as before.

```bash
monk query "MATCH (m:Missing)<-[:LINKS_TO]-(n) RETURN m.name AS wanted, count(n) AS refs ORDER BY refs DESC LIMIT 10"
monk query "MATCH (h:Heading {id: \$h})<-[r:REFERS_TO]-(n) RETURN n.id, r.line" --param 'h=Projects/Monk#Goals'
monk query --write "MATCH (n:Note {id: 'Books/Dune'}) SET n.p_status = \$s" --param s=finished
monk query --write --apply "MATCH (n:Note {id: 'Concepts/Second Brain'}) SET n.path = 'Concepts/Second brain (PKM).md'"
```

## `monk promote [SCOPE] [--tag T] [--folder F] [--id ID] [--query NAME] [--with-body] [--apply]`

Copies notes into long-term memory, the memory store shared by your vaults
(`<data dir>/memory/graph`), keyed `<vault>:<note id>`, with their tags,
typed-note entities and links ([memory.md](memory.md)). `SCOPE` names a
`[memory.scopes]` entry; the flags add to it, and a note matching any of
them goes (`--folder /` is every note). Without `--apply` it lists the notes
and says how many are new, updated or kept (the stored copy is newer), how
many stale links would go and which notes would be archived; with it, it
writes all of that in one transaction. Bodies go only with `--with-body` or
`bodies = true`. Needs no Neo4j.

With `--suggest [-n N]` it lists, numbered, the notes that look ready for
long-term memory and why ("5 backlink(s), linked from 5 folders, type
Book"), from the weights in `[memory.suggest]`; notes this vault has
promoted and dismissed ones are left out. `--pick 1,3` runs the dry run
above on those (`--apply` promotes them); `--dismiss 2` keeps them off
later lists. Nothing is promoted by default
([memory.md](memory.md#suggestions)).

## `monk recall <CYPHER> [-p/--param NAME=VALUE]... [-l N] [--neo4j]`

Runs a query against long-term memory, opened read-only (a write is
refused), and prints rows as JSON lines, at most `-l` rows (default
`[memory] row_limit`). `-p` values are read as JSON when they parse.
`--neo4j` asks the Neo4j backup instead, in a read session.

## `monk memory status | path | snapshot | login`

`status`: where the memory store is, this vault's name in memory, per vault
how many notes are promoted, how many archived and when it last promoted,
when the store was last backed up and where the backup's password comes
from, the backup schedule and the snapshots. `path`: the store's folder.
`snapshot`: a copy of the store in one file, in a `snapshots/` folder next
to the store (`<data dir>/memory/snapshots/<time>.rl` unless `[memory] store`
moves it; `relate clone`); then only the newest `[memory] keep_snapshots`
are kept.

`login [--uri URI] [--user USER]`: saves the Neo4j backup's password in the
OS keychain (account `neo4j-backup:<host>`), read from standard input and
not shown at a terminal, and writes the address and user (never the
password) to the env file: the vault's `.monk/neo4j.env` if it has one,
else `<data dir>/memory/neo4j.env`.

## `monk memory backup [--apply]`

Copies the memory store into the Neo4j backup (`[neo4j] enabled`, the env
file in [configuration.md](configuration.md#neo4j-env-file); Neo4j 2026.x).
Without `--apply` it prints `relate push`'s plan; with it, it pushes (notes
replaced, newer wins; entities and tags gain properties), removes the
relationships the pushed notes no longer have, and records the time. A
server on another machine must use TLS (`neo4j+s://`, `bolt+s://`,
`https://`).

## `monk memory restore (--from-neo4j | --from-snapshot FILE) [--apply]`

Pulls long-term memory from the Neo4j backup (`relate pull`), or copies a
snapshot (`relate clone`), into a new store beside the memory store, checks
it against the constraints and prints what each holds. With `--apply`
the pulled store replaces the memory store, which is kept as
`graph.before-restore-<time>`. Also how memory promoted into Neo4j before
[ADR 0029](adr/0029-relate-first-memory-neo4j-backup.md) moves into the
memory store.

## `monk ask <QUESTION> [--thinking]` / `monk chat [--thinking]`

The agent ([agent.md](agent.md)): Claude reads the vault with its tools
(search, read, links, read-only Cypher, and long-term memory once something
is promoted) and answers with `[[wikilink]]` citations, streamed. A change it
wants (an edit as a diff, a new note, something to remember) is shown on the
terminal and waits for `a`pprove, `e`dit (in `$EDITOR`) or `r`eject with an
optional reason that goes back to Claude. Without a terminal (piped input),
every proposal is rejected. Each decision is appended to
`.monk/agent/approvals.jsonl` before anything is written; edits go through
the same hash-checked, history-keeping path as `monk mv` and friends.
`monk chat` keeps one session; an empty line or Ctrl-D ends it. Transcripts
go to `.monk/agent/sessions/<id>.jsonl` and a `Session` node.
`--thinking` shows Claude's thinking summaries, dimmed, on stderr.

Credentials, first found: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, a
key saved from the app's AI settings (the system keychain), the
`ant auth login` profile (`ant auth print-credentials --access-token`).
`ANTHROPIC_BASE_URL` overrides the endpoint unless `[agent] base_url` is
set. With `[agent] provider = "local"` the agent talks to LM Studio or
Ollama on this machine instead, with that server's saved key or none
([agent.md](agent.md#model-servers), ADR 0021). With `"sglang"` it asks
the SGLang server the app started ([agent.md](agent.md#sglang), ADR 0022);
`monk` itself never starts one. `MONK_NO_KEYCHAIN` keeps Monk from reading
the keychain.

## `monk report new <KIND> …` / `monk report check <NOTE>` / `monk report list`

Reports ([reports.md](reports.md)). `new` asks the agent for a report of
KIND (`briefing`, `study-guide`, `faq`, `timeline`, `data-report`,
`literature-review`) over the notes one of `--folder F`, `--tag T`,
`--base FILE[#VIEW]`, `--search QUERY` or `--note N` (repeatable) picks,
titled `--title` (default: the kind and the scope). Templates and reports
are left out, and at most 40 notes are sent. The agent's `create_report`
is checked (every citation must resolve) and then shown like any other
write: approve, edit or reject on the terminal. `--dry-run` prints the
request Monk would send, digest included, and sends nothing.

`check` prints a report's citations that lead nowhere, its `sources` that
no longer exist, and those changed since `generated_at`; exit status 1 if
there is any. `list` prints each report with its kind, date, number of
sources, and what changed.

```
$ monk report check "Sleep: where we are"
Reports/Sleep where we are.md: 3 source(s) cited, generated 2026-12-12T10:30:00
  changed Claims/Sleep consolidates declarative memory.md
Error: 1 problem(s); regenerate the report from the app, or `monk ask` to update it
```

## `monk mcp`

Serves the agent's tools to other agents over the Model Context Protocol on
stdin/stdout: `search_notes`, `semantic_search` (when a model is set up),
`read_note`, `note_links`, `graph_query`, `recall` (once something is promoted), and
the write tools `propose_edit`, `create_note` and `remember`. It speaks MCP
2026-07-28 (stateless, `server/discover`) and, after `initialize`, 2025-11-25
and earlier. Each call re-indexes what changed first. No Claude key is
needed: the client brings its own model.

Write tools never write. The call is checked (a diff that does not apply
fails at once), then queued in `.monk/agent/pending/`, and the client is told
it waits for the user. Review the queue with `monk proposals`.

Claude Code (`.mcp.json` in a project, or `claude mcp add`):

```json
{
  "mcpServers": {
    "monk": {
      "command": "monk",
      "args": ["--vault", "/path/to/vault", "mcp"]
    }
  }
}
```

## `monk proposals` / `monk proposals review`

Lists the writes MCP clients proposed (id, time, tool, target, client).
`review` rebuilds each against the vault as it is now, shows it like `monk
chat` does, and asks: approve, edit (in `$EDITOR`) or reject. The decision is
logged in `.monk/agent/approvals.jsonl` (session `mcp:<id>`) before anything
is written. A proposal that no longer applies (the note changed so its diff
does not fit, or the file now exists) is dropped and said so. Needs a
terminal.

## `monk pack build <DIR> [-o OUT.rl] [--force]` / `check <PATH>` / `inspect <PATH>...`

Relate packs ([packs.md](packs.md)). `build` runs a source folder's
`schema.cypher` and `data.cypher` (`pack.toml` names them) in a fresh store,
writes its `:Pack` node, checks the key contract and writes a `.rl` bundle
(default `<name>.rl`; an existing file needs `--force`). `check` reports
what breaks the contract (exit status 1) and warns about keys without a
`kind:` prefix; given a source folder it builds it in a temporary place
first. `inspect` prints each pack's manifest, counts by label and type and
its schema, and for several inputs the keys they share. None needs a vault.

```bash
monk pack build examples/relate/math-foundations -o /tmp/m.rl
monk pack check /tmp/m.rl
monk pack inspect /tmp/m.rl /tmp/q.rl
```

## `monk pack compose <IN.rl>... -o OUT.rl [--prefer first|last] [--name N] [--version V] [--description D] [--force] [--apply]`

Merges packs on their shared keys, in the order their requirements give
(ties keep yours). Without `--apply` it prints the plan: the order, nodes
and relationships by label and type, how many were found in more than one
input, and every conflict (one key, one property, different values) with
the value `--prefer` keeps (`last` by default). With `--apply` it writes the
bundle, checked, with a `:Pack` node of its own (`--name` defaults to the
output's file name). A missing or too old requirement is an error naming it.

## `monk mission new <TEMPLATE> <GOAL…> [--title T] [--brief B] [--seed X.rl]... [--budget-tokens N]`

Creates `.monk/missions/<id>/` ([missions.md](missions.md)): its store,
seeded by composing the `--seed` packs, the mission schema, its roles, and a
copy of the template. The id comes from the title (or the goal). `--brief`
is shown to every sub-agent. `monk mission templates` lists the templates.

## `monk mission plan <ID> [--approve] [--replan]`

Runs the planner sub-agent when the mission has no plan yet, or with
`--replan` (tasks that started stay; the rest are proposed again and the
plan needs approving again), then prints the task tree. `--approve`
approves the plan shown, which lets `run` start.

## `monk mission run <ID> [--parallel N] [--max-tasks N] [--until TASK]`

Works the approved plan: ready tasks, in reading order, each as a fresh
role sub-agent, up to `--parallel` at once (default `[mission]
max_parallel`). Reviews and revisions are added from the template's rules.
It prints each start, finish, failure and added task, and stops when
everything is done, the budget is spent, `--max-tasks` tasks have started,
`--until`'s task and what it waits for are done, or nothing can start. Run
it again to resume; a task a killed run left running starts again. Another
process running the mission makes it fail at once.

## `monk mission status [ID]` / `list` / `show <ID> <TASK|artifact:KEY>`

`status` (default: the newest mission) prints the state, the reason it
stopped, tokens used of the budget, tasks by status, the tree and the last
events. `show` prints a task (its id or `task:<id>`) with its brief and
latest piece, or a piece (`artifact:<key>`) with its issues.

## `monk mission deliver <ID> [--task T] [--again] [--force]`

Queues each finished piece whose kind is delivered as a `create_note`
proposal (path from the template, frontmatter `type`, `mission`, `order`,
`summary`, `mentions`). Skipped: pieces whose review or revision is not
finished, pieces with open major issues (unless `--force`), and pieces
already queued (unless `--again`). Approve them with `monk proposals review`.

## `monk mission pack <ID> -o OUT.rl [--force]`

Writes the mission's memory (seeds, tasks, pieces, entities, facts, issues,
decisions) as a pack named `mission-<id>`, checked, to compose with others.

## `monk eval [--set FILE] [--only ID]`

Asks the agent a fixed set of questions, each in a fresh session, and scores
the answers: a case passes when the answer mentions every required term (as
a word, so "notes" does not mention "not") and cites at least one expected
note, as a `[[link]]` or its whole path, and called every tool the case
lists in `tools` (`run_view` for a question about numbers, `create_report`
for a report). The built-in set has 19 questions about `examples/vault`,
so run it on a copy:

```
$ monk eval --only dune-author
pass dune-author        0.75
1/1 passed, mean score 0.75
saved .monk/agent/evals/20261208T070707Z.json
```

A failing case prints `FAIL`, the terms it missed, whether it cited none of
the expected notes, the tools it never called, and the start of the answer. The score is the mean of
the share of expected notes cited and the share of terms mentioned. A case
whose API call fails scores 0 with the error, and the run goes on. Missing
credentials stop it.

Every proposed write is rejected. Needs Claude credentials, like `monk ask`.
Run it before and after changing the prompt, the tools or `[agent] model`.

## `monk doctor`

Checks the vault, the `relate` binary and its version, the memory store
(where it is, how many notes from how many vaults), that the Neo4j backup
answers with the configured credentials over an allowed transport and when
it last ran (if set up), the embedding model
(information only), and the agent's server (the Claude API or a local
server, its address and model) and where its credentials come from
(information only: the agent is optional). Exits non-zero if any check
fails.

## Exit codes

`0` success, `1` any error (the message says which). Graph errors include
Relate's code: `validation_error`, `conflict` (another process is writing;
`index` and `watch` retry it 3 times first), `timeout`.

## Planned

The loopback HTTP API and more of the app. See [PLAN.md](../PLAN.md).
