//! Credentials. For the Claude API, in the order the SDKs use:
//! `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, then a key saved in the
//! system keychain from the app, then the `ant auth login` profile through
//! `ant auth print-credentials --access-token`. A local model server gets
//! only the key saved for it, or none: a Claude key never goes there.
//! `auto` uses the Claude API's; Claude Code (`claude-code`) signs in by
//! itself and gets none from Monk (`crate::claude_code`). Never printed.

use std::process::Command;

use monk_core::AgentConfig;

use crate::{AgentError, keychain};

/// How requests authenticate. `Debug` hides the secret.
#[derive(Clone)]
pub enum Credentials {
    /// Sent as `x-api-key`.
    ApiKey(String),
    /// Sent as `Authorization: Bearer`.
    Bearer(String),
    /// No auth header: a local server that asks for none.
    None,
}

/// Where credentials came from, for the settings page and `monk doctor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `ANTHROPIC_API_KEY`.
    EnvApiKey,
    /// `ANTHROPIC_AUTH_TOKEN`.
    EnvAuthToken,
    /// A key saved in the system keychain.
    Keychain,
    /// The `ant auth login` profile.
    Ant,
    /// A local server with no key saved.
    Nothing,
}

impl Source {
    /// Where the credentials came from, in words.
    pub fn describe(self) -> &'static str {
        match self {
            Source::EnvApiKey => "ANTHROPIC_API_KEY",
            Source::EnvAuthToken => "ANTHROPIC_AUTH_TOKEN",
            Source::Keychain => "a key saved in the system keychain",
            Source::Ant => "the `ant auth login` sign-in",
            Source::Nothing => "no key (the server asks for none)",
        }
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Credentials::ApiKey(_) => "ApiKey(…)",
            Credentials::Bearer(_) => "Bearer(…)",
            Credentials::None => "None",
        })
    }
}

impl Credentials {
    /// The Claude API's credentials: the environment, the keychain, `ant`.
    pub fn resolve() -> Result<Credentials, AgentError> {
        Credentials::from_sources(
            |k| std::env::var(k).ok(),
            saved,
            ant_token,
            monk_core::config::PROVIDER_ANTHROPIC,
        )
        .map(|(c, _)| c)
    }

    /// Credentials for `cfg`'s provider, and where they came from.
    pub fn for_agent(cfg: &AgentConfig) -> Result<(Credentials, Source), AgentError> {
        Credentials::from_sources(
            |k| std::env::var(k).ok(),
            saved,
            ant_token,
            cfg.api_provider(),
        )
    }

    fn from_sources(
        env: impl Fn(&str) -> Option<String>,
        keychain: impl Fn(&str) -> Option<String>,
        ant: impl Fn() -> Result<String, String>,
        provider: &str,
    ) -> Result<(Credentials, Source), AgentError> {
        if provider == monk_core::config::PROVIDER_CLAUDE_CODE {
            return Err(AgentError::Credentials(
                "Claude Code signs in by itself (`claude auth login`); Monk sends it no key".into(),
            ));
        }
        // Monk starts SGLang itself, with no key.
        if provider == monk_core::config::PROVIDER_SGLANG {
            return Ok((Credentials::None, Source::Nothing));
        }
        if provider == monk_core::config::PROVIDER_LOCAL {
            return Ok(match keychain(keychain::account(provider)) {
                Some(k) => (Credentials::ApiKey(k), Source::Keychain),
                None => (Credentials::None, Source::Nothing),
            });
        }
        let set = |k: &str| {
            env(k)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        if let Some(k) = set("ANTHROPIC_API_KEY") {
            return Ok((Credentials::ApiKey(k), Source::EnvApiKey));
        }
        if let Some(t) = set("ANTHROPIC_AUTH_TOKEN") {
            return Ok((Credentials::Bearer(t), Source::EnvAuthToken));
        }
        if let Some(k) = keychain(keychain::account(provider)) {
            return Ok((Credentials::ApiKey(k), Source::Keychain));
        }
        ant()
            .map(|t| (Credentials::Bearer(t), Source::Ant))
            .map_err(|why| {
                AgentError::Credentials(format!(
                    "no Claude credentials ({why}): run `ant auth login`, set ANTHROPIC_API_KEY, or save a key in the app's AI settings"
                ))
            })
    }

    /// What kind of credential this is, for `monk doctor`.
    pub fn describe(&self) -> &'static str {
        match self {
            Credentials::ApiKey(_) => "API key",
            Credentials::Bearer(_) => "access token",
            Credentials::None => "none",
        }
    }
}

