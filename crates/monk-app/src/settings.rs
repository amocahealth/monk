//! The settings view: the keys of `.monk/config.toml` the app lets you
//! change. A change is shown as a diff of the file first; it is written
//! only if the file is still the one the diff was made from, atomically,
//! with its comments and layout kept.

use std::fs;
use std::path::Path;

use monk_core::Config;
use monk_vault::diff::{Hunk, line_diff};
use toml_edit::{DocumentMut, Item, Value, value};

use crate::AppError;

/// A page of the settings view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// Attachments, the inbox, quick capture and daily notes.
    General,
    /// Vim keys, templates, tasks and history.
    Editor,
    /// The harness graph: the `relate` program and its server.
    Graph,
    /// The agent: which model server, which model, its limits.
    Ai,
    /// The embedding model and link suggestions.
    Embeddings,
    /// Built-in git.
    Git,
    /// Long-term memory: what it holds, its backups and their schedule.
    Memory,
    /// CSS snippets; no config keys of its own.
    Appearance,
    /// The code editor's language servers and trusted folders
    /// (`code.toml`, `trust.toml`); no vault keys.
    Code,
    /// Who makes Monk, this version and its licence; read-only.
    About,
}

impl Section {
    /// In the order the view lists them.
    pub const ALL: &[Section] = &[
        Section::General,
        Section::Editor,
        Section::Graph,
        Section::Ai,
        Section::Embeddings,
        Section::Git,
        Section::Memory,
        Section::Appearance,
        Section::Code,
        Section::About,
    ];

    /// Whether the page is there in a project, which has no
    /// `.monk/config.toml` (docs/adr/0026): only the app-wide pages are.
    pub fn in_project(self) -> bool {
        matches!(self, Section::Appearance | Section::Code | Section::About)
    }

    /// Whether the page is the same for every vault (saved in the user's
    /// config folder and applied at once, without a review).
    pub fn app_wide(self) -> bool {
        matches!(self, Section::Appearance | Section::Code)
    }

    /// The page's name in the view.
    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Editor => "Editor",
            Section::Graph => "Graph",
            Section::Ai => "AI",
            Section::Embeddings => "Embeddings",
            Section::Git => "Git",
            Section::Memory => "Memory",
            Section::Appearance => "Appearance",
            Section::Code => "Code",
            Section::About => "About",
        }
    }
}

/// The About page's rows, label then value (docs/adr/0024).
#[must_use]
pub fn about() -> Vec<(&'static str, String)> {
    use monk_core::brand;
    vec![
        ("Product", brand::PRODUCT.to_owned()),
        ("Version", brand::VERSION.to_owned()),
        ("Made by", brand::COMPANY.to_owned()),
        ("Copyright", brand::COPYRIGHT.to_owned()),
        ("Licence", brand::LICENSE.to_owned()),
        ("Id", brand::BUNDLE_ID.to_owned()),
        ("Source", brand::HOMEPAGE.to_owned()),
    ]
}

/// A key the settings view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    /// Dotted: `history.save_interval_secs`.
    pub key: &'static str,
    /// What the view calls it.
    pub label: &'static str,
    /// One sentence on what it does.
    pub help: &'static str,
    /// The values it may take, when the set is fixed.
    pub choices: &'static [&'static str],
    /// The page it is on.
    pub section: Section,
}

const fn s(
    section: Section,
    key: &'static str,
    label: &'static str,
    help: &'static str,
) -> Setting {
    Setting {
        key,
        label,
        help,
        choices: &[],
        section,
    }
}

use Section::{Ai, Editor, Embeddings, General, Git, Graph, Memory};

