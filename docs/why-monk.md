# Why Monk

Monk does the jobs of several tools in one app that runs on your machine,
with your notes kept as plain Markdown. This page compares it with the tools
it replaces and lists the principles it keeps. Feature by feature against
Obsidian and AnyType: [parity.md](parity.md).

## Compared

| | Obsidian | Notion | Zotero | NotebookLM | **Monk** |
|---|---|---|---|---|---|
| Job | Notes | Docs and databases | Reference library | Ask questions of your sources | **All four, plus a code editor** |
| Storage | Markdown files | Notion's cloud | Local library | Google's cloud | **Markdown files**: an existing Obsidian vault works as-is |
| Structure | Properties, `.base` views | Typed databases | Items and collections | Uploaded sources | **Types, properties and `.base` views** in the frontmatter, readable by Obsidian |
| References | Through plugins | No | Yes | Uploaded documents | **BibTeX, CSL-JSON, Zotero import, DOI/arXiv/PubMed/ISBN lookup; Pandoc-ready `[@citekey]`** |
| Queries and charts | Bases; Dataview and chart plugins | Database views and charts | Saved searches | No | **`.base` views and chart blocks drawn by Monk, live in notes; Cypher charts over the graph; `monk import dataview` converts Dataview queries** ([reports](reports.md)) |
| Reports | Through plugins | AI writing, cloud | No | Briefings, study guides, FAQs, timelines, from uploaded sources | **The same kinds plus data reports and literature reviews, as notes you approve, every citation checked; one-page infographics; a banner when sources change** |
| Graph | A picture you look at | Relations between pages | Related items | No | **A database you query** (openCypher), with claims, evidence and citations as edges |
| AI | Through plugins | Built in, cloud | No | Built in, cloud | **A Claude agent with typed tools, through Claude Code (a subscription, the default when signed in), the Claude API, or a local LM Studio, Ollama or SGLang; every file change is a diff you approve** |
| Long-term memory | No | No | No | No | **Across vaults and years, local; optional Neo4j backup** |
| Lock-in | None | Export needed | Export needed | Export needed | **None: delete `.monk/` and you have a plain folder again** |

## Principles

1. **Your files are the truth.** Every database is derived from them or
   curated from them, and you can throw it away.
2. **The agent proposes; you approve.** Reading is free. Every write is a
   diff you approve.
3. **Local first.** No account and no cloud sync. Monk uses the network only
   when you ask: Claude when you use the agent (none with a local model
   server), the embedding model's one download (`monk model fetch`), the
   Obsidian theme store when you open it, and research lookups when you
   press their button or run their command (DOI, arXiv, PubMed, ISBN,
   OpenAlex, Wikidata, MeSH). Zotero is read on this computer only.
4. **Plain formats.** Markdown, YAML, TOML, Cypher. Nothing proprietary.
