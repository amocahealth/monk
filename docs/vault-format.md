# Vault format

A Monk vault is a folder of Markdown files plus a `.monk/` folder. If you
already use Obsidian, your vault works unchanged. Monk ignores `.obsidian/`.

```
my-vault/
├── .monk/
│   ├── config.toml      # Monk settings (safe to commit)
│   ├── .gitignore       # ignores graph/, views/, history/, trash.jsonl and *.env
│   ├── graph/           # Relate harness graph (derived, git-ignored)
│   ├── views/           # maps written by `monk map` (git-ignored)
│   ├── history/         # earlier note versions (git-ignored, ADR 0008)
│   ├── trash.jsonl      # where trashed files came from (git-ignored)
│   └── neo4j.env        # Neo4j credentials (git-ignored, optional)
├── .trash/              # deleted files, as in Obsidian (`monk rm`)
├── Welcome.md
└── Projects/
    └── Monk.md
```

## What Monk reads

| Syntax | Meaning in the graph |
|---|---|
| `[[Note]]` | `LINKS_TO {kind: 'link'}` |
| `[[Folder/Note]]` | Link by full or partial path |
| `[[Note#Heading]]` | Link with `heading` |
| `[[Note\|shown text]]` | Link with `alias`; inside a Markdown table write `[[Note\\|shown text]]` (the `\` escapes the table's `\|`) |
| `![[Note]]` | `LINKS_TO {kind: 'embed'}` |
| `![[image.png]]` | Attachment: no edge yet |
| `[text](Folder/Note.md)` | Link (relative `.md` paths only; anything with a scheme, such as `https://` or `mailto:`, is skipped). Spaces as `%20` (`[t](My%20Note.md#Some%20Part)`) or inside angle brackets (`[t](<My Note.md#Some Part>)`) |
| `#tag`, `#area/health` | `TAGGED`; nested tags are kept as written, lower-cased |
| `#123` | Not a tag (numbers only) |
| frontmatter `tags: [a, b]` or `tags: a, b` | `TAGGED` |
| frontmatter `aliases: [...]` | Other names `[[links]]` can use to reach this note |
| frontmatter `title:` | Overrides the title |
| `[[links]]` inside frontmatter values | Links (e.g. `related: ["[[Other]]"]`) |

Links and tags inside fenced code blocks (```` ``` ```` / `~~~`) and inline
`` `code` `` are ignored.

## Title

1. frontmatter `title`
2. the first `# H1`
3. the file name

## Link resolution

Case-insensitive, in this order:

1. a note whose full id matches (`[[Projects/Monk]]`);
2. a note whose path ends with the name at a folder boundary: its file name
   (`[[Monk]]`), or its last folders and file name (`[[Projects/Monk]]` reaches
   `Work/Projects/Monk.md`), as Obsidian matches partial paths;
3. a note that lists the name in `aliases`.

If several notes share a name, the one with the shortest path wins, which is
the one closest to the vault root, as in Obsidian. A link that matches nothing
points to a `Missing` node. `monk stats` counts these as `missing_links`.

## Publishing and sync

- `publish: true` in a note's properties puts it on the site `monk publish`
  builds; `publish: false` keeps it off even with `--all`. Obsidian Publish
  reads the same key.
- `%%comments%%` never reach a published page or an export.
- Conflict copies are recognized by name: `Note.sync-conflict-YYYYMMDD-HHMMSS-ID.md`
  (Syncthing) and `Note (… conflicted copy …).md` (Dropbox, Nextcloud,
  Obsidian, `monk git pull`). They are ordinary notes until `monk conflicts
  resolve` settles them.

## What Monk never does to your files

- It never rewrites a file during indexing or watching.
- It never adds frontmatter on its own.
- `monk fix-links` changes only link targets that use a renamed note's old
  name, shows each line first, and writes only with `--apply`.
- The agent (phase 3) changes files only through a diff you approve, and it
  keeps your formatting.
- It never commits to git unless you ran `monk git init` for the vault, and
  a pull changes notes only with `--apply`, through the same reviewed writes.

## Not yet supported

Block references (`^block-id`), Dataview queries, Canvas files and attachment
nodes. See [PLAN.md](../PLAN.md).
