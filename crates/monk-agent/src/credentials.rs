//! Claude credentials, in the order the SDKs use: `ANTHROPIC_API_KEY`,
//! `ANTHROPIC_AUTH_TOKEN`, then the `ant auth login` profile through
//! `ant auth print-credentials --access-token`. Never printed.

use std::process::Command;

use crate::AgentError;

#[derive(Clone)]
pub enum Credentials {
    /// Sent as `x-api-key`.
    ApiKey(String),
    /// Sent as `Authorization: Bearer`.
    Bearer(String),
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Credentials::ApiKey(_) => "ApiKey(…)",
            Credentials::Bearer(_) => "Bearer(…)",
        })
    }
}

impl Credentials {
    /// From the environment, else from `ant`.
    pub fn resolve() -> Result<Credentials, AgentError> {
        Credentials::from_sources(|k| std::env::var(k).ok(), ant_token)
    }

    fn from_sources(
        env: impl Fn(&str) -> Option<String>,
        ant: impl Fn() -> Result<String, String>,
    ) -> Result<Credentials, AgentError> {
        let set = |k: &str| {
            env(k)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        if let Some(k) = set("ANTHROPIC_API_KEY") {
            return Ok(Credentials::ApiKey(k));
        }
        if let Some(t) = set("ANTHROPIC_AUTH_TOKEN") {
            return Ok(Credentials::Bearer(t));
        }
        ant().map(Credentials::Bearer).map_err(|why| {
            AgentError::Credentials(format!(
                "no Claude credentials ({why}): run `ant auth login`, or set ANTHROPIC_API_KEY"
            ))
        })
    }

    /// Where these came from, for `monk doctor`.
    pub fn describe(&self) -> &'static str {
        match self {
            Credentials::ApiKey(_) => "API key",
            Credentials::Bearer(_) => "access token",
        }
    }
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
        let ant = || Ok("tok".to_owned());
        let c = Credentials::from_sources(
            env(&[("ANTHROPIC_API_KEY", "sk-1"), ("ANTHROPIC_AUTH_TOKEN", "t")]),
            ant,
        )
        .unwrap();
        assert!(matches!(c, Credentials::ApiKey(ref k) if k == "sk-1"));
        assert_eq!(format!("{c:?}"), "ApiKey(…)");
        let c = Credentials::from_sources(
            env(&[("ANTHROPIC_API_KEY", " "), ("ANTHROPIC_AUTH_TOKEN", "t")]),
            ant,
        )
        .unwrap();
        assert!(matches!(c, Credentials::Bearer(ref k) if k == "t"));
        let c = Credentials::from_sources(env(&[]), ant).unwrap();
        assert!(matches!(c, Credentials::Bearer(ref k) if k == "tok"));
        let e = Credentials::from_sources(env(&[]), || Err("`ant` is not installed".into()))
            .unwrap_err();
        assert!(e.to_string().contains("ant auth login"));
    }
}
