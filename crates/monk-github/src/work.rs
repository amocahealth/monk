//! Repositories, pull requests and issues, through `gh` acting as one
//! account (docs/github.md). Every call here goes to the network, so the
//! app makes them only when the user asks (opens the pane, refreshes,
//! clones, publishes).

use std::path::Path;

use serde::Deserialize;

use crate::{AccountEnv, Gh, GhError};

/// A repository, as `gh repo list` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    /// `owner/name`.
    pub name_with_owner: String,
    /// Its description, if any.
    #[serde(default)]
    pub description: Option<String>,
    /// Private (or internal).
    #[serde(default)]
    pub is_private: bool,
    /// When it last changed (ISO 8601).
    #[serde(default)]
    pub updated_at: String,
    /// Its page.
    #[serde(default)]
    pub url: String,
}

/// Pull requests or issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Pull requests.
    Pr,
    /// Issues.
    Issue,
}

impl Kind {
    /// gh's command for it.
    fn command(self) -> &'static str {
        match self {
            Kind::Pr => "pr",
            Kind::Issue => "issue",
        }
    }

    /// For messages: "pull request" or "issue".
    pub fn noun(self) -> &'static str {
        match self {
            Kind::Pr => "pull request",
            Kind::Issue => "issue",
        }
    }
}

/// Someone on GitHub, as gh nests them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Login {
    /// Their login; empty for a deleted user ("ghost").
    #[serde(default)]
    pub login: String,
}

/// A label, as gh nests them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Label {
    /// Its name.
    pub name: String,
}

/// The state of a pull request's checks, from its status rollup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checks {
    /// Every check passed (or was skipped).
    Passing,
    /// At least one failed.
    Failing,
    /// Some are still running and none failed.
    Pending,
}

/// A pull request or an issue in a list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Its number.
    pub number: u64,
    /// Its title.
    pub title: String,
    /// Who opened it.
    #[serde(default)]
    pub author: Login,
    /// `OPEN`, `CLOSED` or `MERGED`.
    #[serde(default)]
    pub state: String,
    /// Its labels.
    #[serde(default)]
    pub labels: Vec<Label>,
    /// When it last changed (ISO 8601).
    #[serde(default)]
    pub updated_at: String,
    /// Its page.
    #[serde(default)]
    pub url: String,
    /// A draft pull request.
    #[serde(default)]
    pub is_draft: bool,
    /// Its checks (pull requests only).
    #[serde(default, rename = "statusCheckRollup", deserialize_with = "rollup")]
    pub checks: Option<Checks>,
}

/// One comment of a thread.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    /// Who wrote it.
    #[serde(default)]
    pub author: Login,
    /// Its Markdown.
    #[serde(default)]
    pub body: String,
    /// When (ISO 8601).
    #[serde(default)]
    pub created_at: String,
}

/// A pull request or an issue with its text and comments.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    /// Its number.
    pub number: u64,
    /// Its title.
    pub title: String,
    /// Its opening text (Markdown).
    #[serde(default)]
    pub body: String,
    /// Who opened it.
    #[serde(default)]
    pub author: Login,
    /// `OPEN`, `CLOSED` or `MERGED`.
    #[serde(default)]
    pub state: String,
    /// Its labels.
    #[serde(default)]
    pub labels: Vec<Label>,
    /// When it was opened (ISO 8601).
    #[serde(default)]
    pub created_at: String,
    /// Its page.
    #[serde(default)]
    pub url: String,
    /// Its comments, oldest first.
    #[serde(default)]
    pub comments: Vec<Comment>,
}

const LIST_FIELDS: &str = "number,title,author,state,labels,updatedAt,url";
const PR_FIELDS: &str = ",isDraft,statusCheckRollup";
const THREAD_FIELDS: &str = "number,title,body,author,state,labels,createdAt,url,comments";

/// The checks of a status rollup: failing if any failed, pending if any
/// runs, passing when all are done; `None` without checks.
fn rollup<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Checks>, D::Error> {
    let v: Option<Vec<serde_json::Value>> = Option::deserialize(d)?;
    Ok(checks_of(&v.unwrap_or_default()))
}

