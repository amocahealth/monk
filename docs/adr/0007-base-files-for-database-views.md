# 0007. Database views are Obsidian `.base` files, evaluated over the scan

- Status: Accepted
- Date: 2026-12-08

## Context

AnyType *sets* and Obsidian *Bases* are live queries over notes shown as a
table, cards, a list or a board. Monk needs the same, and the definition has
to live in the vault. Obsidian already has a file format for it: `.base`
(YAML with `filters`, `formulas`, `properties` and a list of `views`, each
with `type`, `name`, `order`, `sort`, `groupBy`, `limit`), and ` ```base `
code blocks inside notes.

Two questions: which file format, and where the query runs. The plan
expected `.base` filters to be compiled to Cypher and run on the harness
graph.

## Decision

- **The format is Obsidian's `.base`**, read and written as is. Monk-only
  view kinds (`kanban`, `calendar`) and keys (`image` for cards, `date` for a
  calendar) are extra entries Obsidian skips; Monk never drops keys it does
  not know, so a file edited in both apps keeps everything.
- **Views are evaluated in Rust over a vault scan** (`monk_vault::base` and
  `monk_vault::expr`), not compiled to Cypher. The Bases expression language
  (`file.hasTag()`, string and list methods, `if()`, date arithmetic,
  formulas that refer to other formulas) maps poorly onto Cypher, and one
  evaluator gives the same rows in the CLI, the app and tests, with or
  without a Relate store.
- An expression Monk does not support is an error, never ignored, so a view
  never shows rows filtered by a misread condition.
- Cypher stays the tool for graph questions (paths, neighbourhoods,
  backlinks); `monk query` covers what `.base` cannot say.

## Consequences

- `monk base` works on a vault that was never indexed.
- Each view re-reads the scan: fine for thousands of notes, to be measured
  with the 10k-note benchmark. If it gets slow, evaluation can move onto an
  in-memory index kept by `watch` or the app, with the same evaluator.
- Compatibility depends on tracking Obsidian's `.base` syntax; the parser
  sits in one module and is tested against sample files
  (`examples/vault/Reading.base`).
