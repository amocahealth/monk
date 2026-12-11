# 0028. The agent can run as Claude Code, under its own sign-in, with only Monk's tools

- Status: Accepted
- Date: 2026-12-12

## Context

Many users already pay for an AI subscription and have its agent program
signed in on their machine: Claude Code (`claude`), and others such as the
Antigravity CLI (`agy`), the Cursor CLI and Grok Build. They want Monk's
agent to use that subscription instead of a separate API key, and Claude
Code by default.

Two rules constrain how. Monk never takes another program's credentials:
a subscription's tokens belong to the program the user signed in to, and
Anthropic does not allow third-party apps to reuse Claude subscription
sign-ins. And nothing writes the vault except a change the user approved
([ADR 0005](0005-vault-edits-are-reviewed-patches.md)).

`claude -p` runs one question headless and streams its work as JSON lines.
With `--tools ""` it has none of its own tools, and with
`--strict-mcp-config` only the MCP servers it is given. Monk already serves
its tools over MCP, and those tools only queue writes for review (`monk
mcp`, `monk_agent::pending`).

The other programs were tried as well (December 2026):

- `agy` 1.5.28 serves the Agent Client Protocol (ACP) and takes MCP servers
  per session. But its own `write_file` tool wrote files, in the vault and
  outside its workspace, without asking the client in any mode. It
  also ignored the client's file system when the client offered one. Only
  shell commands and MCP calls asked for permission, and no setting turns
  its file tools off.
- The Cursor CLI and Grok Build were not installed on the test machine.
  The way they handle file writes is not known.

## Decision

- `[agent] provider = "claude-code"` runs each question as `claude -p`
  (`monk_agent::claude_code`), in the vault folder, with:
  `--output-format stream-json --include-partial-messages` (the panel
  shows text and tool calls as they come), `--tools ""`,
  `--strict-mcp-config` with one MCP server `monk`, `--allowedTools
  mcp__monk`, `--permission-mode dontAsk` (anything else is refused, never
  asked about), `--disable-slash-commands`, and a short appended system
  prompt. A follow-up question uses `--resume` with Claude Code's session id.
  The question goes in on stdin. `[agent] model` is passed if it names a
  Claude model, and `[agent] effort` always.
- Monk's MCP server is the app binary itself, `monk-app --mcp VAULT`
  (`monk_app::mcp`), so the app needs no `monk` on `PATH`. It shares the
  graph through the app's `relate serve`. Its write tools queue proposals
  in `.monk/agent/pending/`. After the answer, the chat panel reviews what
  the question queued, one proposal at a time, through the usual approval
  path, before the question ends.
- Monk never reads Claude Code's credentials. It checks the sign-in with
  `claude auth status` and keeps only the method (for example "claude.ai"),
  never the account's email.
- `auto` is the new default provider. Claude Code if it is installed and
  signed in, else the Claude API exactly as `anthropic`, with the same key
  in the keychain. `auto` never picks another vendor's program. The `monk`
  CLI (`monk ask`, `monk chat`) treats `auto` as `anthropic`.
- Antigravity, Cursor and Grok Build are detected and listed on the AI
  settings page, not offered. They can become providers once one can be
  run so that it cannot write files without Monk.

## Consequences

- A Claude subscription works in the app with no key, on any machine with
  Claude Code signed in. The vault's safety does not depend on Claude
  Code's own permission settings: its built-in tools are absent, not
  merely denied.
- Claude Code answers through its own loop. Monk's session transcripts,
  refusal fallbacks and `max_steps` do not apply, and the conversation is
  kept in Claude Code's session store, not `.monk/agent/sessions/`.
- Writes are approved after the answer rather than mid-turn, so Claude Code
  says a change is queued, not made. This is the same as for any MCP client.
- Claude Code's flags and stream format may change. The parser ignores
  what it does not know, and a run that ends without a `result` reports
  Claude Code's own error text.
- A vault opened with an existing config that sets no `provider` moves from
  the Claude API to Claude Code when it is signed in. Set `provider =
  "anthropic"` to keep the API.
