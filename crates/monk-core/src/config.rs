use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::MONK_DIR;

/// File name of the per-vault config, inside [`MONK_DIR`].
pub const CONFIG_FILE: &str = "config.toml";

/// Why the config file could not be loaded or saved.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file exists but could not be read.
    #[error("cannot read {path}: {source}")]
    Read {
        /// The config file.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
    /// The file is not valid TOML, or has an unknown or mistyped key.
    #[error("invalid config {path}: {source}")]
    Parse {
        /// The config file.
        path: PathBuf,
        /// The TOML error.
        source: toml::de::Error,
    },
    /// The file or its folder could not be written.
    #[error("cannot write {path}: {source}")]
    Write {
        /// The config file.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
}

/// Per-vault configuration, stored at `<vault>/.monk/config.toml`.
///
/// Every field has a default, so an empty file is a valid config. Relative
/// paths are resolved against the vault root.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// `[graph]`: the Relate store.
    pub graph: GraphConfig,
    /// `[neo4j]`: the long-term memory database.
    pub neo4j: Neo4jConfig,
    /// `[memory]`: what may be promoted to long-term memory.
    pub memory: MemoryConfig,
    /// `[agent]`: the agent's model server and limits.
    pub agent: AgentConfig,
    /// `[mission]`: long multi-agent missions (docs/missions.md).
    pub mission: MissionConfig,
    /// How Monk launches SGLang when `[agent] provider = "sglang"`.
    pub sglang: SglangConfig,
    /// `[embed]`: embeddings for semantic search.
    pub embed: EmbedConfig,
    /// `[app]`: the desktop app and quick capture.
    pub app: AppConfig,
    /// `[history]`: snapshots of replaced versions.
    pub history: HistoryConfig,
    /// `[git]`: built-in git.
    pub git: GitConfig,
    /// `[github]`: GitHub through the GitHub CLI (docs/github.md).
    pub github: GithubConfig,
    /// `[publish]`: the static site.
    pub publish: PublishConfig,
    /// `[vault]`: the vault's files.
    pub vault: VaultConfig,
    /// `[periodic]`: daily, weekly and monthly notes.
    pub periodic: PeriodicConfig,
    /// `[tasks]`: `monk done`.
    pub tasks: TasksConfig,
    /// `[zettel]`: unique notes (`monk new --zettel`).
    pub zettel: ZettelConfig,
    /// `[vfs]`: the vault as a live, writable graph (docs/vfs.md).
    pub vfs: VfsConfig,
    /// Saved read-only Cypher queries by name, e.g. for `monk map --query`.
    /// A query used as a map scope returns note ids in a column `id`.
    pub queries: std::collections::BTreeMap<String, String>,
}

/// Built-in git (docs/adr/0010). Off until `monk git init` turns it on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitConfig {
    /// Let Monk commit to the vault's repository.
    pub enabled: bool,
    /// The `git` executable, a name on `PATH` or an absolute path.
    pub bin: PathBuf,
    /// `monk watch` commits changes this often (minutes); 0 turns it off.
    pub auto_commit_minutes: u32,
    /// Push after each automatic commit. Pulls are never automatic.
    pub auto_push: bool,
}

impl Default for GitConfig {
    fn default() -> Self {
        GitConfig {
            enabled: false,
            bin: PathBuf::from("git"),
            auto_commit_minutes: 10,
            auto_push: false,
        }
    }
}

/// GitHub (docs/adr/0036). The accounts are the GitHub CLI's; which one
/// a folder uses is kept in the user's data folder, not here, since this
/// file travels with the vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GithubConfig {
    /// The `gh` executable, a name on `PATH` or an absolute path.
    pub bin: PathBuf,
}

impl Default for GithubConfig {
    fn default() -> Self {
        GithubConfig {
            bin: PathBuf::from("gh"),
        }
    }
}

/// The vault's files.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VaultConfig {
    /// Where new attachments go, when `.obsidian/app.json` has no
    /// `attachmentFolderPath`: a folder, `./` (the note's folder) or
    /// `./sub` (a folder inside it). Empty: the vault root.
    pub attachments_folder: String,
}

