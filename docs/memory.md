# Long-term memory

Long-term memory is a local Neo4j that outlives any one vault. You choose
which notes go there (*promotion*), and you or the agent read it back
(*recall*). It is optional: everything else in Monk works without it. Why
it exists, and how it relates to the harness graph:
[storage-tiers.md](storage-tiers.md) and
[ADR 0003](adr/0003-neo4j-for-long-term-memory.md).

![Promotion and recall: each named vault promotes a scope of notes through a scratch Relate store and relate push into Neo4j, where note keys name the vault and entity keys do not, so vaults meet on shared entities; monk recall and the agent read it back in a read session.](diagrams/promotion.svg)

## Set up

Neo4j **2026.x** is needed: `relate push` writes with the Query API's
`application/vnd.neo4j.query.v1.2` format, which Neo4j 5.26 and 2025.x
reject with HTTP 415.

```bash
cp .env.example .env                 # set NEO4J_PASSWORD
docker compose up -d                 # neo4j:2026.10-community on 127.0.0.1
cp .env.example <vault>/.monk/neo4j.env   # same password; git-ignored
```

Then in `<vault>/.monk/config.toml`:

```toml
[neo4j]
enabled = true

[memory]
vault = "work"          # this vault's name in memory; default: its folder name
```

Give every vault its own name. Two vaults promoting under one name would
each archive the other's notes as "gone".

`monk doctor` checks that Neo4j answers and the credentials work;
`monk memory status` shows what each vault has promoted.

Monk talks to Neo4j over its HTTP Query API. `NEO4J_URI=bolt://host:7687`
maps to `http://host:7474` (`bolt+s` to `https://host:7473`). With other
ports, set `NEO4J_HTTP_URI` to the Query API's address. A Neo4j that is not
on this machine is refused unless `[memory] allow_remote = true`.

## Promote

```bash
monk promote --tag evergreen            # what would go, and relate push's plan
monk promote --tag evergreen --apply    # push it
```

A scope selects notes by tag (nested tags included), folder (`/` is every
note), id, or a saved query from `[queries]` that returns note ids as `id`.
A note matching any of them is promoted. Name scopes you reuse:

```toml
[memory.scopes.evergreen]
tags = ["evergreen"]
folders = ["People", "Projects"]
queries = ["decisions"]        # a name in [queries]
bodies = false                 # unset: follows [memory] bodies
```

```bash
monk promote evergreen --apply
```

**Bodies stay in the vault** unless `[memory] bodies`, the scope's `bodies`,
or `--with-body` says otherwise. Without them, a note promotes its title,
path, type, tags, aliases, properties (as a JSON string) and links.

What a promotion writes:

```text
(:Note {key: "<vault>:<id>", vault, source_id, path, title, type, tags,
        aliases, properties, updated_at, promoted_at, [body], [archived_at]})
(:Entity {key, kind, name})     one per typed note (`type: Person`)
(:Tag {name})
(:Note)-[:ABOUT]->(:Entity)     the typed note itself
(:Note)-[:MENTIONS]->(:Entity)  a link to a typed note
(:Note)-[:LINKS_TO]->(:Note)    a link between two promoted notes
(:Note)-[:TAGGED]->(:Tag)
```

How it behaves:

- **Idempotent.** Promoting the same notes again changes nothing. Notes are
  replaced whole; entities and tags, which vaults share, only gain
  properties.
- **Newer wins.** `updated_at` is the note file's modification time; a
  copy in Neo4j that is strictly newer is kept.
- **Never deletes a note.** A promoted note that is no longer in the vault
  gets `archived_at` (the time of the promotion that noticed) and stays.
  Promoting it again clears it. Links a promoted note no longer has are
  removed.
- **Entities meet across vaults.** An entity's key is `<type>:<title>`
  lower-cased (`person:frank herbert`), or the note's `entity_key` property.
  The same person in your work and home vaults is one node with notes from
  both pointing at it.

Under the hood: Monk writes the selection to a scratch Relate store in
`.monk/` (removed afterwards), creates the uniqueness constraints
(`Note.key`, `Entity.key`, `Tag.name`) in Neo4j, and runs
`relate push --nodes-update Note=replace --updated-at updated_at`.

## Recall

```bash
monk recall 'MATCH (n:Note)-[:MENTIONS]->(e:Entity {key: $k})
             RETURN n.vault AS vault, n.source_id AS id' -p 'k=person:frank herbert'
```

Rows print as JSON lines. Recall runs in a read session, so Neo4j refuses
any write. It stops at `[memory] row_limit` rows (`--limit` to change) and
gives up after `[memory] timeout_secs`. `-p name=value` passes a parameter;
the value is read as JSON when it parses (`-p n=3`, `-p 'ids=["a","b"]'`).

### Queries worth keeping

```cypher
// What connects my vaults: entities more than one vault mentions
MATCH (n:Note)-[:ABOUT|MENTIONS]->(e:Entity)
WITH e, collect(DISTINCT n.vault) AS vaults WHERE size(vaults) > 1
RETURN e.key, vaults

// Everything about one entity, with where it came from
MATCH (n:Note)-[r:ABOUT|MENTIONS]->(:Entity {key: $k})
RETURN n.vault, n.source_id, type(r), n.updated_at ORDER BY n.updated_at DESC

// Notes that left their vault
MATCH (n:Note) WHERE n.archived_at IS NOT NULL
RETURN n.vault, n.source_id, n.archived_at
```

## Neo4j Browser and Bloom

- Browser: <http://127.0.0.1:7474>. `:schema` shows the three `monk_*`
  constraints. `MATCH p=(:Note)-[:MENTIONS]->(:Entity) RETURN p LIMIT 100`
  draws the people and things your notes talk about.
- In a result, click the `Note` label and set its caption to `title`;
  return `n.vault` alongside to see which vault each note came from.
- Bloom (Neo4j Desktop or Aura): a perspective with `Note`, `Entity` and
  `Tag`, searching `Entity.name` and `Note.title`, makes a good map of
  long-term memory. Bloom is not in the community Docker image.
- Treat Neo4j as read-mostly: edit notes in the vault and promote again.
  Hand edits to a `Note` are overwritten by its next promotion.
