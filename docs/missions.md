# Missions: long multi-agent jobs

A **mission** is a job too long for one conversation: a novel, a
screenplay, or a university course in mathematics and quantum physics.

1. **A planner** sub-agent proposes a plan of tasks, and you approve it.
2. **Role sub-agents** work the tasks in parallel, each with a small,
   focused context. A writer, a continuity reviewer, a lecturer and a
   problem-setter are examples of roles.
3. **They share a memory** in Relate: the decisions, the characters and
   concepts, the facts later tasks must respect, and a summary of every
   finished piece.
4. **Finished pieces come back as proposals** for your vault, and you
   review them.

The decision record is [ADR 0033](adr/0033-multi-agent-missions.md).

![A mission: the planner proposes tasks; you approve the plan; the scheduler runs role sub-agents in parallel over the mission's Relate store, adding reviews and revisions; delivery queues create_note proposals that you review before anything reaches the vault.](diagrams/mission.svg)

## Two gates

You approve twice. Nothing in a mission writes your vault.

1. **The plan.** `monk mission plan <id>` runs the planner and shows its
   tasks as a tree. `--approve` lets the run start. Until then
   `monk mission run` refuses.
2. **The delivery.** `monk mission deliver <id>` queues every finished piece
   as a `create_note` proposal in `.monk/agent/pending/`. You approve, edit
   or reject each one in `monk proposals review`, as you would an MCP
   client's.

Between the two gates, sub-agents write freely, but only to the mission's
own store (its memory). They never get the vault's write tools
(`propose_edit`, `create_note`, `create_report`, `remember`). Their read
tools on the vault are the agent's read tools.

## A run

```bash
monk mission templates
monk pack build examples/relate/math-foundations -o /tmp/m.rl
monk pack build examples/relate/quantum-physics -o /tmp/q.rl
monk mission new curriculum "An introductory quantum mechanics course for second-year physics students" \
  --title "Intro QM" --seed /tmp/m.rl --seed /tmp/q.rl --brief "12 lessons, Dirac notation from lesson 3"
monk mission plan intro-qm             # the planner proposes; read the tree
monk mission plan intro-qm --approve   # gate 1
monk mission run intro-qm --parallel 3 # stops when done, out of budget, or blocked; run again to resume
monk mission status intro-qm
monk mission show intro-qm lesson-03   # a task and its piece; or artifact:<key>
monk mission deliver intro-qm          # gate 2: queued as proposals
monk proposals review
monk mission pack intro-qm -o intro-qm.rl   # its memory, as a pack
```

| Command | What it does |
|---|---|
| `monk mission templates` | The templates: built in (`book`, `screenplay`, `curriculum`) and the vault's own |
| `monk mission new <TEMPLATE> <GOAL…> [--title T] [--brief B] [--seed X.rl]... [--budget-tokens N]` | Create the mission: its store, seeded from packs, and its roles |
| `monk mission plan <ID> [--approve] [--replan]` | Run the planner if there is no plan (or with `--replan`), show the tree, approve |
| `monk mission run <ID> [--parallel N] [--max-tasks N] [--until TASK]` | Work the approved plan; resumable |
| `monk mission status [ID]` / `list` | State, tokens, the tree and the last events; every mission |
| `monk mission show <ID> <TASK\|artifact:KEY>` | A task with its latest piece, or a piece with its issues |
| `monk mission deliver <ID> [--task T] [--again] [--force]` | Queue finished pieces as `create_note` proposals |
| `monk mission pack <ID> -o OUT.rl [--force]` | The mission's memory as a composable pack |

Ctrl-C during `monk mission run` stops it gracefully: no new task starts,
and the running ones finish and are saved. Press it again to quit at once;
the next `run` resumes either way.

### From another agent

`monk mcp` serves four mission tools beside the vault's
([agent.md](agent.md#interfaces)), so Claude Code or an IDE agent can follow
a mission:

| Tool | What it does |
|---|---|
| `mission_list` | The vault's missions: id, status, title, template, tasks done |
| `mission_status(id)` | What `monk mission status` prints: goal, plan approval, tokens, the task tree, the last events |
| `mission_show(id, key)` | What `monk mission show` prints for a task, artifact, entity or fact |
| `mission_deliver(id, task)` | Queues the finished pieces as `create_note` proposals, as `monk mission deliver` does; nothing is written until you approve them |

Approving a plan and running it are not tools: both spend the token budget,
so they stay with you (`monk mission plan --approve`, `monk mission run`).

## On disk

A mission lives in `<vault>/.monk/missions/<id>/`:

| Path | What |
|---|---|
| `graph/` | Its Relate store (a directory store): the task board and the shared memory |
| `template.toml` | Its template as it was when it began; editing a template later does not change a mission under way |
| `events.jsonl` | One JSON line per event: created, planned, approved, started, done, failed, added, delivered |
| `sessions/` | Every sub-agent's transcript (`<session>.jsonl`), as `monk chat` keeps them |

The store is git-ignored, so a mission stays on the machine that ran it;
the other files travel with the vault, like the agent's sessions. Sub-agent
sessions are also recorded as `Session` nodes in the harness graph, like the
agent's. Mission memory never enters the harness graph, and
`monk index` does not touch it.

## Templates

A template names the roles, the kinds of task, and which kinds are reviewed
and delivered. The built-in templates are in
`crates/monk-mission/templates/`. Put your own in
`.monk/missions/templates/<name>.toml`; a vault template with a built-in
name replaces the built-in one.

| Template | Roles | Kinds (reviewed by) | Seeds that suit it |
|---|---|---|---|
| `book` | planner, writer, continuity | groundwork; chapter (continuity) | story-craft, novel |
| `screenplay` | planner, screenwriter, script-doctor | treatment; scene (script-doctor) | story-craft, screenplay |
| `curriculum` | planner, lecturer, problem-setter, pedagogy-reviewer | syllabus; lesson and exercises (pedagogy-reviewer) | math-foundations, quantum-physics, university-program |

```toml
name = "book"
description = "…"
seeds = ["story-craft", "novel"]

[[roles]]
name = "writer"                 # one role must be `planner`
effort = "high"                 # empty: [mission] effort, else [agent] effort
tools = ["record_facts", "upsert_entities", "search_notes", "read_note"]
prompt = """…"""

[[kinds]]
name = "chapter"
description = "One chapter, in finished prose"
role = "writer"
review_by = "continuity"        # optional
deliver = true
note_type = "Chapter"           # the note's `type`
path = "Books/{mission}/{order:02} {title}.md"   # also {kind}, {order}
```

**Every role has these tools:** `memory_search`, `memory_query` and
`get_artifact`. The planner also has `propose_tasks`, `record_decisions`
and `upsert_entities`. Every other role also has `submit_artifact`.

**`tools` may add any of these:**

- mission memory: `record_facts`, `retract_fact`, `upsert_entities`,
  `raise_issue`, `record_decisions`;
- the vault's read tools: `search_notes`, `read_note`, `note_links`,
  `graph_query`, `recall`, `semantic_search`, `vault_schema`, `run_view`.

A template that names a write tool for the vault is refused.

## The scheduler

`monk mission run` is deterministic code; no model decides what runs next.
It holds the mission store for the whole run (`relate serve`), so every
worker's writes go through one writer. A second `run`, or a `plan` during a
run, fails with "running in another process". It then repeats these steps.

1. **Find the ready tasks.** A task is ready when it is `planned` and every
   task it depends on is done, together with that task's reviews and
   revisions. It takes them in reading order.
2. **Claim a task and start a sub-agent** on one of up to `--parallel`
   threads (default `[mission] max_parallel`). Each sub-agent gets:
   - its role's system prompt: shared rules, then the role's prompt. The
     prompt is identical for every worker of a role, so they share the
     prompt cache;
   - its role's tools;
   - a fresh session;
   - the context assembled for its task (below).
3. **When a sub-agent ends:**
   - **It submitted a piece:** the task is `done`, its tokens are counted,
     and the template's rules may add follow-ups:
     - a work task whose kind has `review_by` gets a **review** task;
     - a review that raised a `major` issue gets a **revision** task,
       until `[mission] max_revisions` is reached. A revision resolves the
       issues it answers. With the default of 1, a piece is reviewed once
       and revised at most once.

     Tasks that depend on the piece wait for its reviews and revisions.
   - **It did not submit,** or the call failed: the task is retried with
     the error in its brief, up to 3 tries, then marked `failed`.
   - **A safety classifier declined it:** the task fails at once, with no
     retry.
4. **Stop** when everything is done, nothing more can start, `--max-tasks`
   is reached, or the **budget** is spent (`[mission] budget_tokens`, or
   `--budget-tokens` at `new`). The budget counts input, output and
   cache-write tokens; cache reads are not counted. Tasks already running
   finish first.

The mission's status is then `done`, `paused` (with the reason) or
`blocked` (a task failed; `monk mission plan <id> --replan` plans around
it).

**Resuming.** Run `monk mission run` again. A run killed mid-task leaves
the task `running`, and the next run puts it back to `planned`.

## Smart memory: what each sub-agent is shown

Monk assembles each sub-agent's first message from the mission store. The
same store and task always give the same text, within `[mission]
context_chars`. Each section is wrapped in `<memory kind="…">` as data.

| Section | What it holds | When space runs short |
|---|---|---|
| Mission | Goal, brief, synopsis, every decision | Always kept |
| Task | Its brief and the last try's error. A review gets the piece to review; a revision gets the piece and its open issues | Always kept |
| What it builds on | The latest version of each task it depends on | Full text up to half the budget, then summaries |
| Entities | Characters, places and concepts named in the brief, with their active facts | Facts dropped first |
| The story so far | Summaries of the other finished pieces | The nearest in reading order kept first |
| Seeds | Nodes whose keys the brief names (`concept:eigenvalue`, `chapter:la-03`), their neighbours, and for concepts their prerequisites up to three steps, with the lessons that already teach them | Shortened to the node itself |
| Related | Facts and pieces close in meaning to the brief | Dropped first |

The table is in display order. Space is spent in another order: mission,
task, dependencies, entities, story, seeds, related.

Sub-agents can also pull memory themselves:

- `memory_search`: full-text search over facts, entities and pieces, plus
  vector search when an embedder is set up;
- `memory_query`: read-only Cypher, timed and row-capped like
  `graph_query`;
- `get_artifact`: a piece in full.

**Embeddings.** Facts and piece summaries are embedded as they are written,
with the vault's `[embed]` embedder: Model2Vec when it has been fetched,
the hashed fallback otherwise
([ADR 0012](adr/0012-embedding-provider.md)). This works offline. The
vector indexes are made at `monk mission new`, sized to that embedder.

## The mission store

The labels, relations and keys: [data-model.md](data-model.md#mission-stores).
Every label is keyed, so the store is a [pack](packs.md).

## Model servers

Sub-agents use the Messages API through Monk's own loop, with the agent's
defaults:

- adaptive thinking;
- `effort` per role, else `[mission] effort`, else `[agent] effort`;
- strict tools;
- streaming;
- server-side fallbacks;
- prompt caching.

**Providers:**

- `anthropic`, `local` and `sglang` work as they do for the agent. A local
  server gets only the common fields, and a Claude key is never sent to it.
- `auto` and `claude-code` use the Claude API for missions.

**Model:** `[mission] model` overrides `[agent] model`.

Claude Code as a sub-agent provider is planned.

## Configuration

`[mission]` in `.monk/config.toml` ([configuration.md](configuration.md)):

| Key | Default | Meaning |
|---|---|---|
| `max_parallel` | 3 | Sub-agents at once |
| `max_tasks` | 200 | Most tasks a plan may hold |
| `budget_tokens` | 2000000 | A new mission's token budget |
| `context_chars` | 60000 | Characters of memory put in front of a sub-agent |
| `max_revisions` | 1 | Review and revision rounds per piece |
| `max_steps` | 40 | Model calls per sub-agent run |
| `model`, `effort` | `""` | Sub-agents' model and effort; empty: `[agent]`'s |
