//! A token, and the environment that lends it to a child process.

use std::fmt;
use std::process::Command;

use zeroize::Zeroize;

use crate::{Account, GITHUB_COM};

/// A token. Wiped from memory when dropped; never printed (its `Debug`
/// shows nothing of it, and it has no `Display`).
pub struct Secret(String);

impl Secret {
    /// `None` for empty text; surrounding whitespace is dropped.
    pub fn new(text: impl Into<String>) -> Option<Secret> {
        let mut text = text.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            text.zeroize();
            return None;
        }
        let secret = Secret(trimmed.to_owned());
        text.zeroize();
        Some(secret)
    }

    /// The token itself, for an environment variable.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// The environment a child process needs to act as one account: gh reads
/// `GH_TOKEN` (or `GH_ENTERPRISE_TOKEN` with `GH_HOST`), and git reads
/// `MONK_GIT_TOKEN` through the credential helper `monk-git` adds for
/// `MONK_GIT_HOST`. The token goes into the environment only, never into
/// arguments, which other users of the computer can see.
#[derive(Debug)]
pub struct AccountEnv {
    host: String,
    login: String,
    token: Secret,
}

impl AccountEnv {
    /// For `account`, with its `token`.
    pub fn new(account: &Account, token: Secret) -> AccountEnv {
        AccountEnv {
            host: account.host.clone(),
            login: account.login.clone(),
            token,
        }
    }

    /// The account's host.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The account's login.
    pub fn login(&self) -> &str {
        &self.login
    }

    /// Variables to set, as name and value.
    pub fn vars(&self) -> Vec<(&'static str, &str)> {
        let token = self.token.expose();
        let cloud = self.host == GITHUB_COM || self.host.ends_with(".ghe.com");
        let mut v = vec![("GH_HOST", self.host.as_str())];
        v.push((
            if cloud {
                "GH_TOKEN"
            } else {
                "GH_ENTERPRISE_TOKEN"
            },
            token,
        ));
        v.push(("MONK_GIT_HOST", self.host.as_str()));
        v.push(("MONK_GIT_TOKEN", token));
        v
    }

    /// Variables to remove first, so a token inherited from Monk's own
    /// environment does not stand in for the account.
    pub fn removed() -> &'static [&'static str] {
        &[
            "GITHUB_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
            "GH_TOKEN",
            "GH_ENTERPRISE_TOKEN",
        ]
    }

    /// Set the variables on `cmd`.
    pub fn apply<'c>(&self, cmd: &'c mut Command) -> &'c mut Command {
        for v in Self::removed() {
            cmd.env_remove(v);
        }
        for (k, v) in self.vars() {
            cmd.env(k, v);
        }
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(host: &str) -> Account {
        Account {
            host: host.into(),
            login: "me".into(),
            active: true,
            scopes: vec![],
            state: "success".into(),
            git_protocol: "https".into(),
            token_source: "keyring".into(),
        }
    }

    #[test]
    fn a_secret_is_never_printed() {
        let s = Secret::new("  gho_abc123\n").unwrap();
        assert_eq!(s.expose(), "gho_abc123");
        assert!(!format!("{s:?}").contains("abc"));
        assert!(Secret::new(" \n").is_none());
    }

    #[test]
    fn github_com_uses_gh_token_and_enterprise_uses_its_own() {
        let e = AccountEnv::new(&account("github.com"), Secret::new("t1").unwrap());
        assert_eq!(
            e.vars(),
            [
                ("GH_HOST", "github.com"),
                ("GH_TOKEN", "t1"),
                ("MONK_GIT_HOST", "github.com"),
                ("MONK_GIT_TOKEN", "t1")
            ]
        );
        assert!(!format!("{e:?}").contains("t1"));
        let e = AccountEnv::new(&account("git.corp.example"), Secret::new("t2").unwrap());
        assert!(e.vars().contains(&("GH_ENTERPRISE_TOKEN", "t2")));
        assert!(!e.vars().iter().any(|(k, _)| *k == "GH_TOKEN"));
        let e = AccountEnv::new(&account("acme.ghe.com"), Secret::new("t3").unwrap());
        assert!(e.vars().contains(&("GH_TOKEN", "t3")));
    }
}
