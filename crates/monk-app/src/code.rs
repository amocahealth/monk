//! The code editor's settings, for every vault and project: language
//! servers on or off, and per language the server to run and its
//! settings. Kept in `code.toml` in the user's Monk config folder
//! (`recent::config_dir`), next to `appearance.toml`. A missing or
//! unreadable file is the defaults: servers on, each found on `PATH`.
//!
//! ```toml
//! [servers.rust]
//! command = "/opt/rust-analyzer/bin/rust-analyzer"
//!
//! [servers.rust.settings.rust-analyzer]
//! check.command = "clippy"
//!
//! [servers.python]
//! disabled = true
//! ```

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::AppError;

/// The file in the config folder.
pub const FILE: &str = "code.toml";

/// The code settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeSettings {
    /// Language servers start at all (in trusted folders).
    pub servers_enabled: bool,
    /// Per language id (`rust`, `python`): the server to use.
    pub servers: BTreeMap<String, ServerSetting>,
}

impl Default for CodeSettings {
    fn default() -> CodeSettings {
        CodeSettings {
            servers_enabled: true,
            servers: BTreeMap::new(),
        }
    }
}

/// The server for one language.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSetting {
    /// No server for this language.
    pub disabled: bool,
    /// The program to run instead of the one found on `PATH`: a name on
    /// `PATH` or a path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Its arguments (with `command`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Its settings by section, as in VS Code's `settings.json`.
    #[serde(skip_serializing_if = "toml::Table::is_empty")]
    pub settings: toml::Table,
}

impl ServerSetting {
    /// The settings as JSON, for the server.
    pub fn settings_json(&self) -> serde_json::Value {
        serde_json::to_value(&self.settings).unwrap_or(serde_json::Value::Null)
    }
}

impl CodeSettings {
    /// The settings in config folder `dir`.
    pub fn load(dir: &Path) -> CodeSettings {
        fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Write them to config folder `dir`, atomically.
    pub fn save(&self, dir: &Path) -> Result<(), AppError> {
        let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", dir.display()));
        fs::create_dir_all(dir).map_err(io)?;
        let text = toml::to_string_pretty(self).map_err(|e| AppError::Invalid(e.to_string()))?;
        let path = dir.join(FILE);
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(io)?;
        fs::rename(&tmp, &path).map_err(io)
    }

    /// The setting for `language` (the default if there is none).
    pub fn server(&self, language: &str) -> ServerSetting {
        self.servers.get(language).cloned().unwrap_or_default()
    }
}

/// A language with a server Monk knows, for the settings page.
#[derive(Debug, Clone, PartialEq)]
pub struct LanguageRow {
    /// The language id (`rust`).
    pub language: &'static str,
    /// The servers Monk would look for, by name.
    pub servers: Vec<&'static str>,
    /// The program that would run: the setting's command, else the first
    /// known server found on `PATH`.
    pub program: Option<PathBuf>,
    /// The setting.
    pub setting: ServerSetting,
}

/// Every language with a known server, in the order of
/// `monk_lsp::servers::KNOWN`, and what would run for it with `path` as
/// `PATH`.
pub fn rows(settings: &CodeSettings, path: Option<&OsString>) -> Vec<LanguageRow> {
    use monk_lsp::servers::{KNOWN, find_program, for_language};
    let mut out: Vec<LanguageRow> = Vec::new();
    for k in KNOWN {
        for &language in k.languages {
            if out.iter().any(|r| r.language == language) {
                continue;
            }
            let setting = settings.server(language);
            let program = match &setting.command {
                Some(cmd) => find_program(cmd, path),
                None => for_language(language).find_map(|k| find_program(k.program, path)),
            };
            out.push(LanguageRow {
                language,
                servers: for_language(language).map(|k| k.name).collect(),
                program,
                setting,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(CodeSettings::load(dir.path()), CodeSettings::default());
        fs::write(
            dir.path().join(FILE),
            "[servers.rust]\ncommand = \"ra\"\n[servers.rust.settings.rust-analyzer]\ncheck.command = \"clippy\"\n[servers.python]\ndisabled = true\n",
        )
        .unwrap();
        let s = CodeSettings::load(dir.path());
        assert!(s.servers_enabled);
        assert_eq!(s.server("rust").command.as_deref(), Some("ra"));
        assert_eq!(
            s.server("rust").settings_json(),
            serde_json::json!({ "rust-analyzer": { "check": { "command": "clippy" } } })
        );
        assert!(s.server("python").disabled);
        assert_eq!(s.server("go"), ServerSetting::default());
        s.save(dir.path()).unwrap();
        assert_eq!(CodeSettings::load(dir.path()), s);
    }

    #[test]
    fn rows_say_what_would_run_for_each_language() {
        let bin = tempfile::tempdir().unwrap();
        let path = OsString::from(bin.path());
        let mut s = CodeSettings::default();
        let rows = rows(&s, Some(&path));
        let rust = rows.iter().find(|r| r.language == "rust").unwrap();
        assert_eq!(rust.servers, ["rust-analyzer"]);
        assert_eq!(rust.program, None, "nothing on this PATH");
        assert_eq!(rows.iter().filter(|r| r.language == "python").count(), 1);
        let ra = bin.path().join("my-ra");
        fs::write(&ra, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&ra, fs::Permissions::from_mode(0o755)).unwrap();
        }
        s.servers.insert(
            "rust".into(),
            ServerSetting {
                command: Some("my-ra".into()),
                ..ServerSetting::default()
            },
        );
        let rows = super::rows(&s, Some(&path));
        assert_eq!(rows[0].program.as_deref(), Some(ra.as_path()));
    }
}
