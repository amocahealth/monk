//! The AI settings page, without a GUI: which server the agent talks to
//! and where its credentials come from (or Claude Code and its own
//! sign-in, docs/adr/0028), a connection test that lists the server's
//! models, API keys kept in the system keychain, and the local embedding
//! model's download (docs/adr/0021).
//!
//! Everything that may wait (the keychain, `ant`, `claude`, the network)
//! is meant to run off the UI thread.

use std::fs;
use std::path::{Path, PathBuf};

use monk_agent::claude_code;
use monk_agent::{AgentError, Client, Credentials, keychain};
pub use monk_agent::{ModelInfo, Source};
use monk_core::{AgentConfig, Config, EmbedConfig};

use crate::{AppError, settings};

/// The config as `.monk/config.toml` would hold it with `edits` (key,
/// value as typed) made: what a connection test or a download should use
/// before anything is saved. Refused like [`settings::preview`] refuses it.
pub fn draft(root: &Path, edits: &[(String, String)]) -> Result<Config, AppError> {
    let change = settings::preview(root, edits)?;
    toml::from_str(&change.new).map_err(|e| AppError::Invalid(e.to_string()))
}

/// What the page says about the server and its credentials.
#[derive(Debug, Clone, PartialEq)]
pub struct AiStatus {
    /// The provider is a model server on this machine.
    pub local: bool,
    /// SGLang, which Monk starts.
    pub sglang: bool,
    /// The base URL, or why it may not be used.
    pub endpoint: Result<String, String>,
    /// The model asked for.
    pub model: String,
    /// Where the credentials come from, or what is missing.
    pub credentials: Result<Source, String>,
    /// A key for this provider is in the keychain; `None` when the
    /// keychain cannot be reached.
    pub saved_key: Option<bool>,
    /// For `claude-code` and `auto`: Claude Code's sign-in in words, or
    /// why it cannot be used. `None` for the other providers.
    pub claude_code: Option<Result<String, String>>,
}

impl AiStatus {
    /// Claude Code answers: it was chosen, or `auto` found it signed in.
    pub fn uses_claude_code(&self) -> bool {
        matches!(self.claude_code, Some(Ok(_)))
    }

    /// One line for the page: `Claude API at …, key from …`, or Claude
    /// Code's sign-in.
    pub fn summary(&self) -> String {
        match &self.claude_code {
            Some(Ok(how)) => return format!("Claude Code on this machine, signed in with {how}."),
            // Chosen, and not usable: nothing else will answer.
            Some(Err(why)) if self.endpoint.is_err() => return format!("{why}."),
            _ => {}
        }
        let server = if self.sglang {
            "SGLang"
        } else if self.local {
            "Local server"
        } else {
            "Claude API"
        };
        let at = match &self.endpoint {
            Ok(url) => format!("{server} at {url}"),
            Err(why) => return why.clone(),
        };
        let line = match &self.credentials {
            Ok(src) => format!("{at}; credentials: {}.", src.describe()),
            Err(why) => format!("{at}. {why}"),
        };
        match &self.claude_code {
            // `auto` without Claude Code.
            Some(Err(why)) => format!("{why}, so: {line}"),
            _ => line,
        }
    }
}

/// The status of `agent`. Reads the keychain and may run `ant`: call it
/// off the UI thread.
pub fn status(agent: &AgentConfig) -> AiStatus {
    let code = (agent.is_claude_code() || agent.is_auto())
        .then(|| claude_code::status().map(|s| s.sign_in));
    status_with(agent, code)
}

/// [`status`] with Claude Code's state already known.
fn status_with(agent: &AgentConfig, claude_code: Option<Result<String, String>>) -> AiStatus {
    let env = std::env::var("ANTHROPIC_BASE_URL").ok();
    AiStatus {
        local: agent.is_local(),
        sglang: agent.is_sglang(),
        endpoint: agent.endpoint(env.as_deref()),
        model: agent.model.clone(),
        credentials: Credentials::for_agent(agent)
            .map(|(_, src)| src)
            .map_err(|e| e.to_string()),
        saved_key: keychain::get(keychain::account(agent.api_provider()))
            .ok()
            .map(|k| k.is_some()),
        claude_code,
    }
}

