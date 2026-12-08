---
tags: [concept, graph]
publish: true
---
# Knowledge Graph

Notes are nodes; `[[links]]` are edges; tags group them.

```cypher
// code blocks are ignored by the indexer: [[NotALink]] #nottag
MATCH (n:Note)-[:LINKS_TO]->(m:Note) RETURN n, m
```

Embedded diagram: ![[graph.png]]
