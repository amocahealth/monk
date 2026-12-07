# 0004. The agent runs its own loop on the Claude Messages API

- Status: Accepted
- Date: 2026-12-07

## Context

Monk's agent reads local files and local databases, and every write must pause
for a human decision shown in a local UI. Anthropic offers the Messages API
(you run the loop), SDK tool runners (none for Rust), the Claude Agent SDK
(Python/TypeScript), and Managed Agents (hosted loop and sandbox).

## Decision

Implement the tool loop in Rust (`monk-agent`) over raw HTTPS to
`POST /v1/messages` with `reqwest`: streaming, adaptive thinking, configurable
effort, strict tool schemas, refusal handling with server-side fallbacks. The
default model is `claude-opus-5-5`, configurable per vault.

## Consequences

- Full control over approvals, logging and which excerpts leave the machine.
- We own the SSE parsing, the retry policy and the API version upgrades. Pin
  `anthropic-version` and check the current docs before changing the request
  shape.
- MCP exposure (`monk mcp`) lets other agents (Claude Code included) use the
  same tools.
- A scheduled cloud job (a nightly digest) may later use Managed Agents.
  That would be a separate ADR.