/// See [`rollup`]. A check run has `status` and `conclusion`; a commit
/// status has `state`.
pub fn checks_of(rollup: &[serde_json::Value]) -> Option<Checks> {
    if rollup.is_empty() {
        return None;
    }
    let mut pending = false;
    for c in rollup {
        let field = |k: &str| c.get(k).and_then(|v| v.as_str()).unwrap_or_default();
        let outcome = match (field("conclusion"), field("state"), field("status")) {
            ("", "", "COMPLETED") => "SUCCESS",
            ("", "", _) => "PENDING",
            ("", state, _) => state,
            (conclusion, _, _) => conclusion,
        };
        match outcome {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => {}
            "PENDING" | "EXPECTED" | "QUEUED" | "IN_PROGRESS" | "WAITING" | "REQUESTED" => {
                pending = true;
            }
            _ => return Some(Checks::Failing),
        }
    }
    Some(if pending {
        Checks::Pending
    } else {
        Checks::Passing
    })
}

/// `owner/name`, checked: letters, digits, `-`, `_` and `.`, one slash.
pub fn valid_repo(repo: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    matches!(repo.split_once('/'), Some((o, n)) if ok(o) && ok(n))
}

fn check_repo(repo: &str) -> Result<(), GhError> {
    if valid_repo(repo) {
        Ok(())
    } else {
        Err(GhError::Invalid(format!(
            "`{repo}` is not a repository: write owner/name"
        )))
    }
}

impl Gh {
    /// The repositories `owner` (or the account itself) has, newest first.
    pub fn repos(
        &self,
        env: &AccountEnv,
        owner: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Repo>, GhError> {
        let limit = limit.to_string();
        let mut args = vec!["repo", "list"];
        if let Some(o) = owner {
            args.push(o);
        }
        args.extend([
            "--json",
            "nameWithOwner,description,isPrivate,updatedAt,url",
            "--limit",
            &limit,
        ]);
        self.json_as(env, &args, None)
    }

    /// Create the repository `name` (`owner/name` or `name`) on GitHub from
    /// the git repository at `source`, and add it as the remote `origin`.
    /// Nothing is pushed: Monk pushes afterwards, as the folder's account.
    /// Gives the new repository's page.
    pub fn create_repo(
        &self,
        env: &AccountEnv,
        name: &str,
        private: bool,
        source: &Path,
    ) -> Result<String, GhError> {
        let simple = |s: &str| valid_repo(&format!("x/{s}"));
        if !(valid_repo(name) || simple(name)) {
            return Err(GhError::Invalid(format!(
                "`{name}` is not a repository name"
            )));
        }
        let source = source.to_string_lossy();
        let args = [
            "repo",
            "create",
            name,
            if private { "--private" } else { "--public" },
            "--source",
            &source,
            "--remote",
            "origin",
        ];
        let out = self.text_as(env, &args, None)?;
        Ok(out
            .split_whitespace()
            .find(|w| w.starts_with("https://"))
            .unwrap_or_default()
            .to_owned())
    }

    /// The open pull requests or issues of `repo`, newest first.
    pub fn items(
        &self,
        env: &AccountEnv,
        repo: &str,
        kind: Kind,
        limit: usize,
    ) -> Result<Vec<Item>, GhError> {
        check_repo(repo)?;
        let limit = limit.to_string();
        let fields = match kind {
            Kind::Pr => format!("{LIST_FIELDS}{PR_FIELDS}"),
            Kind::Issue => LIST_FIELDS.to_owned(),
        };
        let args = [
            kind.command(),
            "list",
            "--repo",
            repo,
            "--json",
            &fields,
            "--limit",
            &limit,
        ];
        self.json_as(env, &args, None)
    }

    /// Pull request or issue `number` of `repo`, with its comments.
    pub fn thread(
        &self,
        env: &AccountEnv,
        repo: &str,
        kind: Kind,
        number: u64,
    ) -> Result<Thread, GhError> {
        check_repo(repo)?;
        let n = number.to_string();
        let args = [
            kind.command(),
            "view",
            &n,
            "--repo",
            repo,
            "--json",
            THREAD_FIELDS,
        ];
        self.json_as(env, &args, None)
    }

    /// Check out pull request `number` in the repository at `dir` (a
    /// project; never a vault, whose files only Monk writes).
    pub fn checkout_pr(&self, env: &AccountEnv, dir: &Path, number: u64) -> Result<(), GhError> {
        let n = number.to_string();
        self.text_as(env, &["pr", "checkout", &n], Some(dir))
            .map(drop)
    }

    fn json_as<T: serde::de::DeserializeOwned>(
        &self,
        env: &AccountEnv,
        args: &[&str],
        dir: Option<&Path>,
    ) -> Result<T, GhError> {
        let text = self.text_as(env, args, dir)?;
        serde_json::from_str(&text).map_err(|e| GhError::Parse {
            args: args.iter().take(2).copied().collect::<Vec<_>>().join(" "),
            why: e.to_string(),
        })
    }
}