/// Every key the settings view shows, in page order.
pub const SETTINGS: &[Setting] = &[
    s(
        General,
        "vault.attachments_folder",
        "Attachments folder",
        "Where pasted files go: / for the vault root, ./ for the note's folder.",
    ),
    s(
        General,
        "app.inbox",
        "Inbox folder",
        "Where quick capture puts new notes.",
    ),
    Setting {
        choices: &["note", "daily"],
        ..s(
            General,
            "app.capture",
            "Capture into",
            "A new note in the inbox, or today's daily note.",
        )
    },
    s(
        General,
        "app.daily_folder",
        "Daily notes folder",
        "Where daily notes live.",
    ),
    s(
        General,
        "periodic.daily_format",
        "Daily note name",
        "A date format such as %Y-%m-%d.",
    ),
    s(
        Editor,
        "app.vim",
        "Vim keys",
        "Normal, Insert and Visual modes in source mode (Ctrl+E).",
    ),
    s(
        Editor,
        "app.templates",
        "Templates folder",
        "Notes here are templates, not content.",
    ),
    s(
        Editor,
        "tasks.done_date",
        "Date finished tasks",
        "Add a done date when a task is ticked.",
    ),
    s(
        Editor,
        "history.save_interval_secs",
        "History interval (s)",
        "At most one saved version of a note per this many seconds.",
    ),
    s(
        Editor,
        "history.keep_days",
        "Keep history (days)",
        "Older versions are pruned.",
    ),
    s(
        Graph,
        "graph.relate_bin",
        "Relate program",
        "The relate executable: a name on PATH or a full path.",
    ),
    s(
        Graph,
        "graph.serve",
        "Keep the graph open",
        "Serve the graph while the app runs, so monk commands write through it.",
    ),
    Setting {
        choices: &["auto", "claude-code", "anthropic", "local", "sglang"],
        ..s(
            Ai,
            "agent.provider",
            "Model server",
            "auto: Claude Code if it is signed in on this machine, else the Claude API. claude-code: Claude Code and its own sign-in, such as a Claude subscription. anthropic: the Claude API. local: LM Studio or Ollama on this machine. sglang: SGLang, started by Monk.",
        )
    },
    s(
        Ai,
        "agent.base_url",
        "Server address",
        "Empty for the default: the Claude API, http://localhost:1234 for a local server, http://127.0.0.1:30000 for SGLang.",
    ),
    s(
        Ai,
        "agent.model",
        "Model",
        "The model the agent uses. For SGLang, the one it loads: a Hugging Face repository such as Qwen/Qwen3-8B, or a folder.",
    ),
    s(
        Ai,
        "sglang.python",
        "Python with SGLang",
        "python3, or the bin/python of the environment SGLang is installed in.",
    ),
    s(
        Ai,
        "sglang.tool_call_parser",
        "Tool-call parser",
        "Empty: chosen from the model's name (qwen, llama3, mistral, deepseekv3, gpt-oss, glm, kimi_k2). Without one the agent cannot use its tools.",
    ),
    s(
        Ai,
        "sglang.reasoning_parser",
        "Reasoning parser",
        "For thinking models, such as qwen3 or deepseek-r1. Empty: none.",
    ),
    s(
        Ai,
        "sglang.mem_fraction",
        "GPU memory share",
        "Of the GPU's memory, for the model and its cache (0 to 1). 0: SGLang decides.",
    ),
    s(
        Ai,
        "sglang.context_length",
        "Context length",
        "In tokens. 0: the model's own.",
    ),
    s(
        Ai,
        "sglang.tp_size",
        "GPUs",
        "Split the model over this many GPUs (tensor parallel).",
    ),
    s(
        Ai,
        "sglang.autostart",
        "Start with the app",
        "Start SGLang when this vault opens.",
    ),
    Setting {
        choices: &["low", "medium", "high", "xhigh", "max"],
        ..s(
            Ai,
            "agent.effort",
            "Effort",
            "How hard Claude thinks. Local servers ignore it.",
        )
    },
    s(
        Ai,
        "agent.max_tokens",
        "Answer length (tokens)",
        "The most one reply may hold. Local models often need less, such as 8192.",
    ),
    s(
        Ai,
        "agent.max_steps",
        "Steps per question",
        "Model calls per question at most, tool round trips included.",
    ),
    s(
        Ai,
        "agent.confirm_writes",
        "Confirm memory writes",
        "Ask before the agent remembers something. File edits always ask.",
    ),
    s(
        Ai,
        "agent.query_rows",
        "Graph query rows",
        "Rows a graph query by the agent returns at most.",
    ),
    s(
        Ai,
        "agent.query_timeout_secs",
        "Graph query timeout (s)",
        "A graph query by the agent gives up after this long.",
    ),
    s(
        Ai,
        "agent.allow_remote",
        "Allow a remote server",
        "Let a local server's address name another machine. Your notes' excerpts go there.",
    ),
    Setting {
        choices: &["potion-base-8M", "hash", "off"],
        ..s(
            Embeddings,
            "embed.model",
            "Embedding model",
            "Semantic search: the local model (downloaded once), a hashed fallback, or off.",
        )
    },
    s(
        Embeddings,
        "embed.suggest_min_score",
        "Link suggestion score",
        "Suggest links between notes this alike (0 to 1).",
    ),
    s(
        Git,
        "git.enabled",
        "Git commits",
        "Commit the vault with git (it must be a repository).",
    ),
    s(
        Git,
        "git.auto_commit_minutes",
        "Auto-commit (minutes)",
        "Commit changes this often; 0 turns it off.",
    ),
    s(
        Memory,
        "memory.vault",
        "Name in memory",
        "This vault's name in long-term memory. Empty: the folder's name.",
    ),
    s(
        Memory,
        "memory.bodies",
        "Promote bodies",
        "Promote note bodies too. Off: titles, tags, properties and links only.",
    ),
    s(
        Memory,
        "memory.backup_every_hours",
        "Back up every (hours)",
        "While Monk runs: to Neo4j if a backup is set up, else a snapshot. 0 turns it off.",
    ),
    s(
        Memory,
        "memory.keep_snapshots",
        "Snapshots kept",
        "Older snapshots are removed after each new one. 0 keeps them all.",
    ),
    s(
        Memory,
        "memory.allow_remote",
        "Back up to another machine",
        "Let the Neo4j backup be on another machine, over TLS only.",
    ),
];

