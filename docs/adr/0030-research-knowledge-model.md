# 0030. A research knowledge model: sources, claims, evidence, data and concepts

- Status: Accepted (2026-12-12, built). The update at the end supersedes
  decision items 4 (a seventh identifier, `mesh`) and 5 (which services
  the lookups call).
- Date: 2026-12-12

## Context

Monk's users include scientists and researchers. Their second brain is not
a pile of pages: it is papers and what they claim, the evidence for and
against each claim, the questions still open, the experiments and data
behind a result, and the concepts that connect one field to another. A
general note-taker leaves all of that in prose, where no query can reach
it. Tools that model it (reference managers, discourse graphs, electronic
lab notebooks) each hold one slice, in their own formats.

Monk already has the pieces to model it without a new file format: typed
notes and properties ([ADR 0006](0006-types-and-property-types.md)),
link-valued properties written as `LINKS_TO {via}`, a harness graph that
`monk index` rebuilds, semantic search over chunks
([ADR 0012](0012-embedding-provider.md)), reviewed link suggestions, and a
long-term memory shared by vaults
([ADR 0029](0029-relate-first-memory-neo4j-backup.md)). The question is how
to use them so that knowledge links across papers, projects, fields and
vaults, and the vault still opens in Obsidian.

## Decision

1. **A research type pack**, ordinary `.monk/types/*.toml` files Monk can
   add to a vault (`monk types add research`, `monk init --preset
   research`): `Source` (a paper, preprint, book, chapter, talk, dataset or
   web page, told apart by its `kind`), `Author`, `Concept`, `Field`,
   `Question`, `Hypothesis`, `Claim`, `Evidence`, `Experiment`, `Protocol`,
   `Dataset`, `Result`, `Figure`. Each has a template (in
   `<templates>/Research/`) and typed properties. Adding a pack only
   creates files; the vault's own definitions and templates win.
2. **Relations are link-valued frontmatter properties** (`supports:
   "[[Claim X]]"`). A type definition may give such a property a
   `relation`, from a fixed set: `SUPPORTS`, `OPPOSES`, `ANSWERS`, `CITES`,
   `USES`, `PRODUCED`, `DERIVED_FROM`, `SAME_AS`, `IN_FIELD`. Sync then
   writes a typed edge beside the `LINKS_TO {via}` edge it already writes.
   Typed edges are derived: `monk index` rebuilds them, and a vault without
   Monk is still plain linked Markdown.
3. **Citations**: Pandoc citations (`[@smith2020]`, `[see @smith2020, p. 4]`)
   are links. They resolve to the note whose `citekey` property matches
   (`LINKS_TO {kind: 'cite'}`); an unknown key is a `Missing` target, like
   an unwritten note.
4. **Identifiers are keys**: `doi`, `arxiv`, `pmid`, `isbn`, `orcid` and
   `wikidata` properties are normalised (lower-cased DOI without
   `https://doi.org/`, arXiv without a version, and so on). In long-term
   memory an entity's key prefers them (`doi:10.1038/nature12373`,
   `wikidata:Q11173`) over `<type>:<title>`, so the same paper or concept
   written in two vaults, or under two names, is one node.
5. **The network only on request.** Lookups (Crossref and DOI content
   negotiation, arXiv, OpenAlex) and reference-manager sync (Zotero through
   Better BibTeX's local endpoint) run only from a command or a button,
   send `monk_core::brand::user_agent()` and nothing about the user, and
   cache answers under `.monk/cache/`. Imports write notes as reviewed
   file operations ([ADR 0005](0005-vault-edits-are-reviewed-patches.md)).
6. **Cross-domain links are suggestions.** Bridges between fields
   (concepts that are semantically close but far apart in the graph) are
   proposed like `SUGGESTED_LINK`: the user accepts or dismisses each one.

## Consequences

- Research queries become Cypher over the harness graph: the evidence for
  and against a claim, open questions, claims with no data behind them,
  everything that cites a source.
- The schema grows (typed relation edges, `kind: 'cite'`); both
  `crates/monk-graph/src/schema.rs` and `docs/data-model.md` change with it,
  and `INDEX_VERSION` goes up.
- Obsidian sees the same vault as notes with properties and links; Pandoc
  and Zotero users keep their citation syntax.
- A fixed relation set is easy to query and explain, but cannot express
  every domain. Extending it is a later decision.
- Which pack, if any, `monk init` uses by default stays open
  ([PLAN.md](../../PLAN.md), open questions).

## Update (2026-12-12)

The type pack has landed (`monk_vault::packs`, [research.md](../research.md)),
with one change from the decision above: there is no `Paper` alias, since
types have no aliases; a paper is a `Source` with `kind: paper`. Type
definitions read the `relation` of a link property now (`PropDef::relation`,
checked against the fixed set), so the pack declares its relations; the
graph's typed edges built from them are the next item.

Later the same day, the three workflows landed (crate `monk-research`, the
app's Library, Claims and evidence and Bridges tabs, and the commands in
[cli.md](../cli.md)). What they changed or settled:

- **Typed edges** are written by sync as decided in 2, with `via` and, for
  a citation's `CITES`, the `locator`; `INDEX_VERSION` is 7.
- **A seventh identifier, `mesh`** (a MeSH descriptor id, `D012890`), on
  `Concept` and `Field`, so a concept maps to both Wikidata and MeSH.
  Memory keys prefer identifiers in the order `doi`, `arxiv`, `pmid`,
  `isbn`, `orcid`, `wikidata`, `mesh`, after an explicit `entity_key`.
- **No `biblatex` crate.** BibTeX and BibLaTeX are read by a small,
  tolerant parser of our own: real libraries hold entries a strict parser
  rejects, and an import must report the bad entry by line and go on with
  the rest.
- **Lookups** go to doi.org (content negotiation for CSL-JSON; arXiv
  through its DataCite DOI, so no XML), NCBI E-utilities for PubMed, Open
  Library for ISBNs, OpenAlex for a work's references, and Wikidata and
  MeSH for concepts. Zotero is read through Better BibTeX's JSON-RPC on
  loopback only. All are behind one `Fetch` trait, so tests never use the
  network, and answers are cached in `.monk/cache/lookup/`.
- **Dismissals** of contradictions and bridges are Monk's own state,
  `.monk/research/dismissed.toml`, not notes: they say nothing about the
  research, only about what the user has already looked at.
- **Bridges** compare the embedded chunks of concepts, claims and
  hypotheses; clusters are the notes' fields, else label propagation over
  the links. They need the `[embed]` model on this computer, never the
  network. Matches in other vaults come from long-term memory, read only,
  by identifier.
