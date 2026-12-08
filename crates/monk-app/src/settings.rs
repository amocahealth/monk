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

/// A key the settings view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    /// Dotted: `history.save_interval_secs`.
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// The values it may take, when the set is fixed.
    pub choices: &'static [&'static str],
}

const fn s(key: &'static str, label: &'static str, help: &'static str) -> Setting {
    Setting {
        key,
        label,
        help,
        choices: &[],
    }
}

pub const SETTINGS: &[Setting] = &[
    s(
        "vault.attachments_folder",
        "Attachments folder",
        "Where pasted files go: / for the vault root, ./ for the note's folder.",
    ),
    s(
        "app.inbox",
        "Inbox folder",
        "Where quick capture puts new notes.",
    ),
    Setting {
        choices: &["note", "daily"],
        ..s(
            "app.capture",
            "Capture into",
            "A new note in the inbox, or today's daily note.",
        )
    },
    s(
        "app.daily_folder",
        "Daily notes folder",
        "Where daily notes live.",
    ),
    s(
        "periodic.daily_format",
        "Daily note name",
        "A date format such as %Y-%m-%d.",
    ),
    s(
        "app.vim",
        "Vim keys",
        "Normal, Insert and Visual modes in source mode (Ctrl+E).",
    ),
    s(
        "app.templates",
        "Templates folder",
        "Notes here are templates, not content.",
    ),
    s(
        "history.save_interval_secs",
        "History interval (s)",
        "At most one saved version of a note per this many seconds.",
    ),
    s(
        "history.keep_days",
        "Keep history (days)",
        "Older versions are pruned.",
    ),
    s(
        "graph.relate_bin",
        "Relate program",
        "The relate executable: a name on PATH or a full path.",
    ),
    s(
        "graph.serve",
        "Keep the graph open",
        "Serve the graph while the app runs, so monk commands write through it.",
    ),
    Setting {
        choices: &["potion-base-8M", "hash", "off"],
        ..s(
            "embed.model",
            "Embedding model",
            "Semantic search: the local model (monk model fetch), a hashed fallback, or off.",
        )
    },
    s(
        "embed.suggest_min_score",
        "Link suggestion score",
        "Suggest links between notes this alike (0 to 1).",
    ),
    s("agent.model", "Claude model", "The model the agent uses."),
    Setting {
        choices: &["low", "medium", "high", "xhigh", "max"],
        ..s("agent.effort", "Agent effort", "How hard the agent thinks.")
    },
    s(
        "agent.confirm_writes",
        "Confirm memory writes",
        "Ask before the agent remembers something. File edits always ask.",
    ),
    s(
        "git.enabled",
        "Git commits",
        "Commit the vault with git (it must be a repository).",
    ),
    s(
        "git.auto_commit_minutes",
        "Auto-commit (minutes)",
        "Commit changes this often; 0 turns it off.",
    ),
    s(
        "tasks.done_date",
        "Date finished tasks",
        "Add a done date when a task is ticked.",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Bool,
    Integer,
    Float,
}

/// A setting and its current value (the default when the file has none).
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub setting: Setting,
    pub kind: Kind,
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
    pub old: String,
    pub new: String,
    /// BLAKE3 of `old`: the file must still hold it when the change is applied.
    pub base_hash: String,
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
    let _: Config = toml::from_str(&new).map_err(|e| AppError::Invalid(e.to_string()))?;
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
            ("nope.key", "1"),
        ] {
            assert!(preview(dir.path(), &[edit(k, v)]).is_err(), "{k}={v}");
        }
    }
}