/// The settings on page `section`, in order.
pub fn in_section(section: Section) -> impl Iterator<Item = &'static Setting> {
    SETTINGS.iter().filter(move |s| s.section == section)
}

/// The kind of value a setting holds, from its TOML type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A string.
    Text,
    /// `true` or `false`.
    Bool,
    /// A whole number.
    Integer,
    /// A decimal number.
    Float,
}

/// A setting and its current value (the default when the file has none).
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The key and how to show it.
    pub setting: Setting,
    /// Its value's kind.
    pub kind: Kind,
    /// Its value, as text.
    pub value: String,
}

/// The settings with their values now.
pub fn fields(root: &Path) -> Result<Vec<Field>, AppError> {
    let cfg = Config::load(root)?;
    let all = toml::Value::try_from(&cfg).map_err(|e| AppError::Invalid(e.to_string()))?;
    Ok(SETTINGS
        .iter()
        .filter_map(|s| {
            let v = s.key.split('.').try_fold(&all, |v, part| v.get(part))?;
            let (kind, value) = match v {
                toml::Value::Boolean(b) => (Kind::Bool, b.to_string()),
                toml::Value::Integer(i) => (Kind::Integer, i.to_string()),
                toml::Value::Float(f) => (Kind::Float, f.to_string()),
                toml::Value::String(t) => (Kind::Text, t.clone()),
                _ => return None,
            };
            Some(Field {
                setting: *s,
                kind,
                value,
            })
        })
        .collect())
}

/// `.monk/config.toml` before and after a change, and the diff to show.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigChange {
    /// The file now.
    pub old: String,
    /// The file with the change made.
    pub new: String,
    /// BLAKE3 of `old`: the file must still hold it when the change is applied.
    pub base_hash: String,
    /// The diff from `old` to `new`.
    pub hunks: Vec<Hunk>,
}

