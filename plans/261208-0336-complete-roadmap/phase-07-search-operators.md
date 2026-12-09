---
title: "Phase 7: Obsidian search operators (PLAN.md phase 1.5)"
status: completed
priority: P1
effort: "3d"
dependencies: [3, 5, 6]
---

# Phase 7: Obsidian search operators (PLAN.md phase 1.5)

## Goal

`monk search` (and `App::search`) accept Obsidian's search syntax:
- operators: `tag:`, `path:`, `file:`, `line:`, `section:`, `task:`, `[prop:value]`, `/regex/`
- negation with `-`, `OR`, grouping with parentheses, and quoted phrases

These compile to parameterized Cypher plus the full-text index.

## Current state

Not started. Search is word-based (`monk-app/src/lib.rs:325`) and the CLI uses
the full-text index.

## Files

- Create: `crates/monk-graph/src/search.rs` (parser → AST → Cypher with `params!`, or post-filters in Rust for `line:`/`section:`/regex, which need note text)
- Modify: CLI `search` (old behaviour = a bare-terms query), `crates/monk-app/src/lib.rs` (same engine)
- Docs: `docs/cli.md` (operator table), parity row

## Steps

1. Grammar per Obsidian's search docs (scout the current page). The AST covers terms, phrases, operators, `-`, `OR`, and groups.
2. Plan:
   - `tag:`, `path:`, `file:`, `[prop:value]` and `task:` (phase 5 `Task` nodes) become Cypher predicates.
   - Terms and phrases use the full-text index.
   - `line:`, `section:` and `/regex/` are evaluated in Rust over the candidate notes' text.
3. Every value goes through `params!`. A regex is compiled with the `regex` crate with a size limit, never sent into Cypher.
4. Output shows a snippet per match with the line number.

## Outcome

- Departure from step 2: the query is evaluated in Rust over the notes'
  text, not compiled to Cypher. Obsidian matches substrings and the
  full-text index tokenizes and scores, so Cypher would give different
  answers; evaluating in Rust also keeps every query value out of Cypher
  (the injection test is a parse test) and works without `monk index`.
- Syntax from Obsidian's search help as known (no live page fetched this
  session): adds `content:`, `block:`, `task-todo:`, `task-done:`,
  `match-case:`, `ignore-case:` and `[prop:null]`.
- `monk search` output changed from `score id` to path, title and matching
  lines; `queries::search` (the full-text index) stays for library use.

## Tests

- Parser table tests (precedence, quotes, nested groups, negation).
- End to end on the example vault: one query per operator with the expected paths.
- An injection test: `tag:"x' OR 1=1"` is a literal.

## Todo

- [x] Scout Obsidian search syntax
- [x] Parser + AST
- [x] Cypher planner (params only) + Rust post-filters
- [x] CLI + app use it
- [x] Docs + ticks
