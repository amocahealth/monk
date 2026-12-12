# Research with Monk

Monk can hold a researcher's working knowledge as linked notes: the
sources you read, the claims they make, the evidence for and against each
claim, the questions you are asking, the experiments and data behind your
results, and the concepts and fields that connect them. It is all ordinary
Markdown with frontmatter, so the vault still opens in Obsidian, and its
`[@citekey]` citations still build with Pandoc. The model is
[ADR 0030](adr/0030-research-knowledge-model.md); the plan is phase 7 of
[PLAN.md](../PLAN.md).

Three workflows sit on top of the notes, in the app and on the command line:

- **Literature and citations**: a library of `Source` notes, imported from
  BibTeX, CSL-JSON or Zotero or looked up by DOI, arXiv id, PubMed id or
  ISBN; `[@citekey]` citations; the citation graph.
- **Claims and evidence**: what supports and opposes each claim and
  hypothesis, weighed; questions and what answers them; contradictions;
  where a claim comes from.
- **Cross-domain bridges**: concepts that mean the same thing in different
  fields, found by what the notes say or by a shared Wikidata or MeSH id;
  the same concept in your other vaults.

To try them in the app, pick **Research example** under **Or load an
example** on the welcome screen (or in the vault switcher, Ctrl+Shift+O):
the app opens a copy of `examples/research-vault` in your data folder
([app.md](app.md)). From a checkout, copy the example vault yourself (never
use it in place):

```bash
cp -r examples/research-vault /tmp/monk-r && monk init /tmp/monk-r && monk --vault /tmp/monk-r index
monk --vault /tmp/monk-r contradictions
cargo run -p monk-desktop -- /tmp/monk-r
```

## Set up

```bash
monk init ~/research --preset research     # a new vault with the research types
monk types add research                    # or: an existing vault; shows what it writes
monk types add research --apply
```

In the app: **For research** on the welcome screen when you make a folder a
vault, or **Settings › General › Research › Add the research types…** in a
vault you have (shown for review first).

This adds thirteen type definitions to `.monk/types/`, a template for each
in `Templates/Research/` (your `[app] templates` folder), and their property
types to `.obsidian/types.json`. Files you already have are kept, and so are
the `types.json` keys already there. Change any definition or template
afterwards: they are yours. The sidebar's **Research** section (Library,
Claims and evidence, Bridges) appears once a vault has these types.

## The types

| Type | Folder | What it is | Links (property → relation) |
|---|---|---|---|
| `Source` | `Sources/` | A paper, preprint, book, chapter, talk, dataset or web page you read or cite. `kind`, `authors`, `year`, `venue`, `citekey`, `doi`, `arxiv`, `pmid`, `isbn`, `url`, `status` (to-read, reading, read), `read_on` | `fields` → `IN_FIELD`, `cites` → `CITES` |
| `Author` | `People/` | Someone who writes what you read. `orcid`, `affiliation`, `website` | `fields` → `IN_FIELD` |
| `Concept` | `Concepts/` | An idea, term, method or phenomenon. `definition`, `wikidata`, `mesh` | `fields` → `IN_FIELD`, `same_as` → `SAME_AS`, `sources` → `CITES` |
| `Field` | `Fields/` | A field or subfield of study. `wikidata`, `mesh` | `parent` → `IN_FIELD` |
| `Question` | `Questions/` | A research question. `status` (open, answered, dropped), `asked_on` | `fields` → `IN_FIELD` |
| `Hypothesis` | `Hypotheses/` | A testable guess. `status` (proposed, testing, supported, refuted) | `answers` → `ANSWERS`, `fields`, `sources` → `CITES` |
| `Claim` | `Claims/` | One statement you can be wrong about. `confidence` (low, medium, high) | `sources` → `CITES`, `supports` → `SUPPORTS`, `opposes` → `OPPOSES`, `answers` → `ANSWERS`, `fields` |
| `Evidence` | `Evidence/` | An observation, figure, table or passage that bears on a claim. `strength` (weak, moderate, strong), `page` | `supports`, `opposes`, `sources` → `CITES`, `derived_from` → `DERIVED_FROM` |
| `Experiment` | `Experiments/` | Something you ran. `status` (planned, running, done, abandoned), `started`, `finished` | `answers` → `ANSWERS`, `protocols` and `datasets` → `USES`, `produced` → `PRODUCED` |
| `Protocol` | `Protocols/` | A method written to be repeated. `version`, `url` | `sources` → `CITES`, `fields` |
| `Dataset` | `Datasets/` | Data you collected or use. `url`, `doi`, `license`, `format`, `hash` | `derived_from` → `DERIVED_FROM`, `sources` → `CITES` |
| `Result` | `Results/` | What an analysis or experiment found | `derived_from` → `DERIVED_FROM`, `supports`, `opposes` |
| `Figure` | `Figures/` | A figure or table. `file` | `derived_from` → `DERIVED_FROM`, `sources` → `CITES` |

