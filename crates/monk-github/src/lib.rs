//! GitHub for Monk (docs/adr/0036), driving the GitHub CLI (`gh`) the way
//! `monk-git` drives `git`.
//!
//! Monk keeps no GitHub token. The accounts are the ones the user signed
//! in to with `gh auth login`; [`Gh::accounts`] reads them from `gh auth
//! status --json hosts`, and [`Gh::token`] asks `gh auth token` for one
//! account's token when a command needs it. Each folder (a vault or a
//! project) may be bound to an account ([`Bindings`], in the user's data
//! folder, never the vault); [`env_for_folder`] picks that account, or gh's
//! active one, and gives the environment a child process (git, gh, a
//! terminal) needs to act as it ([`AccountEnv`]). gh's own active account
//! is changed only by [`Gh::switch`], on the user's request.
//!
//! A token lives in a [`Secret`] (wiped when dropped, never printed) and
//! reaches other programs only through their environment, never their
//! arguments.

mod accounts;
mod bindings;
pub mod note;
mod remote;
mod secret;
mod work;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub use accounts::{Account, Choice, Source, choose, parse_accounts};
pub use bindings::{Binding, Bindings};
pub use remote::{Remote, parse_remote};
pub use secret::{AccountEnv, Secret};
pub use work::{Checks, Comment, Item, Kind, Label, Login, Repo, Thread, checks_of, valid_repo};

/// The host of GitHub itself.
pub const GITHUB_COM: &str = "github.com";

/// Where to get the GitHub CLI, for messages.
pub const INSTALL_HINT: &str =
    "install the GitHub CLI (https://cli.github.com) and run `gh auth login`, or set [github] bin";

/// Environment variables that give gh a token of their own. They are
/// removed when Monk asks gh for one account's token, so that the account
/// named is the one answered for.
const TOKEN_VARS: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// Why a GitHub operation failed.
#[derive(Debug, thiserror::Error)]
pub enum GhError {
    /// The `gh` program is not installed (or not where `[github] bin` says).
    #[error("the GitHub CLI ({bin}) is not installed: {INSTALL_HINT}")]
    NotInstalled {
        /// The program, as configured.
        bin: String,
    },
    /// The `gh` program could not be started.
    #[error("cannot run {bin}: {source}")]
    Spawn {
        /// The program, as configured.
        bin: String,
        /// The I/O error.
        source: std::io::Error,
    },
    /// gh ran and exited with an error.
    #[error("gh {args} failed: {stderr}")]
    Failed {
        /// The first arguments given to gh, e.g. `auth token`.
        args: String,
        /// What gh printed on stderr, or its exit status.
        stderr: String,
    },
    /// gh's output was not what Monk expects.
    #[error("cannot read gh's answer to `gh {args}`: {why}")]
    Parse {
        /// The first arguments given to gh.
        args: String,
        /// What was wrong.
        why: String,
    },
    /// No account fits (a bound account gh is no longer signed in to).
    #[error("{0}")]
    NoAccount(String),
    /// A name or number given is not one gh can take.
    #[error("{0}")]
    Invalid(String),
    /// The bindings file could not be read or written.
    #[error("{path}: {why}")]
    Bindings {
        /// `github.toml` in the data folder.
        path: PathBuf,
        /// What went wrong.
        why: String,
    },
}

/// The GitHub CLI.
#[derive(Debug, Clone)]
pub struct Gh {
    bin: PathBuf,
    /// More environment for gh, e.g. git's credential helper for the git
    /// that `gh pr checkout` runs (`monk_git::credential_env`). No tokens:
    /// those come from an [`AccountEnv`].
    env: Vec<(String, String)>,
}

impl Gh {
    /// `gh`, or the program `[github] bin` names.
    pub fn new(bin: impl Into<PathBuf>) -> Gh {
        Gh {
            bin: bin.into(),
            env: Vec::new(),
        }
    }

    /// Run gh with these environment variables too.
    pub fn with_env(mut self, env: impl IntoIterator<Item = (String, String)>) -> Gh {
        self.env.extend(env);
        self
    }

    /// The program run.
    pub fn bin(&self) -> &Path {
        &self.bin
    }

    /// The first line of `gh --version`, e.g. `gh version 2.107.0 (2026-12-10)`.
    pub fn version(&self) -> Result<String, GhError> {
        let text = self.text(&["--version"], false)?;
        Ok(text.lines().next().unwrap_or_default().trim().to_owned())
    }

    /// Every account gh is signed in to, on every host, as `gh auth status`
    /// reports them. Empty when it has none.
    pub fn accounts(&self) -> Result<Vec<Account>, GhError> {
        let args = ["auth", "status", "--json", "hosts"];
        parse_accounts(&self.text(&args, false)?).map_err(|why| GhError::Parse {
            args: args[..2].join(" "),
            why,
        })
    }