/// Daily, weekly and monthly notes, when Obsidian's settings
/// (`.obsidian/daily-notes.json`, the Periodic Notes plugin) do not set
/// them. Daily notes go in `[app] daily_folder`. Formats use moment.js
/// tokens, as in Obsidian.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PeriodicConfig {
    /// File name of a daily note (`YYYY-MM-DD`).
    pub daily_format: String,
    /// Folder of weekly notes; empty: the daily folder.
    pub weekly_folder: PathBuf,
    /// File name of a weekly note (`gggg-[W]ww`).
    pub weekly_format: String,
    /// Folder of monthly notes; empty: the daily folder.
    pub monthly_folder: PathBuf,
    /// File name of a monthly note (`YYYY-MM`).
    pub monthly_format: String,
}

impl Default for PeriodicConfig {
    fn default() -> Self {
        PeriodicConfig {
            daily_format: "YYYY-MM-DD".into(),
            weekly_folder: PathBuf::new(),
            weekly_format: "gggg-[W]ww".into(),
            monthly_folder: PathBuf::new(),
            monthly_format: "YYYY-MM".into(),
        }
    }
}

/// `monk done`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TasksConfig {
    /// Append `✅ YYYY-MM-DD` to a task marked done (the Tasks plugin's
    /// done date).
    pub done_date: bool,
}

impl Default for TasksConfig {
    fn default() -> Self {
        TasksConfig { done_date: true }
    }
}

/// `monk new --zettel`, when `.obsidian/zk-prefixer.json` (Obsidian's
/// unique note creator) does not set them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ZettelConfig {
    /// Folder of new unique notes; empty: the vault root.
    pub folder: PathBuf,
    /// The file name's timestamp, in moment.js tokens.
    pub format: String,
}

impl Default for ZettelConfig {
    fn default() -> Self {
        ZettelConfig {
            folder: PathBuf::new(),
            format: "YYYYMMDDHHmm".into(),
        }
    }
}

/// Long-term memory (`monk promote`, `monk recall`, `monk memory`): a
/// Relate store shared by the user's vaults, optionally backed up to Neo4j
/// (docs/adr/0029).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryConfig {
    /// This vault's name in long-term memory; empty uses the vault
    /// folder's name. Promoted notes are keyed `<vault>:<note id>`.
    pub vault: String,
    /// The memory store's folder. Empty: `<data dir>/memory/graph`; a
    /// relative path is taken from `<data dir>/memory`.
    pub store: PathBuf,
    /// Let the Neo4j backup be on another machine (over TLS only: a
    /// plaintext connection off this machine is always refused). Off:
    /// loopback only.
    pub allow_remote: bool,
    /// Promote note bodies too. Off: titles, tags, properties and links only.
    pub bodies: bool,
    /// `monk recall` returns at most this many rows.
    pub row_limit: usize,
    /// Seconds a recall query may run.
    pub timeout_secs: u64,
    /// Named promotion scopes (`monk promote evergreen`).
    pub scopes: std::collections::BTreeMap<String, ScopeConfig>,
    /// Back up long-term memory every this many hours, from `monk watch`
    /// and the app: to Neo4j when a backup is set up, else a snapshot.
    /// 0: never on its own.
    pub backup_every_hours: u64,
    /// Snapshots kept; older ones are removed after each new one. 0 keeps
    /// them all.
    pub keep_snapshots: usize,
    /// How `monk promote --suggest` scores notes not promoted yet.
    pub suggest: SuggestConfig,
}

/// The weights of promotion suggestions (`[memory.suggest]`): a note's
/// score is the sum of the signals it has. Suggestions are only shown;
/// nothing is promoted without `--apply`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SuggestConfig {
    /// Per note that links to it, up to `max_backlinks`.
    pub backlink: f64,
    /// Backlinks counted at most.
    pub max_backlinks: usize,
    /// When it is linked from more than one top-level folder.
    pub folders: f64,
    /// When it has not changed for `stable_days` days.
    pub stable: f64,
    /// Days unchanged that make a note stable.
    pub stable_days: u64,
    /// When it has at least `min_words` words.
    pub long: f64,
    /// Words that make a note long.
    pub min_words: usize,
    /// When it has a `type:`.
    pub typed: f64,
}

impl Default for SuggestConfig {
    fn default() -> Self {
        SuggestConfig {
            backlink: 1.0,
            max_backlinks: 10,
            folders: 2.0,
            stable: 2.0,
            stable_days: 30,
            long: 1.0,
            min_words: 150,
            typed: 1.0,
        }
    }
}