/// Ask `agent`'s server for its models. Nothing is saved; the answer, or
/// what went wrong in words the page can show. Claude Code lists no
/// models: for it (and for `auto` when it is signed in) the test is its
/// sign-in, and the list is empty.
pub fn test_connection(agent: &AgentConfig) -> Result<Vec<ModelInfo>, String> {
    if agent.is_claude_code() || agent.is_auto() {
        match claude_code::status() {
            Ok(_) => return Ok(Vec::new()),
            Err(why) if agent.is_claude_code() => return Err(why),
            Err(_) => {}
        }
    }
    let (client, _) = monk_agent::connect(agent).map_err(|e| e.to_string())?;
    check(&client, agent)
}

/// [`test_connection`] with a client already made.
pub fn check(client: &Client, agent: &AgentConfig) -> Result<Vec<ModelInfo>, String> {
    let mut models = client
        .models()
        .map_err(|e| explain(agent, client.base_url(), &e))?;
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    Ok(models)
}

/// An error from the server, as advice.
fn explain(agent: &AgentConfig, url: &str, e: &AgentError) -> String {
    if agent.is_sglang() && matches!(e, AgentError::Http(_)) {
        return format!("SGLang is not running at {url}. Start it below.");
    }
    match (agent.is_local(), e) {
        (true, AgentError::Http(_)) => format!(
            "Nothing answered at {url}. Start the server: in LM Studio, Developer, then Start server; for Ollama, run `ollama serve`."
        ),
        (false, AgentError::Http(why)) => format!("Cannot reach {url}: {why}"),
        (true, AgentError::Api { status: 401 | 403, .. }) => {
            "The server wants an API key: save its key below.".into()
        }
        (false, AgentError::Api { status: 401 | 403, .. }) => {
            "The Claude API refused the credentials. Save a valid key below, run `ant auth login`, or sign in to Claude Code and choose it above."
                .into()
        }
        (true, AgentError::Api { status: 404, .. }) => {
            "This server has no Anthropic-compatible API. Use LM Studio 0.4.1 or later, or Ollama 0.14 or later."
                .into()
        }
        _ => e.to_string(),
    }
}

/// Other agent programs a subscription may come with, found on this
/// machine or not: shown on the page, not offered as model servers,
/// because each writes files by itself, past Monk's review (docs/adr/0028).
pub const OTHER_AGENTS: &[(&str, &[&str])] = &[
    ("Antigravity CLI", &["agy"]),
    ("Cursor CLI", &["cursor-agent"]),
    ("Grok Build", &["grok"]),
];

/// Which of [`OTHER_AGENTS`] are installed: each name and its program.
pub fn other_agents() -> Vec<(&'static str, Option<PathBuf>)> {
    OTHER_AGENTS
        .iter()
        .map(|(name, programs)| (*name, programs.iter().find_map(|p| claude_code::find(p))))
        .collect()
}

/// Keep `key` as `provider`'s API key in the system keychain.
/// (`auto` keeps the Claude API's.)
pub fn save_key(provider: &str, key: &str) -> Result<(), String> {
    keychain::set(keychain::account(provider), key).map_err(|e| e.to_string())
}

/// Forget `provider`'s saved key.
pub fn remove_key(provider: &str) -> Result<(), String> {
    keychain::delete(keychain::account(provider)).map_err(|e| e.to_string())
}

/// Whether the local embedding model is on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbedStatus {
    /// The `[embed] model` setting.
    pub model: String,
    /// Where the model's files go.
    pub dir: PathBuf,
    /// `model` is the local model and every file of it is there, at its
    /// size (the digests are checked when it loads).
    pub downloaded: bool,
    /// `model` needs a download at all (`hash` and `off` do not).
    pub needs_download: bool,
}

/// Whether `cfg`'s model is on disk, and where it goes. Checks file sizes only.
pub fn embed_status(root: &Path, cfg: &EmbedConfig) -> EmbedStatus {
    let dir = monk_embed::model_dir(cfg, root);
    let needs_download = cfg.model == monk_embed::MODEL.name;
    let downloaded = needs_download
        && monk_embed::MODEL.files.iter().all(|f| {
            fs::metadata(dir.join(f.name)).is_ok_and(|m| m.is_file() && m.len() == f.size)
        });
    EmbedStatus {
        model: cfg.model.clone(),
        dir,
        downloaded,
        needs_download,
    }
}