/// The file with `edits` (key, value as typed) made. Values are checked
/// against the key's type and choices, and the result must still load.
pub fn preview(root: &Path, edits: &[(String, String)]) -> Result<ConfigChange, AppError> {
    let path = Config::path_in(root);
    let old = fs::read_to_string(&path).unwrap_or_default();
    let mut doc: DocumentMut = old
        .parse()
        .map_err(|e| AppError::Invalid(format!("{}: {e}", path.display())))?;
    let now = fields(root)?;
    for (key, raw) in edits {
        let field = now
            .iter()
            .find(|f| f.setting.key == key)
            .ok_or_else(|| AppError::Invalid(format!("{key} is not a setting")))?;
        if field.value == *raw {
            continue;
        }
        let bad = |what: &str| AppError::Invalid(format!("{}: {what}", field.setting.label));
        let raw = raw.trim();
        let choices = field.setting.choices;
        if !choices.is_empty() && !choices.contains(&raw) {
            return Err(bad(&format!("one of {}", choices.join(", "))));
        }
        let v: Value = match field.kind {
            Kind::Text => raw.into(),
            Kind::Bool => raw
                .parse::<bool>()
                .map_err(|_| bad("true or false"))?
                .into(),
            Kind::Integer => raw
                .parse::<i64>()
                .ok()
                .filter(|n| *n >= 0)
                .ok_or_else(|| bad("a whole number"))?
                .into(),
            Kind::Float => raw.parse::<f64>().map_err(|_| bad("a number"))?.into(),
        };
        let (table, leaf) = key.split_once('.').unwrap_or(("", key));
        let t = doc
            .entry(table)
            .or_insert_with(toml_edit::table)
            .as_table_like_mut()
            .ok_or_else(|| bad("its section is not a table"))?;
        match t.get_mut(leaf) {
            // Keep the comment after the value.
            Some(Item::Value(old)) => {
                let decor = old.decor().clone();
                *old = v;
                *old.decor_mut() = decor;
            }
            _ => {
                t.insert(leaf, value(v));
            }
        }
    }
    let new = doc.to_string();
    let cfg: Config = toml::from_str(&new).map_err(|e| AppError::Invalid(e.to_string()))?;
    if edits.iter().any(|(k, _)| k.starts_with("agent.")) && !cfg.agent.is_claude_code() {
        // The server must be one the agent may use; ANTHROPIC_BASE_URL is
        // not a setting, so it is left out of the check. Claude Code has none.
        cfg.agent.endpoint(None).map_err(AppError::Invalid)?;
    }
    if !(0.0..1.0).contains(&cfg.sglang.mem_fraction) {
        return Err(AppError::Invalid(
            "GPU memory share: a number from 0 to below 1".into(),
        ));
    }
    if cfg.sglang.tp_size == 0 {
        return Err(AppError::Invalid("GPUs: at least 1".into()));
    }
    Ok(ConfigChange {
        hunks: line_diff(&old, &new),
        base_hash: hash(&old),
        old,
        new,
    })
}

/// The file with list setting `key` (`app.snippets`) set to `items`. Not
/// one of [`SETTINGS`]: lists are changed by their own controls.
pub fn preview_list(root: &Path, key: &str, items: &[String]) -> Result<ConfigChange, AppError> {
    let path = Config::path_in(root);
    let old = fs::read_to_string(&path).unwrap_or_default();
    let mut doc: DocumentMut = old
        .parse()
        .map_err(|e| AppError::Invalid(format!("{}: {e}", path.display())))?;
    let (table, leaf) = key.split_once('.').unwrap_or(("", key));
    let t = doc
        .entry(table)
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .ok_or_else(|| AppError::Invalid(format!("[{table}] is not a table")))?;
    let list: toml_edit::Array = items.iter().map(String::as_str).collect();
    match t.get_mut(leaf) {
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            *old = Value::Array(list);
            *old.decor_mut() = decor;
        }
        _ => {
            t.insert(leaf, value(list));
        }
    }
    let new = doc.to_string();
    let _: Config = toml::from_str(&new).map_err(|e| AppError::Invalid(e.to_string()))?;
    Ok(ConfigChange {
        hunks: line_diff(&old, &new),
        base_hash: hash(&old),
        old,
        new,
    })
}

/// Write a previewed change, unless the file changed since.
pub fn apply(root: &Path, change: &ConfigChange) -> Result<(), AppError> {
    let path = Config::path_in(root);
    let now = fs::read_to_string(&path).unwrap_or_default();
    if hash(&now) != change.base_hash {
        return Err(AppError::Invalid(
            "the settings file changed since; review the change again".into(),
        ));
    }
    let tmp = path.with_extension("toml.tmp");
    let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", path.display()));
    fs::write(&tmp, &change.new).map_err(io)?;
    fs::rename(&tmp, &path).map_err(io)
}

