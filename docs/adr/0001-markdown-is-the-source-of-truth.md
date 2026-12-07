# 0001. Markdown files are the source of truth

- Status: Accepted
- Date: 2026-12-07

## Context

Second-brain tools tend to trap knowledge in a proprietary store (AnyType's
object store, Notion's cloud). Obsidian proved that plain Markdown is enough
for linking, and that people value owning their files. Monk adds databases and
an agent, and it would be easy to let one of them become the real store.

## Decision

The vault's `.md` files are the only source of truth for note content. Every
database is either **derived** from them (the vault projection in the harness
graph), **working memory** that can be lost without losing notes, or **curated**
from them with provenance (Neo4j long-term memory). Monk reads Obsidian's
conventions and never needs its own syntax to work.

## Consequences

- `rm -rf .monk/graph && monk index` must always rebuild the projection exactly.
  Tests guard this.
- Note identity is the file path, so renames need explicit tracking (planned).
- Rich typed objects (AnyType-style) must be expressible in frontmatter, not in
  a database-only schema.
- Existing Obsidian vaults work on day one.