/// Download the local model's missing files into `cfg`'s model folder,
/// as `monk model fetch` does. `progress` hears each file and its size
/// before it starts. Returns how many files were downloaded.
pub fn download_embed_model(
    root: &Path,
    cfg: &EmbedConfig,
    progress: &mut dyn FnMut(&str, u64),
) -> Result<usize, String> {
    monk_embed::fetch(&monk_embed::model_dir(cfg, root), progress).map_err(|e| e.to_string())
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
    fn a_draft_uses_unsaved_edits_and_writes_nothing() {
        let dir = vault("[agent]\nmodel = \"claude-opus-5-5\"\n");
        let a = draft(
            dir.path(),
            &[
                edit("agent.provider", "local"),
                edit("agent.model", "qwen3-8b"),
            ],
        )
        .unwrap()
        .agent;
        assert!(a.is_local());
        assert_eq!(a.model, "qwen3-8b");
        assert!(
            !fs::read_to_string(Config::path_in(dir.path()))
                .unwrap()
                .contains("local")
        );
        let far = draft(
            dir.path(),
            &[
                edit("agent.provider", "local"),
                edit("agent.base_url", "http://10.1.2.3:1234"),
            ],
        );
        assert!(far.unwrap_err().to_string().contains("allow_remote"));
    }

    #[test]
    fn a_silent_local_server_gets_advice() {
        // A port nothing listens on: bound, then let go.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let url = format!("http://127.0.0.1:{port}");
        let agent = AgentConfig {
            provider: "local".into(),
            base_url: url.clone(),
            ..AgentConfig::default()
        };
        let client = Client::new(Credentials::None, Some(url)).unwrap();
        let e = check(&client, &agent).unwrap_err();
        assert!(
            e.contains("Nothing answered") && e.contains("LM Studio"),
            "{e}"
        );
    }

    #[test]
    fn errors_become_advice() {
        let local = AgentConfig {
            provider: "local".into(),
            ..AgentConfig::default()
        };
        let api = |status| AgentError::Api {
            status,
            kind: "error".into(),
            message: "m".into(),
        };
        assert!(explain(&local, "u", &api(404)).contains("Anthropic-compatible"));
        assert!(explain(&local, "u", &api(401)).contains("save its key"));
        let claude = AgentConfig::default();
        assert!(explain(&claude, "u", &api(401)).contains("ant auth login"));
        assert!(explain(&claude, "u", &api(401)).contains("Claude Code"));
        assert!(explain(&claude, "u", &api(500)).contains("500"));
        let sglang = AgentConfig {
            provider: "sglang".into(),
            ..AgentConfig::default()
        };
        let down = AgentError::Http("refused".into());
        assert!(explain(&sglang, "u", &down).contains("Start it below"));
    }

    #[test]
    fn the_summary_names_claude_code_or_what_answers_instead() {
        let code = AgentConfig {
            provider: "claude-code".into(),
            ..AgentConfig::default()
        };
        let ok = status_with(
            &code,
            Some(Ok("your Claude subscription (claude.ai)".into())),
        );
        assert!(ok.uses_claude_code());
        assert_eq!(
            ok.summary(),
            "Claude Code on this machine, signed in with your Claude subscription (claude.ai)."
        );
        let missing = status_with(&code, Some(Err("Claude Code is not installed".into())));
        assert!(!missing.uses_claude_code());
        assert_eq!(missing.summary(), "Claude Code is not installed.");
        // `auto` without Claude Code says what answers instead.
        let auto = status_with(
            &AgentConfig::default(),
            Some(Err("Claude Code is not signed in".into())),
        );
        let s = auto.summary();
        assert!(
            s.starts_with(
                "Claude Code is not signed in, so: Claude API at https://api.anthropic.com"
            ),
            "{s}"
        );
        // Other providers do not look for Claude Code.
        let api = AgentConfig {
            provider: "anthropic".into(),
            ..AgentConfig::default()
        };
        assert!(status(&api).claude_code.is_none());
    }

    #[test]
    fn the_embedding_model_is_downloaded_when_its_files_are_there() {
        let dir = vault("");
        let cfg = EmbedConfig {
            model_dir: PathBuf::from("models"),
            ..EmbedConfig::default()
        };
        let st = embed_status(dir.path(), &cfg);
        assert!(st.needs_download && !st.downloaded);
        assert_eq!(st.dir, dir.path().join("models"));
        fs::create_dir_all(&st.dir).unwrap();
        for f in monk_embed::MODEL.files {
            fs::write(st.dir.join(f.name), vec![0u8; f.size as usize]).unwrap();
        }
        assert!(embed_status(dir.path(), &cfg).downloaded);
        let hashed = EmbedConfig {
            model: "hash".into(),
            ..cfg
        };
        let st = embed_status(dir.path(), &hashed);
        assert!(!st.needs_download && !st.downloaded);
    }
}
