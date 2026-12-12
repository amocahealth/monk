# The vault as a live, writable graph

Monk keeps your notes as Markdown files and keeps a Cypher graph of them in
Relate. This page is about the parts of that graph you can write to, and
how a write reaches your files. The decision and its reasons are in
[ADR 0034](adr/0034-vfs-native-vault.md).

There are three ways to put notes in a database:

- keep the files and export them into a database now and then (a one-off
  import);
- give up the files and keep everything in the database (Logseq's database
  version takes this route);
- keep the files, and keep a full graph of them up to date as they change.

Monk takes the third. The files stay the only copy that counts. The graph
follows each change, and a Cypher write turns into file edits that you
review first.

## What the graph holds

Every note is a `Note` node. Its headings, blocks, tasks, tags, links and
typed relations are nodes and edges too. [data-model.md](data-model.md) has
the whole schema. These parts matter most here:

```
(:Note)-[:HAS_HEADING]->(:Heading {id, text, level, line})-[:PARENT]->(:Heading)
(:Note)-[:LINKS_TO {kind, heading, block, alias, via, line, section}]->(:Note|:Missing|:File)
(:Note)-[:REFERS_TO {kind, via, line}]->(:Heading|:Block)
(:Note)-[:TAGGED]->(:Tag)
(:Note)-[:HAS_TASK]->(:Task {status, mark, text, line})
```

A heading's `id` is `<note id>#<heading text>`, for example
`Books/Dune#Plot`. `(:Heading)<-[:REFERS_TO]-(:Note)` are the backlinks to
one section, and `LINKS_TO.section` says which section a link is in.

## Keeping the graph up to date

`monk watch` and the app keep the vault parsed in memory. When a file
changes, they read again only that file, update only the notes whose links
it can change, and write the result to the graph in one transaction. On a
10,000-note vault, one edit reaches the graph in about 110 ms through
`relate serve` (the app and `monk watch` run one).

`monk index` from an empty store still gives the same graph. A test applies
random edits, renames and deletes both ways and compares the two graphs.

## Writing through the graph

```sh
monk query --write "MATCH (n:Note {id: 'Books/Dune'}) SET n.p_status = \$s" --param s=finished
monk query --write --apply "MATCH (n:Note {id: 'Books/Dune'}) SET n.p_status = \$s" --param s=finished
```

What happens:

1. Monk runs the write in a transaction that is always rolled back.
2. It reads what the write changed, and maps each change to a file edit
   using the table below.
3. It shows the edits as a diff. With `--apply`, it writes them through the
   same reviewed, hash-checked path every other edit uses, with the replaced
   version saved to `.monk/history/` first.
4. The graph then catches up from the files.

The graph is never written directly by a write to your notes. Where `$s`
appears, pass the value with `--param` (JSON when it parses, else text);
never paste values into the statement.