impl Default for MemoryConfig {
    fn default() -> Self {
        MemoryConfig {
            vault: String::new(),
            store: PathBuf::new(),
            allow_remote: true,
            bodies: false,
            row_limit: 1000,
            timeout_secs: 30,
            scopes: std::collections::BTreeMap::new(),
            backup_every_hours: 0,
            keep_snapshots: 10,
            suggest: SuggestConfig::default(),
        }
    }
}

/// Which notes a promotion takes: those matching any of these.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScopeConfig {
    /// Tags (and the tags nested under them), without `#`.
    pub tags: Vec<String>,
    /// Folders, and everything below them.
    pub folders: Vec<String>,
    /// Note ids.
    pub ids: Vec<String>,
    /// Names of saved queries (`[queries]`) that return note ids as `id`.
    pub queries: Vec<String>,
    /// Promote bodies for this scope; unset follows `[memory] bodies`.
    pub bodies: Option<bool>,
}

/// `monk publish`: a static site from `publish: true` notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PublishConfig {
    /// Site title; empty uses the vault folder's name.
    pub title: String,
    /// Note shown as the home page (id, file name or alias); empty lists
    /// the published notes.
    pub home: String,
    /// Output folder, relative to the vault root. Must be outside the
    /// vault's notes: under `.monk/`, or anywhere outside the vault.
    pub out: PathBuf,
}

impl Default for PublishConfig {
    fn default() -> Self {
        PublishConfig {
            title: String::new(),
            home: String::new(),
            out: PathBuf::from(".monk/site"),
        }
    }
}

/// What a rename made outside Monk (in a file manager, by git, in
/// Obsidian) does to the links that still use the old name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OnRename {
    /// Queue a "fix links" proposal for review (`monk proposals review`,
    /// the app's agent panel). Nothing is written until it is approved.
    #[default]
    Propose,
    /// Only say so; `monk fix-links` shows the fix.
    Off,
}

/// The vault as a live, writable graph (docs/adr/0034).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct VfsConfig {
    /// After a rename made outside Monk, what `monk watch` does about the
    /// links that use the old name.
    pub on_rename: OnRename,
}

/// Earlier versions of notes in `.monk/history/` (docs/adr/0008).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HistoryConfig {
    /// Keep every snapshot this many days; older ones thin out to one per
    /// note per day.
    pub keep_days: u32,
    /// Size cap of the stored versions; the oldest go first. A note's
    /// newest snapshot is always kept.
    pub max_mb: u64,
    /// App saves keep at most one version per note per this many seconds
    /// (0: every save).
    pub save_interval_secs: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        HistoryConfig {
            keep_days: 30,
            max_mb: 500,
            save_interval_secs: 300,
        }
    }
}

/// The Relate harness graph: a derived, rebuildable index of the vault plus
/// the agent's working memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphConfig {
    /// The `relate` executable, a name on `PATH` or an absolute path.
    pub relate_bin: PathBuf,
    /// Store directory, relative to the vault root.
    pub path: PathBuf,
    /// Long-running processes (the app, `monk watch`) keep the store open
    /// in a `relate serve` that other Monk commands write through.
    pub serve: bool,
}

impl Default for GraphConfig {
    fn default() -> Self {
        GraphConfig {
            relate_bin: PathBuf::from("relate"),
            path: PathBuf::from(".monk/graph"),
            serve: true,
        }
    }
}

/// The Neo4j backup of long-term memory (`monk memory backup|restore`,
/// docs/adr/0029). Credentials never live in this file: `env_file` points
/// at a dotenv file with `NEO4J_URI`, `NEO4J_USERNAME`, `NEO4J_PASSWORD`
/// and optionally `NEO4J_DATABASE`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Neo4jConfig {
    /// A Neo4j backup is set up. Off by default: long-term memory needs
    /// no Neo4j.
    pub enabled: bool,
    /// The dotenv file with the connection settings, relative to the
    /// vault. When it does not exist, `<data dir>/memory/neo4j.env` is used.
    pub env_file: PathBuf,
}

impl Default for Neo4jConfig {
    fn default() -> Self {
        Neo4jConfig {
            enabled: false,
            env_file: PathBuf::from(".monk/neo4j.env"),
        }
    }
}