    /// `account`'s token, from `gh auth token` (or from the environment
    /// variable gh itself read it from).
    pub fn token(&self, account: &Account) -> Result<Secret, GhError> {
        if account.from_env() {
            return std::env::var(&account.token_source)
                .ok()
                .and_then(Secret::new)
                .ok_or_else(|| {
                    GhError::NoAccount(format!(
                        "@{} on {} came from ${}, which is no longer set",
                        account.login, account.host, account.token_source
                    ))
                });
        }
        let args = [
            "auth",
            "token",
            "--hostname",
            &account.host,
            "--user",
            &account.login,
        ];
        let text = self.text(&args, true)?;
        Secret::new(text).ok_or_else(|| GhError::Failed {
            args: "auth token".into(),
            stderr: format!("no token for @{} on {}", account.login, account.host),
        })
    }

    /// Make `account` gh's active account on its host, for every program
    /// on this computer (`gh auth switch`).
    pub fn switch(&self, account: &Account) -> Result<(), GhError> {
        self.text(
            &[
                "auth",
                "switch",
                "--hostname",
                &account.host,
                "--user",
                &account.login,
            ],
            true,
        )
        .map(drop)
    }

    /// The signed-in user of `env`'s account (`gh api user`): for a commit
    /// identity of that account.
    pub fn api_user(&self, env: &AccountEnv) -> Result<User, GhError> {
        let args = ["api", "user"];
        let text = self.text_as(env, &args, None)?;
        serde_json::from_str(&text).map_err(|e| GhError::Parse {
            args: args.join(" "),
            why: e.to_string(),
        })
    }

    /// gh run as `env`'s account, in `dir` if given: its output.
    pub(crate) fn text_as(
        &self,
        env: &AccountEnv,
        args: &[&str],
        dir: Option<&Path>,
    ) -> Result<String, GhError> {
        let mut cmd = self.command(true);
        env.apply(&mut cmd).args(args);
        if let Some(d) = dir {
            cmd.current_dir(d);
        }
        let out = cmd.output().map_err(|source| self.spawn_error(source))?;
        Self::checked(args, out)
    }

    /// gh with Monk's settings: no prompts, no update notice, no colour.
    /// `strip_tokens` removes [`TOKEN_VARS`] so gh answers from its own
    /// sign-ins.
    fn command(&self, strip_tokens: bool) -> Command {
        let mut cmd = Command::new(&self.bin);
        monk_core::process::no_console(&mut cmd)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .env("LC_ALL", "C")
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null());
        if strip_tokens {
            for v in TOKEN_VARS {
                cmd.env_remove(v);
            }
        }
        cmd
    }

    fn spawn_error(&self, source: std::io::Error) -> GhError {
        let bin = self.bin.display().to_string();
        if source.kind() == std::io::ErrorKind::NotFound {
            GhError::NotInstalled { bin }
        } else {
            GhError::Spawn { bin, source }
        }
    }

    fn output(&self, args: &[&str], strip_tokens: bool) -> Result<Output, GhError> {
        self.command(strip_tokens)
            .args(args.iter().map(OsStr::new))
            .output()
            .map_err(|source| self.spawn_error(source))
    }

    fn text(&self, args: &[&str], strip_tokens: bool) -> Result<String, GhError> {
        Self::checked(args, self.output(args, strip_tokens)?)
    }

    /// gh's stdout if it succeeded, else its stderr as the error.
    fn checked(args: &[&str], out: Output) -> Result<String, GhError> {
        let first = || args.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            return Err(GhError::Failed {
                args: first(),
                stderr: if stderr.is_empty() {
                    out.status.to_string()
                } else {
                    stderr
                },
            });
        }
        String::from_utf8(out.stdout).map_err(|_| GhError::Parse {
            args: first(),
            why: "not UTF-8".into(),
        })
    }
}

/// A GitHub user, as `gh api user` gives it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct User {
    /// The login.
    pub login: String,
    /// The numeric id.
    pub id: u64,
    /// The display name, if set.
    #[serde(default)]
    pub name: Option<String>,
}

impl User {
    /// `name` (or the login) and the account's private no-reply address,
    /// `<id>+<login>@users.noreply.<host>`, for commits by this account.
    pub fn commit_identity(&self, host: &str) -> (String, String) {
        let name = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(&self.login)
            .to_owned();
        (
            name,
            format!("{}+{}@users.noreply.{host}", self.id, self.login),
        )
    }
}

/// The account `folder` uses and the environment to act as it: the
/// folder's binding (or a folder above it), else gh's active account on
/// the host of `remote` (github.com without one).
///
/// `Ok(None)` when there is nothing to use: gh is not installed or has no
/// account for that host, and the folder is not bound. A binding that
/// cannot be honoured is an error, so a push never goes out as someone
/// else by surprise.
pub fn env_for_folder(
    gh: &Gh,
    bindings: &Bindings,
    folder: &Path,
    remote: Option<&str>,
) -> Result<Option<(Choice, AccountEnv)>, GhError> {
    let bound = bindings.get(folder)?;
    let accounts = match gh.accounts() {
        Ok(a) => a,
        Err(GhError::NotInstalled { .. }) if bound.is_none() => return Ok(None),
        Err(e) => return Err(e),
    };
    let host = remote.and_then(parse_remote).map(|r| r.host);
    let Some(choice) = choose(&accounts, bound, host.as_deref())? else {
        return Ok(None);
    };
    let token = gh.token(&choice.account)?;
    let env = AccountEnv::new(&choice.account, token);
    Ok(Some((choice, env)))
}
