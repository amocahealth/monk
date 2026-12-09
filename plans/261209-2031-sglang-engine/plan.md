---
title: "SGLang engine in the app"
description: "Monk starts, watches and stops an SGLang server the user installed, and the agent talks to it through SGLang's Anthropic-compatible /v1/messages."
status: completed
priority: P2
effort: "1.5d"
branch: phase-5-sync-publish
tags: [feature, desktop, agent, rust]
blockedBy: []
blocks: []
created: 2026-12-09
---

# SGLang engine in the app

## Outcome

On Linux with an NVIDIA or AMD GPU, the AI settings page has a third model
server, **SGLang**: pick a Hugging Face model (or a local folder), Start, watch
it load (status and log tail), and ask the agent. Monk launches
`python -m sglang.launch_server` on 127.0.0.1, waits until `/v1/models`
answers, and stops the server, with all its worker processes, when asked or
when the app exits, however it exits.

Decided with the user: Monk manages an SGLang the user installed (no bundled
Python, no installer, no Docker); Linux GPU only.

## Constraints

- One loop, Messages API only (ADR 0004, 0021): SGLang serves `/v1/messages`
  (since Feb 2026). No OpenAI-format code.
- Tool calls come back as `tool_use` blocks only with `--tool-call-parser`:
  Monk picks one from the model name unless set.
- The server binds loopback only; no API key; a Claude key never goes there.
- No orphaned processes: own process group, SIGTERM then SIGKILL to the group,
  a pipe that stops it when Monk dies (process-management rule).
- One server per port: if something already answers there, Monk says so and
  starts nothing.

## Non-goals

Installing SGLang or CUDA; downloading models outside SGLang's own first-run
download; macOS (MLX) and Windows; several models at once.

## Acceptance criteria

1. `[agent] provider = "sglang"`, `[sglang]` launch settings; `agent.model` is the model SGLang loads.
2. AI page: SGLang card (disabled off Linux with the reason), Check install, Start/Stop, state (stopped, loading with elapsed time, ready, failed with the reason), log tail.
3. `[sglang] autostart` starts it with the app when it is the provider.
4. The agent answers through it with tools (mock-tested; live needs a GPU).
5. Stop and app exit leave no SGLang process (tested with a fake server that forks).
6. fmt, clippy -D warnings, tests pass; ADR 0022, docs, PLAN.md updated.

## Steps

1. `monk-core`: provider `sglang`, `SglangConfig`, endpoint rules.
2. `monk-app/src/sglang.rs`: launch arguments, parser guess, install check, `Server` (wrapper, process group, monitor thread, log ring), App ownership and autostart.
3. Chat worker: a plain message when SGLang is not running.
4. Settings keys and the AI page's SGLang group; agent panel label.
5. ADR 0022, docs/agent.md, configuration.md, app.md, PLAN.md.

## Verification

Unit tests for arguments, parser guess, endpoints; lifecycle test with a fake
`python` script that forks a child and prints logs; readiness against a mock
`/v1/models`; desktop SSR tests. Live check needs a Linux GPU machine:
`uv pip install sglang`, then Start in the app with `Qwen/Qwen3-8B`.
