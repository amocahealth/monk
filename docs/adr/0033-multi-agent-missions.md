# 0033. Multi-agent missions

- Status: Accepted (2026-12-12, built)
- Date: 2026-12-12

## Context

Monk's agent is one loop with one session. Its working memory is a few
nodes in the harness graph. That suits questions. It does not suit a job of
many hours: writing a novel, developing a screenplay, building a university
course. Such a job needs:

- many sub-agents, each with a small, focused context;
- a shared memory that keeps them consistent: continuity facts,
  characters, the prerequisite graph, what each finished part says;
- a way to resume after a stop;
- a budget.

It must also keep Monk's rule that nothing reaches the vault without the
user's approval ([ADR 0005](0005-vault-edits-are-reviewed-patches.md)).
Asking for approval on every memory write of a hundred sub-agents is not
workable.

## Decision

1. **One Relate store per mission,** at `<vault>/.monk/missions/<id>/graph`.
   It is the task board and the shared memory: tasks, pieces, entities,
   facts, issues and decisions, all keyed, so the store is a pack
   ([ADR 0032](0032-composable-relate-packs.md)). It is seeded by composing
   packs. It is separate from the harness graph, which stays rebuildable
   from the vault.
2. **Two approval gates, and none in between.**
   - The user approves the planner's task plan before any drafting starts.
   - Finished pieces reach the vault only as `create_note` proposals in
     `.monk/agent/pending/`, reviewed with `monk proposals review`.
   - Between the gates, sub-agents write to the mission store without a
     prompt. They are never given the vault's write tools.
3. **A deterministic scheduler with LLM workers.**
   - Code, not a model, picks ready tasks, claims them, runs up to N
     sub-agents on threads, retries, and stops on the budget.
   - Reviews and revisions come from the template's rules, which the user
     accepted with the plan, not from new planning.
   - The runner serves the mission store (`relate serve`) for the whole
     run. That keeps one writer per store
     ([ADR 0014](0014-relate-transport.md)) and keeps a second runner out.
   - Tasks a killed run left `running` are requeued by the next run; there
     are no leases.
4. **Context assembled from the graph.** Each sub-agent's first message is
   assembled deterministically from the store, within a character budget.
   Sub-agents can pull more through read-only memory tools.
5. **The Messages API first.** Sub-agents run in Monk's own loop, so `anthropic`,
   `local` and `sglang` all work, and the request is the agent's: adaptive
   thinking, explicit effort, strict tools, fallbacks and prompt caching.
   Each role's system prompt is fixed, so parallel workers share the cache.
   `auto` and `claude-code` use the Claude API for missions; Claude Code
   sub-agents are a later step.

## Consequences

- A mission can run for hours, stop on a budget, and resume. Its memory
  outlives it as a composable pack.
- Sub-agents can write wrong facts to the mission store without review. The
  costs are bounded: the store is not the vault, review tasks check
  continuity, `retract_fact` exists, and every write is in the store and in
  `events.jsonl`.
- Missions spend real tokens. The budget, `--max-tasks` and `--until`
  bound a run, and `[mission] max_parallel` bounds concurrency.
- Templates, which are TOML, decide roles, tools and review rules. A
  template cannot grant the vault's write tools.
- Not yet: a desktop Missions page, Claude Code sub-agents, and mission
  tools over `monk mcp`.