/// The agent (docs/agent.md): which server it talks to, and its limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentConfig {
    /// `auto` (the default: Claude Code when it is installed and signed
    /// in on this machine, else the Claude API; docs/adr/0028),
    /// `claude-code` (the `claude` program and its own sign-in, such as a
    /// Claude subscription), `anthropic` (the Claude API), `local` (a model
    /// server on this machine with an Anthropic-compatible Messages API:
    /// LM Studio, Ollama; docs/adr/0021) or `sglang` (an SGLang server Monk
    /// starts and stops, see [`SglangConfig`]; docs/adr/0022).
    pub provider: String,
    /// The server's base URL. Empty: `ANTHROPIC_BASE_URL`, else the Claude
    /// API, for `anthropic`; [`LOCAL_SERVER`] for `local`;
    /// [`SGLANG_SERVER`] for `sglang`, which must be on this machine.
    pub base_url: String,
    /// Let a `local` provider's base URL name another machine. Off: the
    /// vault excerpts the agent reads stay on this one.
    pub allow_remote: bool,
    /// The model. For `sglang`, the one it loads: a Hugging Face repository
    /// (`Qwen/Qwen3-8B`) or a folder.
    pub model: String,
    /// `low` | `medium` | `high` | `xhigh` | `max`
    pub effort: String,
    /// Ask before `remember` writes working memory. File edits always ask.
    pub confirm_writes: bool,
    /// Output cap per response (streamed).
    pub max_tokens: u32,
    /// Model calls per question at most (each tool round trip is one).
    pub max_steps: u32,
    /// Rows a `graph_query` or `recall` tool call returns at most.
    pub query_rows: usize,
    /// Seconds a `graph_query` tool call may run.
    pub query_timeout_secs: u64,
}

impl Default for AgentConfig {
    fn default() -> Self {
        AgentConfig {
            provider: PROVIDER_AUTO.into(),
            base_url: String::new(),
            allow_remote: false,
            model: "claude-opus-5-5".into(),
            effort: "high".into(),
            confirm_writes: true,
            max_tokens: 64000,
            max_steps: 25,
            query_rows: 200,
            query_timeout_secs: 10,
        }
    }
}

/// `[agent] provider` that picks for the user: Claude Code when it is
/// signed in on this machine, else the Claude API.
pub const PROVIDER_AUTO: &str = "auto";
/// `[agent] provider` for the `claude` program (Claude Code) and its own
/// sign-in.
pub const PROVIDER_CLAUDE_CODE: &str = "claude-code";
/// `[agent] provider` for the Claude API.
pub const PROVIDER_ANTHROPIC: &str = "anthropic";
/// `[agent] provider` for a model server on this machine.
pub const PROVIDER_LOCAL: &str = "local";
/// `[agent] provider` for an SGLang server Monk runs.
pub const PROVIDER_SGLANG: &str = "sglang";
/// Where Monk starts SGLang when `[agent] base_url` is empty (its own default port).
pub const SGLANG_SERVER: &str = "http://127.0.0.1:30000";
/// The Claude API's base URL.
pub const ANTHROPIC_API: &str = "https://api.anthropic.com";
/// A local provider's base URL when none is set: LM Studio's server.
pub const LOCAL_SERVER: &str = "http://localhost:1234";

impl AgentConfig {
    /// The providers `[agent] provider` may name.
    pub const PROVIDERS: &[&str] = &[
        PROVIDER_AUTO,
        PROVIDER_CLAUDE_CODE,
        PROVIDER_ANTHROPIC,
        PROVIDER_LOCAL,
        PROVIDER_SGLANG,
    ];

    /// Claude Code runs the conversation, under its own sign-in.
    pub fn is_claude_code(&self) -> bool {
        self.provider == PROVIDER_CLAUDE_CODE
    }

    /// Claude Code if it is signed in, else the Claude API.
    pub fn is_auto(&self) -> bool {
        self.provider == PROVIDER_AUTO
    }

    /// The provider whose server and saved key a Messages API request
    /// uses: `auto` falls back to `anthropic`.
    pub fn api_provider(&self) -> &str {
        if self.is_auto() {
            PROVIDER_ANTHROPIC
        } else {
            &self.provider
        }
    }

    /// A model server rather than the Claude API: it gets the Messages
    /// API's common fields only, and never a Claude key.
    pub fn is_local(&self) -> bool {
        self.provider == PROVIDER_LOCAL || self.is_sglang()
    }

    /// An SGLang server that Monk starts and stops.
    pub fn is_sglang(&self) -> bool {
        self.provider == PROVIDER_SGLANG
    }