The agent does the same through its `graph_write` tool, as a proposal you
approve ([agent.md](agent.md#tools)).

### Writes that round-trip

| Graph change | File edit |
|---|---|
| `CREATE (:Note {id or path, title, type, tags, aliases, body, p_<key>})` | A new note. Its properties become frontmatter, and `body` becomes the text after it |
| `DETACH DELETE` a `Note` | The file goes to `.trash/`. The plan lists the notes that will then link to a missing note |
| `SET n.id` or `SET n.path` | The note is renamed or moved, and links that would stop reaching it are rewritten. It must be the only change in the write |
| `SET` or `REMOVE` `n.title`, `n.type`, `n.aliases`, `n.p_<key>` | That frontmatter property. Other lines are kept exactly as they were |
| `SET n.tags` | Frontmatter `tags`. Removing a tag written as `#tag` in the body is refused |
| `SET n.body` | The text after the frontmatter. The frontmatter stays. It must be the only edit to that note |
| `CREATE` or `DELETE` `(:Note)-[:TAGGED]->(:Tag {name})` | Frontmatter `tags` |
| `CREATE (:Note)-[:LINKS_TO {kind, heading, block, alias, via}]->(:Note\|:Missing {name}\|:File)` | `[[link]]` appended on a line of its own; with `via`, added to that property |
| `DELETE` a `LINKS_TO` | The link is unlinked on its line, and its text stays (`[[X\|the plan]]` becomes `the plan`, and an embed goes). With `via`, it is removed from that property |
| `CREATE` or `DELETE` a typed edge (`SUPPORTS`, `CITES`, …) | Through the property whose type declares that relation ([vault-format.md](vault-format.md#properties-and-types)). Refused when no property declares it, or more than one does and `via` does not choose |
| `SET h.text` on a `Heading` | The heading is renamed, and every `[[Note#Old]]`, `[t](Note.md#Old)` and `[[#Old]]` that reached it is rewritten. It must be the only change in the write |
| `SET h.level` on a `Heading` | The number of `#`s on its line |
| `CREATE (:Note)-[:HAS_HEADING]->(:Heading {text, level})` | A new section, appended to the note |
| `SET t.status` or `t.mark` on a `Task` | The task's checkbox: `todo` is ` `, `done` is `x`, `in_progress` is `/`, `cancelled` is `-` |
| Only `Entity`, `Observation`, `Session`, `MENTIONS`, `ABOUT`, `FROM` | The agent's working memory: written to the graph itself, as before ([ADR 0013](adr/0013-working-memory-storage.md)) |

### Writes that are refused

Anything not in the table is refused, and nothing is written: no file
changes, and the graph is rolled back. Each refusal names the element and
the reason, so you can fix the write:

- **Derived properties**: `hash`, `props_hash`, `word_count`, `indexed_at`,
  `frontmatter`, `base_blocks`, `callouts`, `footnotes`, `highlights` and
  `former_ids` are read from the file.
- **Labels**: a note has the label `Note` and nothing else. Use `n.type`
  for its type.
- **Whole-node replacement**: refused for `SET n = {...}`. Set or remove
  properties one by one.
- **Derived nodes and edges**: a `Tag` or `Missing` node exists only as the
  end of a tag or a link. `HAS_TASK`, `HAS_BLOCK`, `ON_DAY`, `OF_TYPE`,
  `DUE_ON`, `CONTAINS` and `CANVAS_EDGE`, and the text of `Block`, `Date`,
  `File`, `Type`, `Chunk` and `Canvas` nodes, all come from the text.
- **Mixed writes**: a write that touches working memory and notes at once
  is refused. Split it in two.
- **A rename with other changes**: refused, because the rename's plan
  rewrites other notes. Run the rename on its own.
- **A graph behind its files**: refused when a note changed since the graph
  last read it. `monk query --write` brings the graph up to date first, and
  `monk watch` keeps it there.

Names that start with `__` are kept for the write-back's own bookkeeping.
A statement that uses one, or holds a `;`, is refused before it runs.

### Cost

The dry run stamps every node and edge, so it grows with the graph. It
takes well under a second on a few thousand notes, and about 5 s on a
synthetic 10,000-note vault (70,000 edges). Edits through the editor, the
CLI and the agent's other tools do not pay this cost.

## Renames keep every link true

Renaming is not an add-on: the CLI (`monk mv`), the app, the agent
(`rename_note`, `rename_heading`) and a Cypher write all plan a rename
through `monk-vault`'s `refactor.rs`, so a rename means the same thing
whoever asks for it.

A note renamed outside Monk (in a file manager, by git, in Obsidian) leaves
links that still use the old name. `monk watch` notices. With `[vfs]
on_rename = "propose"` (the default; [configuration.md](configuration.md)),
it queues a "fix links" proposal for `monk proposals review`, and nothing is
written until you approve it. With `"off"`, it only says so, and `monk
fix-links` shows the fix.

Trashing a note lists the notes whose links will then reach a missing note.
Creating a note that a missing link names brings those links back to it.
