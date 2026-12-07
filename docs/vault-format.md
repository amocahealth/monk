# Vault format

A Monk vault is a folder of Markdown files plus a `.monk/` folder. If you
already use Obsidian, your vault works unchanged. Monk ignores `.obsidian/`.

```
my-vault/
├── .monk/
│   ├── config.toml      # Monk settings (safe to commit)
│   ├── .gitignore       # ignores graph/, views/ and *.env
│   ├── graph/           # Relate harness graph (derived, git-ignored)
│   ├── views/           # maps written by `monk map` (git-ignored)
│   └── neo4j.env        # Neo4j credentials (git-ignored, optional)
├── Welcome.md
└── Projects/
    └── Monk.md
```

## What Monk reads

| Syntax | Meaning in the graph |
|---|---|
| `[[Note]]` | `LINKS_TO {kind: 'link'}` |
| `[[Folder/Note]]` | Link by full path |
| `[[Note#Heading]]` | Link with `heading` |
| `[[Note\|shown text]]` | Link with `alias` |
| `![[Note]]` | `LINKS_TO {kind: 'embed'}` |
| `![[image.png]]` | Attachment: no edge yet |
| `[text](Folder/Note.md)` | Link (relative `.md` paths only; URLs are skipped) |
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
2. a note whose file name matches (`[[Monk]]`);
3. a note that lists the name in `aliases`.

If several notes share a name, the one with the shortest path wins, which is
the one closest to the vault root, as in Obsidian. A link that matches nothing
points to a `Missing` node. `monk stats` counts these as `missing_links`.

## What Monk never does to your files

- It never rewrites a file during indexing.
- It never adds frontmatter on its own.
- The agent (phase 3) changes files only through a diff you approve, and it
  keeps your formatting.

## Not yet supported

Block references (`^block-id`), Dataview queries, Canvas files and attachment
nodes. See [PLAN.md](../PLAN.md).