    /// The base URL requests go to. `env_base` is `ANTHROPIC_BASE_URL`,
    /// which only the `anthropic` provider reads. A `local` URL must be on
    /// this machine unless `allow_remote`.
    pub fn endpoint(&self, env_base: Option<&str>) -> Result<String, String> {
        if !Self::PROVIDERS.contains(&self.provider.as_str()) {
            return Err(format!(
                "[agent] provider {:?} is not one of {}",
                self.provider,
                Self::PROVIDERS.join(", ")
            ));
        }
        if self.is_claude_code() {
            return Err(
                "Claude Code runs on this machine under its own sign-in and has no server address; \
                 ask in the Monk app, or set [agent] provider = \"auto\" or \"anthropic\" for the CLI"
                    .into(),
            );
        }
        let set = self.base_url.trim();
        let url = if !set.is_empty() {
            set.to_owned()
        } else if self.is_sglang() {
            SGLANG_SERVER.to_owned()
        } else if self.is_local() {
            LOCAL_SERVER.to_owned()
        } else {
            env_base
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(ANTHROPIC_API)
                .to_owned()
        };
        let url = url.trim_end_matches('/').to_owned();
        let scheme_ok = url.starts_with("http://") || url.starts_with("https://");
        if !scheme_ok || crate::net::url_host(&url).is_none() {
            return Err(format!(
                "[agent] base_url {url:?} is not an http:// or https:// address"
            ));
        }
        if self.is_sglang() && !crate::net::is_loopback_url(&url) {
            return Err(format!(
                "Monk starts SGLang on this machine only; {url} is not on it"
            ));
        }
        if self.is_local() && !self.allow_remote && !crate::net::is_loopback_url(&url) {
            return Err(format!(
                "the model server at {url} is not on this machine; set [agent] allow_remote = true to send it your notes"
            ));
        }
        Ok(url)
    }
}

/// How Monk launches SGLang (`python -m sglang.launch_server`) for
/// `[agent] provider = "sglang"` (docs/adr/0022). The model is
/// `[agent] model`; the host and port come from `[agent] base_url`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SglangConfig {
    /// The Python that has SGLang installed: `python3`, or a virtual
    /// environment's `bin/python`.
    pub python: PathBuf,
    /// `--tool-call-parser`, without which tool calls come back as text.
    /// Empty: chosen from the model's name.
    pub tool_call_parser: String,
    /// `--reasoning-parser` (`qwen3`, `deepseek-r1`, ...). Empty: none.
    pub reasoning_parser: String,
    /// `--mem-fraction-static`, the GPU memory share for weights and cache.
    /// 0: SGLang's own choice.
    pub mem_fraction: f64,
    /// `--context-length`. 0: the model's.
    pub context_length: u32,
    /// `--tp-size`: GPUs to split the model over.
    pub tp_size: u32,
    /// More `launch_server` arguments, each as one list item.
    pub extra_args: Vec<String>,
    /// Start SGLang when the app opens the vault.
    pub autostart: bool,
}

impl Default for SglangConfig {
    fn default() -> Self {
        SglangConfig {
            python: PathBuf::from("python3"),
            tool_call_parser: String::new(),
            reasoning_parser: String::new(),
            mem_fraction: 0.0,
            context_length: 0,
            tp_size: 1,
            extra_args: Vec::new(),
            autostart: false,
        }
    }
}

/// Long multi-agent missions (docs/missions.md, docs/adr/0033).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MissionConfig {
    /// Sub-agents working at once.
    pub max_parallel: usize,
    /// The most tasks a plan may hold.
    pub max_tasks: usize,
    /// A new mission's token budget: input, output and cache writes
    /// (cache reads are not counted). `monk mission new --budget-tokens`
    /// sets one mission's.
    pub budget_tokens: u64,
    /// Characters of memory put in front of each sub-agent's task.
    pub context_chars: usize,
    /// Review and revision rounds per artifact, where the template asks
    /// for a review.
    pub max_revisions: u32,
    /// Model calls one task may take.
    pub max_steps: u32,
    /// The sub-agents' model; empty: `[agent] model`.
    pub model: String,
    /// Their effort when a role names none; empty: `[agent] effort`.
    pub effort: String,
}

impl Default for MissionConfig {
    fn default() -> Self {
        MissionConfig {
            max_parallel: 3,
            max_tasks: 200,
            budget_tokens: 2_000_000,
            context_chars: 60_000,
            max_revisions: 1,
            max_steps: 40,
            model: String::new(),
            effort: String::new(),
        }
    }
}

