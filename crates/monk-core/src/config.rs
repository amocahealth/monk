use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::MONK_DIR;

/// File name of the per-vault config, inside [`MONK_DIR`].
pub const CONFIG_FILE: &str = "config.toml";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid config {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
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
    pub graph: GraphConfig,
    pub neo4j: Neo4jConfig,
    pub memory: MemoryConfig,
    pub agent: AgentConfig,
    pub embed: EmbedConfig,
    pub app: AppConfig,
    pub history: HistoryConfig,
    pub git: GitConfig,
    pub publish: PublishConfig,
    pub vault: VaultConfig,
    pub periodic: PeriodicConfig,
    pub tasks: TasksConfig,
    pub zettel: ZettelConfig,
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
    pub daily_format: String,
    /// Folder of weekly notes; empty: the daily folder.
    pub weekly_folder: PathBuf,
    pub weekly_format: String,
    /// Folder of monthly notes; empty: the daily folder.
    pub monthly_folder: PathBuf,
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

/// Long-term memory in Neo4j (`monk promote`, `monk recall`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryConfig {
    /// This vault's name in long-term memory; empty uses the vault
    /// folder's name. Promoted notes are keyed `<vault>:<note id>`.
    pub vault: String,
    /// Let Monk talk to a Neo4j that is not on this machine.
    pub allow_remote: bool,
    /// Promote note bodies too. Off: titles, tags, properties and links only.
    pub bodies: bool,
    /// `monk recall` returns at most this many rows.
    pub row_limit: usize,
    /// Seconds a recall query may run.
    pub timeout_secs: u64,
    /// Named promotion scopes (`monk promote evergreen`).
    pub scopes: std::collections::BTreeMap<String, ScopeConfig>,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        MemoryConfig {
            vault: String::new(),
            allow_remote: false,
            bodies: false,
            row_limit: 1000,
            timeout_secs: 30,
            scopes: std::collections::BTreeMap::new(),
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

/// Neo4j long-term memory. Credentials never live in this file: `env_file`
/// points at a dotenv file with `NEO4J_URI`, `NEO4J_USERNAME`,
/// `NEO4J_PASSWORD` and optionally `NEO4J_DATABASE`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Neo4jConfig {
    pub enabled: bool,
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

/// The Claude-powered agent (planned, see PLAN.md phase 3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentConfig {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureMode {
    #[default]
    Note,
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

    pub fn neo4j_env_path(&self, vault_root: &Path) -> PathBuf {
        vault_root.join(&self.neo4j.env_file)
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
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), Config::default());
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
