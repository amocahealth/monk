# 0006. Types live in `.monk/types/`, property value types in `.obsidian/types.json`

- Status: Accepted
- Date: 2026-12-08

## Context

AnyType gives every object a *type* (Book, Person, Task) with a schema of
typed *relations*. Obsidian has typed *properties* (text, number, checkbox,
date, datetime, list) but no object types: a property's value type is
vault-wide and stored in `.obsidian/types.json`
(`{"types": {"rating": "number", "finished": "date"}}`).

Monk needs both, without giving up [ADR 0001](0001-markdown-is-the-source-of-truth.md)
(the notes are the source of truth) or making the vault look different in
Obsidian. Two places could hold type definitions:

1. Files in `.monk/types/` (TOML), outside the notes.
2. Notes inside the vault (`Types/Book.md`, frontmatter as the schema), as
   AnyType's types are objects themselves.

## Decision

- **A note's type is its `type:` frontmatter value** (`type: Book`). That is
  the only per-note record, and it is plain frontmatter Obsidian shows as a
  text property. A note without `type:` has no type; there is no implicit
  `Page`.
- **Type definitions are TOML files, `.monk/types/<Type>.toml`**: the
  properties a type expects (name, value type, required), its template, the
  folder new notes go to, an icon. A type used in a note but not defined is
  still a type, just without a schema.
- **Property value types are vault-wide and come from
  `.obsidian/types.json`** when it exists, so Obsidian and Monk agree on
  them. A type definition may name a value type for a property that
  `types.json` does not list; when the two disagree, `types.json` wins and
  `monk check` reports the conflict. When Monk sets a value type, it writes
  `types.json` back, through a reviewed patch like any other file it writes
  ([ADR 0005](0005-vault-edits-are-reviewed-patches.md)).
- Value types: `text`, `number`, `checkbox`, `date`, `datetime`,
  `multitext` (Obsidian's name for list), `tags`, `aliases`, plus Monk's
  `link` (a `[[wikilink]]` or a list of them). Link values become
  `LINKS_TO {via: <key>}` edges in the graph.

Type notes inside the vault (option 2) were rejected: they appear in every
note list, search and graph view in Obsidian, and a schema in frontmatter is
awkward to edit by hand.

## Consequences

- `.monk/types/` is versioned with the vault, like `.monk/config.toml`;
  `monk init`'s `.gitignore` keeps covering only derived state (`graph/`,
  `views/`) and secrets.
- Deleting `.monk/` loses type definitions but no note data: every note
  still says its type, and the definitions can be rewritten.
- Obsidian users see the same property types Monk uses, and edits made in
  Obsidian's property editor feed straight back into Monk.
- `.obsidian/` becomes a folder Monk may write (only `types.json`, and only
  by patch).