/// Embeddings for semantic search and link suggestions (docs/adr/0012).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmbedConfig {
    /// `potion-base-8M` (a local model, fetched once with `monk model
    /// fetch`), `hash` (lexical, no download) or `off`.
    pub model: String,
    /// Where the model files are; empty means the user cache
    /// (`$XDG_CACHE_HOME/monk/models/<model>`).
    pub model_dir: PathBuf,
    /// A chunk grows by paragraphs up to about this many characters.
    pub chunk_chars: usize,
    /// `monk suggest-links` proposes pairs scoring at least this (0..1,
    /// where 0.5 is unrelated).
    pub suggest_min_score: f64,
}

impl Default for EmbedConfig {
    fn default() -> Self {
        EmbedConfig {
            model: "potion-base-8M".into(),
            model_dir: PathBuf::new(),
            chunk_chars: 1200,
            suggest_min_score: 0.8,
        }
    }
}

/// The desktop app and quick capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    /// Where quick capture puts new notes, relative to the vault root.
    pub inbox: PathBuf,
    /// `note`: each capture is a new note in `inbox`. `daily`: captures are
    /// appended to today's daily note.
    pub capture: CaptureMode,
    /// Folder of daily notes (`YYYY-MM-DD.md`), relative to the vault root.
    pub daily_folder: PathBuf,
    /// Folder of templates offered by the `/` menu and new notes.
    pub templates: PathBuf,
    /// System-wide shortcut that brings the app forward with the cursor in
    /// quick capture (`Mod+Alt+Space`). Empty disables it. Read at start.
    pub capture_hotkey: String,
    /// An icon in the system tray (notification area) with quick capture,
    /// today's note and quit. Read at start.
    pub tray: bool,
    /// Vim keys (Normal, Insert and Visual modes) in whole-note source
    /// mode.
    pub vim: bool,
    /// Command id to key (`"pane.outline" = "Mod+Shift+L"`); an empty key
    /// unbinds the command.
    pub hotkeys: std::collections::BTreeMap<String, String>,
    /// CSS snippets turned on: names of `.monk/snippets/<name>.css`.
    pub snippets: Vec<String>,
}

/// Where quick capture puts what it captures (`[app] capture`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureMode {
    /// Each capture is a new note in `[app] inbox`.
    #[default]
    Note,
    /// Captures go into today's daily note.
    Daily,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            inbox: PathBuf::from("Inbox"),
            capture: CaptureMode::Note,
            daily_folder: PathBuf::from("Daily"),
            templates: PathBuf::from("Templates"),
            capture_hotkey: "CmdOrCtrl+Alt+Space".into(),
            tray: true,
            vim: false,
            hotkeys: Default::default(),
            snippets: Vec::new(),
        }
    }
}

impl Config {
    /// Path of the config file of the vault at `vault_root`.
    pub fn path_in(vault_root: &Path) -> PathBuf {
        vault_root.join(MONK_DIR).join(CONFIG_FILE)
    }

    /// Load the config of a vault; a missing file yields the defaults.
    pub fn load(vault_root: &Path) -> Result<Self, ConfigError> {
        let path = Self::path_in(vault_root);
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|source| ConfigError::Parse { path, source }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(source) => Err(ConfigError::Read { path, source }),
        }
    }

    /// Write the config to the vault, creating `.monk/` if needed.
    pub fn save(&self, vault_root: &Path) -> Result<(), ConfigError> {
        let path = Self::path_in(vault_root);
        let text = toml::to_string_pretty(self).expect("config always serializes");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|source| ConfigError::Write {
                path: path.clone(),
                source,
            })?;
        }
        fs::write(&path, text).map_err(|source| ConfigError::Write { path, source })
    }

    /// Absolute path of the Relate store for this vault.
    pub fn graph_path(&self, vault_root: &Path) -> PathBuf {
        vault_root.join(&self.graph.path)
    }

    /// The Neo4j dotenv file: the vault's `[neo4j] env_file` when it
    /// exists, else the one shared by every vault, `<data dir>/memory/neo4j.env`.
    pub fn neo4j_env_path(&self, vault_root: &Path) -> PathBuf {
        let own = vault_root.join(&self.neo4j.env_file);
        if own.is_file() {
            return own;
        }
        let shared = crate::paths::memory_dir().join("neo4j.env");
        if shared.is_file() { shared } else { own }
    }

    /// The long-term memory store's folder ([`MemoryConfig::store`]).
    pub fn memory_store_path(&self) -> PathBuf {
        self.memory_store_path_in(&crate::paths::memory_dir())
    }

    /// [`Config::memory_store_path`] with `memory_dir` as the memory folder.
    pub fn memory_store_path_in(&self, memory_dir: &Path) -> PathBuf {
        if self.memory.store.as_os_str().is_empty() {
            memory_dir.join("graph")
        } else {
            memory_dir.join(&self.memory.store)
        }
    }
}