fn hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_core::MONK_DIR;

    fn vault(config: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(MONK_DIR)).unwrap();
        fs::write(Config::path_in(dir.path()), config).unwrap();
        dir
    }

    fn edit(k: &str, v: &str) -> (String, String) {
        (k.to_owned(), v.to_owned())
    }

    #[test]
    fn every_setting_is_a_config_key() {
        let dir = vault("");
        let f = fields(dir.path()).unwrap();
        assert_eq!(
            f.len(),
            SETTINGS.len(),
            "a key in SETTINGS is not in Config"
        );
        let get = |k: &str| f.iter().find(|x| x.setting.key == k).unwrap();
        assert_eq!(get("graph.serve").kind, Kind::Bool);
        assert_eq!(get("graph.serve").value, "true");
        assert_eq!(get("history.save_interval_secs").kind, Kind::Integer);
        assert_eq!(get("embed.suggest_min_score").kind, Kind::Float);
        assert_eq!(get("agent.effort").value, "high");
        assert_eq!(get("agent.provider").value, "auto");
        assert_eq!(get("agent.allow_remote").kind, Kind::Bool);
        // Every section but Appearance, Code and About has keys; every
        // key has a section.
        for sec in Section::ALL {
            assert_eq!(
                in_section(*sec).count() == 0,
                matches!(sec, Section::Appearance | Section::Code | Section::About),
                "{sec:?}"
            );
        }
    }

    #[test]
    fn about_names_monk_and_amoca() {
        let rows = about();
        let get = |k: &str| rows.iter().find(|r| r.0 == k).map(|r| r.1.as_str());
        assert_eq!(get("Product"), Some("Monk"));
        assert_eq!(get("Made by"), Some("AMOCA Inc."));
        assert_eq!(get("Version"), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(get("Id"), Some("com.amoca.monk"));
    }

    #[test]
    fn a_local_server_must_be_on_this_machine() {
        let dir = vault("");
        let root = dir.path();
        let c = preview(
            root,
            &[
                edit("agent.provider", "local"),
                edit("agent.base_url", "http://127.0.0.1:11434"),
                edit("agent.model", "qwen3:8b"),
            ],
        )
        .unwrap();
        assert!(c.new.contains("provider = \"local\""), "{}", c.new);
        let far = [
            edit("agent.provider", "local"),
            edit("agent.base_url", "http://192.168.1.4:1234"),
        ];
        let e = preview(root, &far).unwrap_err().to_string();
        assert!(e.contains("allow_remote"), "{e}");
        let mut allowed = far.to_vec();
        allowed.push(edit("agent.allow_remote", "true"));
        assert!(preview(root, &allowed).is_ok());
        assert!(preview(root, &[edit("agent.base_url", "localhost:1234")]).is_err());
        assert!(preview(root, &[edit("agent.provider", "openai")]).is_err());
        assert!(preview(root, &[edit("agent.provider", "claude-code")]).is_ok());
    }

    #[test]
    fn changes_keep_comments_and_need_review() {
        let text = "# my vault\n[graph]\nserve = true # keep open\n\n[agent]\neffort = \"high\"\n";
        let dir = vault(text);
        let root = dir.path();
        let c = preview(
            root,
            &[
                edit("graph.serve", "false"),
                edit("agent.effort", "max"),
                edit("history.keep_days", "45"),
            ],
        )
        .unwrap();
        assert!(c.new.starts_with("# my vault\n"));
        assert!(c.new.contains("serve = false # keep open"), "{}", c.new);
        assert!(c.new.contains("effort = \"max\""));
        assert!(c.new.contains("[history]\nkeep_days = 45"), "{}", c.new);
        assert!(!c.hunks.is_empty());
        // Nothing is written by a preview.
        assert_eq!(fs::read_to_string(Config::path_in(root)).unwrap(), text);
        apply(root, &c).unwrap();
        let cfg = Config::load(root).unwrap();
        assert!(!cfg.graph.serve);
        assert_eq!(cfg.history.keep_days, 45);
        // A second apply of the same change finds the file changed.
        assert!(apply(root, &c).is_err());
        // An unchanged value makes no change.
        let same = preview(root, &[edit("graph.serve", "false")]).unwrap();
        assert!(same.hunks.is_empty());
    }

    #[test]
    fn bad_values_are_refused() {
        let dir = vault("");
        for (k, v) in [
            ("graph.serve", "yes"),
            ("agent.effort", "huge"),
            ("history.keep_days", "-3"),
            ("history.keep_days", "ten"),
            ("embed.suggest_min_score", "high"),
            ("agent.max_tokens", "lots"),
            ("sglang.mem_fraction", "1.5"),
            ("sglang.tp_size", "0"),
            ("agent.provider", "vllm"),
            ("nope.key", "1"),
        ] {
            assert!(preview(dir.path(), &[edit(k, v)]).is_err(), "{k}={v}");
        }
    }
}
