# 0021. The agent can use a local model server; API keys typed in the app go to the OS keychain

- Status: Accepted
- Date: 2026-12-09

## Context

The agent talks to the Claude API ([ADR 0004](0004-agent-on-the-messages-api.md)).
Two requests came with the desktop app's AI settings:

1. Run the agent on a model on this machine, as LM Studio users do, so no
   note excerpt leaves it. LM Studio (0.4.1 and later) and Ollama (0.14 and
   later) serve an Anthropic-compatible `POST /v1/messages` on localhost,
   with streaming and tool use. Both also list their models at
   `GET /v1/models`.
2. Enter an API key in the app. Until now credentials came only from
   `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` or `ant auth login`, and
   Monk never stored one.

Monk does not use OpenAI-compatible endpoints (CLAUDE.md), and the vault
must not hold secrets: it is synced and shared with git and file-sync
tools ([ADR 0010](0010-sync-with-git-and-file-sync-tools.md)).

## Decision

- `[agent] provider` is `anthropic` (the default: the Claude API, unchanged)
  or `local`: any server with an Anthropic-compatible Messages API. It is
  still one loop on `/v1/messages`, the same SSE parser, tools and approvals.
  Nothing speaks the OpenAI format.
- `[agent] base_url` names the server. Empty means `ANTHROPIC_BASE_URL` or
  the Claude API for `anthropic`, and `http://localhost:1234` (LM Studio)
  for `local`. A `local` address must be on this machine (`localhost` or a
  loopback IP) unless `[agent] allow_remote = true`. This is the same rule
  as `[memory] allow_remote`.
- A local server gets only the Messages API's common fields: `model`,
  `max_tokens`, `stream`, `system` (as text), `messages` and `tools` (name,
  description, schema). It gets no adaptive thinking, effort, server-side
  fallbacks, prompt caching, `tool_choice`, `strict` or beta header. Ollama
  rejects or ignores those fields, and LM Studio does not document them.
- An API key typed in the app is stored in the OS keychain (the Secret
  Service on Linux, Keychain on macOS, Credential Manager on Windows),
  through the `keyring` crate, under service `monk`. There is one entry per
  provider (`anthropic-api-key`, `local-api-key`), for every vault of the
  user. It is never written to the vault, a log or a transcript.
- Credential order for the Claude API: `ANTHROPIC_API_KEY`,
  `ANTHROPIC_AUTH_TOKEN`, the keychain, then `ant auth login`. A local
  server gets only its own saved key, or none. A Claude key is never sent
  to it. `MONK_NO_KEYCHAIN` turns keychain reads off (headless machines, CI).

## Consequences

- The agent works offline with LM Studio or Ollama, and the vault's
  excerpts stay on the machine. The approval rule is unchanged: every
  write is still a proposal the user decides on.
- Local models lose what only the Claude API offers: refusal fallbacks,
  adaptive thinking, effort and prompt caching. Strict tool schemas are not
  enforced either, so an input that fails the schema check comes back to
  the model as an error, as it does today. Answer quality depends on the
  local model, and `monk eval` scores only the Claude API.
- `[agent] max_tokens` (64000 by default) can be more than a local model's
  context window. Users lower it on the AI settings page.
- `monk-agent` depends on `keyring` and, on Linux, on a running Secret
  Service (GNOME Keyring, KWallet) to save a key. Without one, the page says
  that the keychain cannot be reached, and environment variables and `ant`
  still work.
- The rule that the agent uses only the Messages API holds. Supporting an
  OpenAI-format server would need a new ADR.