/// Find the vault containing `start`: the nearest ancestor with a `.monk/`
/// directory.
pub fn find_vault_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(MONK_DIR).is_dir())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_endpoints() {
        let mut a = AgentConfig::default();
        assert_eq!(a.endpoint(None).unwrap(), ANTHROPIC_API);
        assert_eq!(
            a.endpoint(Some("http://proxy:8080/")).unwrap(),
            "http://proxy:8080"
        );
        a.provider = PROVIDER_LOCAL.into();
        // A local server ignores ANTHROPIC_BASE_URL.
        assert_eq!(a.endpoint(Some("http://proxy:8080")).unwrap(), LOCAL_SERVER);
        a.base_url = "http://127.0.0.1:11434/".into();
        assert_eq!(a.endpoint(None).unwrap(), "http://127.0.0.1:11434");
        a.base_url = "http://192.168.1.9:1234".into();
        let e = a.endpoint(None).unwrap_err();
        assert!(e.contains("allow_remote"), "{e}");
        a.allow_remote = true;
        assert!(a.endpoint(None).is_ok());
        a.base_url = "localhost:1234".into();
        assert!(a.endpoint(None).is_err());
        a.provider = "openai".into();
        assert!(a.endpoint(None).is_err());
        // SGLang: its own default port, on this machine only, whatever
        // allow_remote says.
        let mut g = AgentConfig {
            provider: PROVIDER_SGLANG.into(),
            ..AgentConfig::default()
        };
        assert!(g.is_local() && g.is_sglang());
        assert_eq!(
            g.endpoint(Some("http://proxy:8080")).unwrap(),
            SGLANG_SERVER
        );
        g.base_url = "http://localhost:30001".into();
        assert!(g.endpoint(None).is_ok());
        g.base_url = "http://10.0.0.5:30000".into();
        g.allow_remote = true;
        assert!(g.endpoint(None).unwrap_err().contains("this machine only"));
    }

    #[test]
    fn auto_is_the_default_and_claude_code_has_no_server() {
        let a = AgentConfig::default();
        assert!(a.is_auto() && !a.is_local() && !a.is_claude_code());
        assert_eq!(a.api_provider(), PROVIDER_ANTHROPIC);
        // Without Claude Code, `auto` is the Claude API.
        assert_eq!(a.endpoint(None).unwrap(), ANTHROPIC_API);
        let c = AgentConfig {
            provider: PROVIDER_CLAUDE_CODE.into(),
            ..AgentConfig::default()
        };
        assert!(c.is_claude_code() && !c.is_local());
        assert_eq!(c.api_provider(), PROVIDER_CLAUDE_CODE);
        assert!(c.endpoint(None).unwrap_err().contains("own sign-in"));
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), Config::default());
    }

    #[test]
    fn memory_store_path() {
        let mut cfg = Config::default();
        let mem = Path::new("/data/monk/memory");
        assert_eq!(cfg.memory_store_path_in(mem), mem.join("graph"));
        cfg.memory.store = "lab".into();
        assert_eq!(cfg.memory_store_path_in(mem), mem.join("lab"));
        cfg.memory.store = "/srv/memory".into();
        assert_eq!(cfg.memory_store_path_in(mem), Path::new("/srv/memory"));
        assert!(
            Config::default().memory.allow_remote,
            "TLS backups may be remote"
        );
    }

    #[test]
    fn round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.neo4j.enabled = true;
        cfg.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), cfg);
        assert_eq!(
            find_vault_root(&dir.path().join("a/b")),
            Some(dir.path().to_path_buf())
        );
    }

    #[test]
    fn rejects_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(MONK_DIR)).unwrap();
        fs::write(Config::path_in(dir.path()), "[graph]\nnope = 1\n").unwrap();
        assert!(matches!(
            Config::load(dir.path()),
            Err(ConfigError::Parse { .. })
        ));
    }
}
