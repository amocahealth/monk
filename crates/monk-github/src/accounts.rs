//! The accounts gh is signed in to, and which one a folder uses.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Binding, GITHUB_COM, GhError};

/// One account gh is signed in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Account {
    /// `github.com`, or a GitHub Enterprise host.
    pub host: String,
    /// The user name, without `@`.
    pub login: String,
    /// gh's active account on its host: what `gh` uses when nothing says
    /// otherwise.
    pub active: bool,
    /// The token's OAuth scopes (`repo`, `workflow`, ...).
    pub scopes: Vec<String>,
    /// `success` when gh could use the token; otherwise what went wrong
    /// (`error`, `timeout`).
    pub state: String,
    /// `https` or `ssh`: how gh sets up git for this account.
    pub git_protocol: String,
    /// Where gh keeps the token: `keyring`, `oauth_token` (its config
    /// file), or an environment variable such as `GH_TOKEN`.
    pub token_source: String,
}

impl Account {
    /// gh could use the token.
    pub fn ok(&self) -> bool {
        self.state == "success"
    }

    /// The token comes from an environment variable, not a sign-in.
    pub fn from_env(&self) -> bool {
        let s = self.token_source.as_str();
        (s.starts_with("GH_") || s.starts_with("GITHUB_"))
            && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
    }

    /// `@login` on github.com, `@login (host)` elsewhere.
    pub fn label(&self) -> String {
        if self.host == GITHUB_COM {
            format!("@{}", self.login)
        } else {
            format!("@{} ({})", self.login, self.host)
        }
    }

    /// The token may push to repositories (`repo` or `public_repo`).
    pub fn can_push(&self) -> bool {
        // Fine-grained tokens report no scopes; gh does not know, so neither do we.
        self.scopes.is_empty()
            || self
                .scopes
                .iter()
                .any(|s| s == "repo" || s == "public_repo")
    }
}

#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    hosts: BTreeMap<String, Vec<RawAccount>>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawAccount {
    active: bool,
    git_protocol: String,
    host: String,
    login: String,
    scopes: String,
    state: String,
    token_source: String,
}

/// Parse `gh auth status --json hosts`: hosts in name order, each host's
/// active account first, then the others as gh lists them.
pub fn parse_accounts(json: &str) -> Result<Vec<Account>, String> {
    let status: Status = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (host, raws) in status.hosts {
        let mut accounts: Vec<Account> = raws
            .into_iter()
            .filter(|r| !r.login.is_empty())
            .map(|r| Account {
                host: if r.host.is_empty() {
                    host.clone()
                } else {
                    r.host
                },
                login: r.login,
                active: r.active,
                scopes: r
                    .scopes
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
                state: r.state,
                git_protocol: r.git_protocol,
                token_source: r.token_source,
            })
            .collect();
        // Stable: gh's order among the inactive ones is kept.
        accounts.sort_by_key(|a| !a.active);
        out.extend(accounts);
    }
    Ok(out)
}

/// Why a folder uses the account it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "folder")]
pub enum Source {
    /// The folder, or the folder named here above it, is bound to it.
    Bound(PathBuf),
    /// gh's active account on the host.
    Active,
}

/// The account a folder uses, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    /// The account.
    pub account: Account,
    /// Why this one.
    pub source: Source,
}

/// Pick from `accounts`: the binding when there is one (an error if gh is
/// no longer signed in to that account), else the active account on
/// `host` (github.com when `None`); `None` when gh has no account there.
pub fn choose(
    accounts: &[Account],
    bound: Option<(PathBuf, Binding)>,
    host: Option<&str>,
) -> Result<Option<Choice>, GhError> {
    if let Some((folder, b)) = bound {
        let found = accounts
            .iter()
            .find(|a| a.host == b.host && a.login.eq_ignore_ascii_case(&b.login));
        return match found {
            Some(a) => Ok(Some(Choice {
                account: a.clone(),
                source: Source::Bound(folder),
            })),
            None => Err(GhError::NoAccount(format!(
                "{} uses @{} on {}, but the GitHub CLI is not signed in to it: \
                 run `gh auth login --hostname {}`, or pick another account (`monk github use`)",
                folder.display(),
                b.login,
                b.host,
                b.host
            ))),
        };
    }
    let host = host.unwrap_or(GITHUB_COM);
    Ok(accounts
        .iter()
        .find(|a| a.host == host && a.active)
        .map(|a| Choice {
            account: a.clone(),
            source: Source::Active,
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_HOSTS: &str = r#"{"hosts":{
      "github.com":[
        {"active":false,"gitProtocol":"https","host":"github.com","login":"work-me","scopes":"gist, read:org, repo","state":"success","tokenSource":"keyring"},
        {"active":true,"gitProtocol":"ssh","host":"github.com","login":"me","scopes":"repo, workflow","state":"success","tokenSource":"keyring"}],
      "git.corp.example":[
        {"active":true,"gitProtocol":"https","host":"git.corp.example","login":"m.e","scopes":"","state":"error","tokenSource":"oauth_token"}]
    }}"#;

    fn accounts() -> Vec<Account> {
        parse_accounts(TWO_HOSTS).unwrap()
    }

    #[test]
    fn parses_hosts_and_puts_each_hosts_active_account_first() {
        let a = accounts();
        let names: Vec<_> = a
            .iter()
            .map(|a| (a.host.as_str(), a.login.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("git.corp.example", "m.e"),
                ("github.com", "me"),
                ("github.com", "work-me")
            ]
        );
        assert_eq!(a[1].scopes, ["repo", "workflow"]);
        assert!(a[1].active && a[1].ok() && !a[0].ok());
        assert_eq!(a[1].label(), "@me");
        assert_eq!(a[0].label(), "@m.e (git.corp.example)");
        assert!(parse_accounts(r#"{"hosts":{}}"#).unwrap().is_empty());
        assert!(parse_accounts("not json").is_err());
    }

    #[test]
    fn env_tokens_are_recognised() {
        let mut a = accounts().remove(1);
        assert!(!a.from_env());
        a.token_source = "GH_TOKEN".into();
        assert!(a.from_env());
        a.token_source = "GH_ENTERPRISE_TOKEN".into();
        assert!(a.from_env());
        a.token_source = "/home/x/.config/gh/hosts.yml".into();
        assert!(!a.from_env());
    }

    #[test]
    fn a_binding_wins_and_the_active_account_is_the_fallback() {
        let a = accounts();
        let c = choose(&a, None, None).unwrap().unwrap();
        assert_eq!(
            (c.account.login.as_str(), &c.source),
            ("me", &Source::Active)
        );
        let c = choose(&a, None, Some("git.corp.example")).unwrap().unwrap();
        assert_eq!(c.account.login, "m.e");
        assert!(choose(&a, None, Some("gitlab.com")).unwrap().is_none());

        let bound = (
            PathBuf::from("/work"),
            Binding {
                host: GITHUB_COM.into(),
                login: "Work-Me".into(),
            },
        );
        let c = choose(&a, Some(bound), Some("github.com"))
            .unwrap()
            .unwrap();
        assert_eq!(c.account.login, "work-me");
        assert_eq!(c.source, Source::Bound(PathBuf::from("/work")));

        let gone = (
            PathBuf::from("/old"),
            Binding {
                host: GITHUB_COM.into(),
                login: "someone-else".into(),
            },
        );
        let e = choose(&a, Some(gone), None).unwrap_err().to_string();
        assert!(
            e.contains("@someone-else") && e.contains("gh auth login"),
            "{e}"
        );
    }
}