/// A key saved in the keychain. A keychain that cannot be reached counts
/// as no key, so the next source is tried.
fn saved(account: &str) -> Option<String> {
    keychain::get(account).ok().flatten()
}

fn ant_token() -> Result<String, String> {
    let out = monk_core::process::no_console(&mut Command::new("ant"))
        .args(["auth", "print-credentials", "--access-token"])
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "`ant` is not installed".to_owned()
            } else {
                e.to_string()
            }
        })?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !token.is_empty() && !token.contains(char::is_whitespace) {
        Ok(token)
    } else {
        Err("`ant` has no active sign-in".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_redaction() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let none = |_: &str| None;
        let saved = |a: &str| Some(format!("saved-{a}"));
        let ant = || Ok("tok".to_owned());
        let claude = "anthropic";
        let (c, src) = Credentials::from_sources(
            env(&[("ANTHROPIC_API_KEY", "sk-1"), ("ANTHROPIC_AUTH_TOKEN", "t")]),
            saved,
            ant,
            claude,
        )
        .unwrap();
        assert!(matches!(c, Credentials::ApiKey(ref k) if k == "sk-1"));
        assert_eq!(src, Source::EnvApiKey);
        assert_eq!(format!("{c:?}"), "ApiKey(…)");
        let (c, _) = Credentials::from_sources(
            env(&[("ANTHROPIC_API_KEY", " "), ("ANTHROPIC_AUTH_TOKEN", "t")]),
            saved,
            ant,
            claude,
        )
        .unwrap();
        assert!(matches!(c, Credentials::Bearer(ref k) if k == "t"));
        // The keychain comes after the environment and before `ant`.
        let (c, src) = Credentials::from_sources(env(&[]), saved, ant, claude).unwrap();
        assert!(matches!(c, Credentials::ApiKey(ref k) if k == "saved-anthropic-api-key"));
        assert_eq!(src, Source::Keychain);
        let (c, src) = Credentials::from_sources(env(&[]), none, ant, claude).unwrap();
        assert!(matches!(c, Credentials::Bearer(ref k) if k == "tok"));
        assert_eq!(src, Source::Ant);
        let e = Credentials::from_sources(
            env(&[]),
            none,
            || Err("`ant` is not installed".into()),
            claude,
        )
        .unwrap_err();
        assert!(e.to_string().contains("ant auth login"));
    }

    #[test]
    fn a_local_server_never_gets_the_claude_key() {
        let env = |k: &str| (k == "ANTHROPIC_API_KEY").then(|| "sk-claude".to_owned());
        let ant = || Ok("tok".to_owned());
        let (c, src) = Credentials::from_sources(env, |_| None, ant, "local").unwrap();
        assert!(matches!(c, Credentials::None));
        assert_eq!(src, Source::Nothing);
        let saved = |a: &str| (a == "local-api-key").then(|| "lm".to_owned());
        let (c, src) = Credentials::from_sources(env, saved, ant, "local").unwrap();
        assert!(matches!(c, Credentials::ApiKey(ref k) if k == "lm"));
        assert_eq!(src, Source::Keychain);
        let (c, src) = Credentials::from_sources(env, saved, ant, "sglang").unwrap();
        assert!(matches!(c, Credentials::None));
        assert_eq!(src, Source::Nothing);
    }

    #[test]
    fn auto_uses_the_claude_key_and_claude_code_none() {
        let saved = |a: &str| (a == "anthropic-api-key").then(|| "sk-saved".to_owned());
        let auto = AgentConfig::default();
        let (c, src) =
            Credentials::from_sources(|_| None, saved, || Err("no".into()), auto.api_provider())
                .unwrap();
        assert!(matches!(c, Credentials::ApiKey(ref k) if k == "sk-saved"));
        assert_eq!(src, Source::Keychain);
        let e = Credentials::from_sources(
            |_| Some("sk-env".into()),
            saved,
            || Ok("tok".into()),
            "claude-code",
        )
        .unwrap_err();
        assert!(e.to_string().contains("signs in by itself"), "{e}");
    }
}
