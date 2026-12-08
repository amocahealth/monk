---
tags: [concept, graph]
publish: true
---
# Knowledge Graph

Notes are nodes; `[[links]]` are edges; tags group them. A second brain
is only as good as the links between its notes. ^edges

> [!tip] Link while you write
> Monk lists unlinked mentions (`monk mentions`) so the graph can catch up.

The idea is older than computers: ==a card index is a graph== too.[^zettel]
%%A note to self: [[Hidden link]] stays out of the graph.%%

[^zettel]: Niklas Luhmann kept about 90,000 linked index cards.

## Querying

```cypher
// code blocks are ignored by the indexer: [[NotALink]] #nottag
MATCH (n:Note)-[:LINKS_TO]->(m:Note) RETURN n, m
```

Embedded diagram: ![[graph.png]]
