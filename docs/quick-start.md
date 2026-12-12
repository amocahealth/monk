# Quick start

A tour of the first commands. It assumes `monk` and `relate` are installed
([install.md](install.md)).

## Try the example vault

Work on a copy, so the example in the repo stays unchanged:

```bash
cp -r examples/vault /tmp/monk-demo && monk init /tmp/monk-demo
monk --vault /tmp/monk-demo index
monk --vault /tmp/monk-demo links Monk
```

In the desktop app, **Or load an example › Research example** on the welcome
screen opens a copy of `examples/research-vault`: sources, claims, evidence
and hypotheses on sleep and memory. The copy lives in your data folder; the
example itself is never changed ([app.md](app.md#build-and-run)).

## Use your own notes

Point Monk at any folder of Markdown. An Obsidian vault works as-is, and
`monk init` never changes existing notes.

```bash
monk init ~/notes
cd ~/notes
monk index                 # scan the Markdown into the harness graph
monk watch                 # keep it current while you write (Ctrl-C to stop)
monk stats                 # notes, tags, links, missing links
monk links "Some Note"     # outgoing links and backlinks
monk map "Some Note" --open
monk search 'tag:book -[status:read] "the end"'
monk query "MATCH (n:Note)-[:TAGGED]->(:Tag {name: 'project'}) RETURN n.title LIMIT 10"
monk doctor                # check relate, the vault and long-term memory
```

For research, `monk init ~/notes --preset research` adds the research types
(sources, claims, evidence, experiments, data, concepts); see
[research.md](research.md).

## Ask the agent

```bash
monk ask "What do my notes say about spaced repetition?"
monk chat
```

Answers cite your notes. Any change the agent proposes waits for your
approval. Setting up a Claude key or a local model: [agent.md](agent.md).

## Keep knowledge across vaults

Long-term memory is a second Relate store in your data folder, shared by all
your vaults. It needs no setup:

```bash
monk promote --tag evergreen --apply
monk recall 'MATCH (n:Note) RETURN n.vault AS vault, count(*) AS notes'
```

To back it up to a Neo4j 2026.x server (TLS for any machine but this one):

```bash
$EDITOR ~/.local/share/monk/memory/neo4j.env   # NEO4J_URI=neo4j+s://..., NEO4J_PASSWORD=...
# then set `neo4j.enabled = true` in ~/notes/.monk/config.toml
monk memory backup --apply
monk doctor
```

`docker compose up -d` in this repo starts a local Neo4j on `127.0.0.1` to
try the backup with ([memory.md](memory.md)).

## Next

- [commands.md](commands.md): every command on one page.
- [app.md](app.md): the desktop app.
- [research.md](research.md): citations, claims and evidence.
