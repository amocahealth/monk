---
name: monk-vault-notes
description: Read, create or edit notes inside a Monk (or Obsidian) vault without breaking its conventions — wikilinks, tags, frontmatter, aliases — and re-index afterwards. Use for: write a note in my vault, add links between notes, tidy tags, summarize my notes, fix missing links.
---

# Working inside a Monk vault

A vault is a folder of Markdown plus `.monk/`. The files are the user's —
treat every edit as a proposal they should be able to review.

## Before you write

1. Find the vault root (folder containing `.monk/`); run `monk index` if the
   graph may be stale.
2. Find existing notes before creating one:
   `monk search "<topic>"`, `monk links "<name>"`,
   `monk query "MATCH (m:Missing) RETURN m.name LIMIT 50"` (wanted notes).
3. Read the actual file before editing — the graph's `body` can lag the disk.

## Writing conventions

- Link with `[[Note Name]]` (file name, no `.md`); use `[[Folder/Note]]` only
  when names collide; `[[Note#Heading]]`, `[[Note|shown text]]`.
- Tags: frontmatter `tags: [a, b]` for what the note *is*; inline `#tag` for a
  specific line. Lower-case, `/` for nesting (`#area/health`). Reuse existing
  tags: `monk query "MATCH (t:Tag) RETURN t.name ORDER BY t.name"`.
- Frontmatter is YAML between `---` lines at the very top. Only add keys the
  vault already uses, plus `aliases`/`tags`/`title`.
- One `# H1` per note, matching the file name unless a `title` is set.
- New file name = the note's title; put it in the folder its neighbours use.

## Editing rules

- Change only what was asked. Preserve formatting, heading levels, list style,
  trailing newline, and unknown frontmatter keys.
- Never rename or move a file silently, and never with `mv`: use
  `monk mv <note> <path>`, show the user its output (the move and every link
  fix), and run it with `--apply` only after they agree.
- Never touch `.monk/`, `.obsidian/`, `.git/`, `.trash/`.
- Never delete a note yourself. If the user wants one gone, show
  `monk rm <note>` (it moves the file to `.trash/` and names the notes that
  link to it) and `--apply` only after they agree. `monk history <note>` and
  `monk restore` bring back earlier versions.

## After writing

Run `monk index` and check: the report shows your notes as added/updated, and
`monk links "<note>"` shows the links you intended with no unexpected
`(missing)` targets.
