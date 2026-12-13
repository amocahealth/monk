# Architecture Decision Records

One file per decision that is hard to reverse. Copy `template.md`, take the next
number, and link the new ADR from [architecture.md](../architecture.md) if it
changes the big picture. Never edit an accepted ADR's decision: supersede it
with a new one.

| # | Decision | Status |
|---|---|---|
| [0001](0001-markdown-is-the-source-of-truth.md) | Markdown files are the source of truth | Accepted |
| [0002](0002-relate-as-the-harness-graph.md) | Relate (embedded) is the harness graph | Accepted |
| [0003](0003-neo4j-for-long-term-memory.md) | Neo4j is the long-term memory | Superseded in part by 0029 |
| [0004](0004-agent-on-the-messages-api.md) | The agent runs its own loop on the Claude Messages API | Accepted |
| [0005](0005-vault-edits-are-reviewed-patches.md) | Vault edits are reviewed, hash-checked, atomic patches | Accepted |
| [0006](0006-types-and-property-types.md) | Types live in `.monk/types/`, property value types in `.obsidian/types.json` | Accepted |
| [0007](0007-base-files-for-database-views.md) | Database views are Obsidian `.base` files, evaluated over the scan | Accepted |
| [0008](0008-history-snapshots.md) | Note history is content-addressed snapshots in `.monk/history/` | Accepted |
| [0009](0009-dioxus-desktop-app.md) | The desktop app is Rust: Dioxus over the system webview, with a block editor | Accepted (source mode: see 0023) |
| [0010](0010-sync-with-git-and-file-sync-tools.md) | Sync is git and file-sync tools first, with reviewed pulls; Monk runs no server | Accepted |
| [0012](0012-embedding-provider.md) | Embeddings come from a local static model (Model2Vec), fetched once on request | Accepted |
| [0013](0013-working-memory-storage.md) | Agent working memory lives in the harness graph, backed by an append-only log | Accepted |
| [0014](0014-relate-transport.md) | Long-running processes write to the harness graph through `relate serve`; math, Mermaid and highlighting are bundled Rust renderers | Accepted |
| [0017](0017-distribution-and-the-relate-dependency.md) | Monk ships as packages (Ubuntu `.deb`, macOS `.dmg`, Windows installer) that bundle `relate` | Accepted |
| [0021](0021-agent-providers-and-keychain.md) | The agent can use a local Anthropic-compatible model server (LM Studio, Ollama); API keys typed in the app go to the OS keychain | Accepted |
| [0022](0022-managed-sglang-server.md) | The app starts and stops an SGLang server the user installed (Linux GPU only), in its own process group | Accepted |
| [0023](0023-rust-editor-engine.md) | Source mode runs on a Rust editor engine: a rope, cursors, undo and tree-sitter Markdown | Accepted |
| [0024](0024-product-identity-and-license.md) | "Monk" by AMOCA Inc.: proprietary licence, bundle and keychain id `com.amoca.monk` (migrated) | Accepted |
| [0025](0025-obsidian-themes-and-appearance.md) | Obsidian themes apply through their variables; theme, mode, zoom and layout are app-wide | Accepted |
| [0026](0026-projects.md) | Any folder opens as a project, its state kept outside it; language servers run only in trusted folders | Accepted |
| [0027](0027-code-intelligence.md) | Code is coloured by tree-sitter in Rust; language servers over LSP; extensions from Open VSX, used declaratively | Accepted |
| [0028](0028-claude-code-provider.md) | The agent can run as Claude Code under its own sign-in (a subscription), with only Monk's MCP tools; `auto`, the default, picks it when signed in | Accepted |
| [0029](0029-relate-first-memory-neo4j-backup.md) | Long-term memory is a local Relate store shared by the user's vaults; Neo4j is an optional backup, remote over TLS | Accepted |
| [0030](0030-research-knowledge-model.md) | A research knowledge model: a type pack, typed relations from link properties, citekeys, identifier keys, network only on request | Accepted |
| [0031](0031-data-reports.md) | Data reports: a `chart` base view kind drawn by Monk, Dataview queries converted to bases, reports as `type: Report` notes whose citations are checked before they are proposed | Accepted |
| [0032](0032-composable-relate-packs.md) | Relate stores that keep a key contract are packs: built from Cypher sources, checked, and composed on shared keys into `.rl` bundles | Accepted |
| [0033](0033-multi-agent-missions.md) | Long missions run role sub-agents under a deterministic scheduler over their own Relate store; the user approves the plan and the delivery, nothing in between | Accepted |
| [0034](0034-vfs-native-vault.md) | The vault is a live, writable graph: per-file projection with headings as nodes; Cypher writes are dry-run, mapped through a closed round-trip table to reviewed file edits, or refused | Accepted |
| [0035](0035-terminals.md) | Terminals: a Rust emulator over a PTY drawn by Dioxus; agent profiles reviewed (Monk's tools only) or full; worktrees outside the repository | Accepted |
| [0036](0036-github-through-gh.md) | GitHub through the GitHub CLI: Monk keeps no token; each folder uses an account, passed to git, gh and terminals by environment | Accepted |
| [0037](0037-arm64-packages.md) | Packages for x86_64 and ARM64 (Snapdragon), built natively per architecture from `build/<system>/`; Windows ARM64 bundles the x64 `relate.exe`, run under emulation | Accepted |