`Question.status`, `Hypothesis.status`, `Experiment.status` and
`Source.kind` are required; `monk check` lists notes that leave them empty.

## Linking

A relation is written as a link in a property, in the direction it reads:
evidence *supports* a claim, an experiment *uses* a protocol.

```markdown
---
type: Evidence
strength: strong
supports:
  - "[[Sleep consolidates declarative memory]]"
sources:
  - "[[Reactivation of hippocampal ensemble memories during sleep]]"
page: "677"
---
# Hippocampal place cells replay during sleep
```

Obsidian sees ordinary links in properties. Monk's graph holds each as a
`LINKS_TO` edge that names its property (`via: 'supports'`) **and** as a
typed edge (`SUPPORTS`, `OPPOSES`, `ANSWERS`, `CITES`, `USES`, `PRODUCED`,
`DERIVED_FROM`, `SAME_AS`, `IN_FIELD`), from the relation the type
definition declares for that property. Typed edges are derived: `monk
index` rebuilds them, and the note is always the only copy
([data-model.md](data-model.md)).

## Literature and citations

### Citations

Cite a source anywhere in a note with Pandoc's syntax; the key is the
source note's `citekey` property:

| Written | Shown in live preview |
|---|---|
| `[@stickgold2005sleep]` | (Stickgold 2005) |
| `[see @stickgold2005sleep, p. 1274]` | (see Stickgold 2005, p. 1274) |
| `[@mcclelland1995why; @mnih2015human]` | (McClelland et al. 1995; Mnih et al. 2015) |
| `[-@tononi2014sleep]` | (2014) |

A citation is a link (`LinkKind::Cite`, target `@key`): it shows in
backlinks, resolves to the source note, and a key no note has is marked
(and listed in the library's health). Only bracketed citations count; a
bare `@word`, `[@x](url)` and `[@x]: …` are not citations. Type `[@` in the
editor to complete a citekey ([vault-format.md](vault-format.md)).

### The library

**Research › Library** (or the palette's *Open the library*) is every
`Source` note as a table: title and authors, year, venue, kind, reading
status (change it in place), citekey, identifiers, and how many notes cite
it. Filter by words, kind, status, field and year range, or to sources
missing an identifier or cited by nothing; sort by any column. Pick rows to
mark them read or export them. Pick one to see its record, who cites it
(with the line), what it cites, and the claims and evidence that name it.

The **health** line lists citekeys no note has, works written twice (same
DOI, arXiv id, PubMed id or ISBN) and sources without a citekey.

**Citation graph** draws the library as a graph: *cites* (note → source),
*co-citation* (sources cited together, weighted by how often) or
*coupling* (notes citing the same sources), with a minimum weight.
`monk map --cites [cites|co-citation|coupling]` writes the same graph as an
offline HTML map, Mermaid or JSON.

### Adding sources

| From | App | Command line |
|---|---|---|
| BibTeX, BibLaTeX or CSL-JSON (Zotero, Mendeley, JabRef, Paperpile exports) | **Add sources… › File** (a path, or pasted text) | `monk import bib refs.bib [--into Folder] [--apply]` |
| A DOI, arXiv id, PubMed id or ISBN (or a link to one) | **Add by DOI or arXiv…** | `monk cite 10.1038/nature04286 [--apply]` |
| Zotero, with the Better BibTeX add-on | **Add sources… › Zotero** (a collection, or the whole library) | |

Each entry becomes a `Source` note (and each new author an `Author` note).
A work the vault already has (same citekey, DOI, arXiv id, PubMed id or
ISBN) only gets the properties it leaves empty, and its abstract if it has
none; a value that differs is kept as you wrote it and reported. Importing
the same file twice changes nothing. The BibTeX reader is tolerant: an
entry it cannot read is reported by line and the rest are imported.

Every import is a plan: the files it would create or change, each with its
diff, shown before anything is written. **Export .bib** writes the picked
sources (or the library) as one BibTeX file, also reviewed, so Pandoc builds
keep working.

A source's pane can **Fill in metadata** (fill empty properties from its
identifier's record) and **Link its references** (its references from
OpenAlex, matched to sources you have, into `cites`). Both go online, and
only when pressed.

There is no `.bib` export on the command line yet; use the Library's
**Export .bib**.

### The network

Lookups happen only when you press a button or run `monk cite` /
`monk concepts lookup`. Monk sends the identifier or the concept's title,
and its user agent, nothing else: to doi.org, NCBI (PubMed), Open Library
(ISBN), OpenAlex (references), wikidata.org and id.nlm.nih.gov (MeSH).
Answers are kept in `.monk/cache/lookup/`, so asking again stays offline.
Zotero is asked on this computer only (`127.0.0.1:23119`); Monk refuses any
other address.

## Claims and evidence

**Research › Claims and evidence** has four pages.

**Claims**: every claim (and hypothesis, if you tick it) with a balance
bar: the evidence for it against the evidence against it, weighted by
`strength` (weak or unrated 1, moderate 2, strong 3), and its flags:

| Flag | When |
|---|---|
| unsupported | no evidence and no source |
| contested | evidence on both sides |
| overconfident | `confidence: high`, but the evidence does not lean its way |
| no data | evidence, but no dataset, result, experiment or protocol behind it |

Pick a claim to see the evidence for and against it (strength, page,
sources), what it answers, its sources and its **provenance**: the
evidence, what that was derived from, the experiments that produced it and
the protocols and datasets they used, down to the sources. **+ Evidence
for** and **+ Evidence against** plan a new `Evidence` note already linked
to the claim, for review.

**Questions**: a board of open, answered and dropped questions, each with
what answers it and that answer's balance. **+ Claim answering it** plans a
claim linked to the question.

**Hypotheses**: a board by `status` (proposed, testing, supported,
refuted). Drag a card to change its status. A card whose status goes
against its evidence is marked.

**Contradictions**, most severe first:

| Kind | Found when |
|---|---|
| Both ways | one note lists the same target under both supports and opposes |
| Status against evidence | a hypothesis is marked supported with more weight against it, or refuted with more for it |
| Newer evidence against | evidence opposing a claim is newer (its `year` or `date`, else its sources' years) than everything supporting it |
| Contested | a claim is both supported and opposed; the more even, the higher |

**Dismiss** one you have looked at: it is saved in
`.monk/research/dismissed.toml` (Monk's state, not a note) and stays
dismissed while the same notes disagree the same way. **Ask the agent…**
fills in the agent's question box for you to read and send; any edit the
agent proposes still waits for your approval.

On the command line:

```bash
monk contradictions [--all] [--format json]
monk provenance "Sleep consolidates declarative memory" [--format json]
```

## Cross-domain bridges

**Research › Bridges** has three pages.

**Suggestions**: pairs of concepts, claims or hypotheses that say much the
same thing but sit in different fields, or far apart (three links or
more) in one. Each shows the two fields, how alike they are, how far apart,
and the closest passage from each. Notes that already link to each other
are left out. Monk compares notes with the vault's embedding model (`[embed]
model`: the local Model2Vec model after `monk model fetch`, or `"hash"`,
which needs no download but finds less), on this computer. Then:

- **Link as same_as** plans `same_as: [[the other]]` on the first note;
- **See also** plans a "See also" line at its end;
- **Dismiss** remembers the pair (in `.monk/research/dismissed.toml`).

Concepts that carry the **same Wikidata or MeSH id** but are not linked are
listed first. A note's field is its `fields`; notes with none take the
field most of their linked notes have.

**Concepts**: every concept and field with its definition, fields, ids
(linked to Wikidata and MeSH), `same_as` and how many notes link to it.
Pick one and **Find in Wikidata and MeSH…** (sends only its title): pick a
candidate and **Use these ids** plans setting `wikidata` and `mesh`.

**Field map**: each pair of fields, shaded by how many links join them,
with the number of bridges suggested between them; pick a cell to see
those.

**In your other vaults** (a concept's or source's pane): the notes about
the same thing that other vaults promoted to long-term memory
([memory.md](memory.md)), read-only. Long-term memory keys a typed note by
its first identifier (`doi:`, `arxiv:`, `pmid:`, `isbn:`, `orcid:`,
`wikidata:`, `mesh:`), so the same paper or concept meets across vaults
whatever each vault calls it.

**Ask the agent for analogies…** fills in the agent's box with a request
for claims of the same shape in different fields.

On the command line:

```bash
monk bridges [--min 0.6] [--format json]
monk bridges --link 2            # show the same_as write for suggestion 2
monk bridges --link 2 --apply
monk bridges --dismiss 3
monk concepts                     # every concept with its ids
monk concepts lookup "Sleep"      # Wikidata and MeSH candidates (network)
monk concepts lookup "Sleep" --pick 1 --apply
```

## The Research pane

The right sidebar's **Research** pane follows the open note:

| Open note | Shows |
|---|---|
| Source | its record and ids, who cites it (with the line), what it cites, the claims and evidence that name it |
| Claim, Hypothesis | balance and flags, evidence for and against, answers, sources, provenance |
| Evidence, Result | what it supports and opposes (with their balance), sources, what it was derived from |
| Question | what answers it; + Claim, + Hypothesis |
| Concept, Field | definition, ids and their lookup, `same_as`, other vaults |
| any note | its citations, unknown keys marked |

## Queries

With `monk query`, or the agent. Notes in the templates folder carry a
`type:` too, hence the path filter.

```cypher
// The evidence for and against a claim
MATCH (e:Note)-[r:SUPPORTS|OPPOSES]->(c:Note {type: 'Claim'})
WHERE NOT e.path STARTS WITH 'Templates/'
RETURN c.title AS claim, type(r) AS side, e.title AS evidence, e.p_strength AS strength
ORDER BY claim, side

// Open questions nothing answers yet
MATCH (q:Note {type: 'Question'})
WHERE NOT q.path STARTS WITH 'Templates/' AND NOT EXISTS { (:Note)-[:ANSWERS]->(q) }
RETURN q.title AS question

// The most cited sources
MATCH (n:Note)-[:CITES]->(s:Note {type: 'Source'})
RETURN s.title AS source, count(DISTINCT n) AS cited_by ORDER BY cited_by DESC LIMIT 10

// Sources not read yet
MATCH (s:Note {type: 'Source'}) WHERE s.p_status = 'to-read' AND NOT s.path STARTS WITH 'Templates/'
RETURN s.title, s.p_year ORDER BY s.p_year DESC
```

Promote the notes worth keeping (`monk promote --folder Claims --folder
Concepts --apply`) and they meet the same concepts and sources from your
other vaults in long-term memory ([memory.md](memory.md)).
