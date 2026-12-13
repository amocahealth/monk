//! GitHub in the app (docs/github.md, docs/adr/0036): which of the GitHub
//! CLI's accounts this folder uses, switching it, and the environment that
//! lets git, gh and Monk's terminals act as it.
//!
//! Every call here runs `gh` (and sometimes `git`), so it blocks: the
//! window calls it off its thread, through a [`Github`] it can send there.

use std::path::{Path, PathBuf};

use monk_git::Git;
pub use monk_github::{
    Account, AccountEnv, Checks, Choice, Item, Kind, Repo, Source, Thread, valid_repo,
};
use monk_github::{Binding, Bindings, Gh, GhError, choose, env_for_folder, parse_remote};
use monk_vault::FileOp;
use serde::Serialize;

use crate::{App, AppError};

impl From<GhError> for AppError {
    fn from(e: GhError) -> AppError {
        AppError::Invalid(e.to_string())
    }
}

/// What the account switcher shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GithubStatus {
    /// The folder (vault or project).
    pub folder: PathBuf,
    /// gh's version, or why it cannot be run (not installed: the hint).
    pub gh: Result<String, String>,
    /// Every account gh is signed in to.
    pub accounts: Vec<Account>,
    /// The account the folder uses, and why.
    pub choice: Option<Choice>,
    /// Why the folder's account cannot be used (bound to an account gh
    /// no longer has).
    pub problem: Option<String>,
    /// The folder's git remote, when it is a repository with one.
    pub remote: Option<String>,
    /// That remote is reached over SSH: git signs in with a key, and the
    /// account applies to gh and the terminals only.
    pub ssh: bool,
}

impl GithubStatus {
    /// The status bar's text: `@login`, or empty with no account.
    pub fn chip(&self) -> String {
        self.choice
            .as_ref()
            .map(|c| c.account.label())
            .unwrap_or_default()
    }

    /// The folder's GitHub repository, `owner/name`, from its remote.
    pub fn repo(&self) -> Option<String> {
        self.remote
            .as_deref()
            .and_then(parse_remote)
            .and_then(|r| r.repo)
    }
}

/// GitHub for one folder, to use off the window's thread.
#[derive(Debug, Clone)]
pub struct Github {
    folder: PathBuf,
    gh: Gh,
    git_bin: PathBuf,
    bindings: Bindings,
}

impl App {
    /// GitHub for this vault or project, with its `[github] bin` and
    /// `[git] bin`, and the bindings in the user's data folder.
    pub fn github(&self) -> Github {
        Github::new(
            self.root(),
            &self.config().github.bin,
            &self.config().git.bin,
            Bindings::in_data_dir(),
        )
    }
}

impl Github {
    /// For `folder`, with these programs and bindings.
    pub fn new(folder: &Path, gh_bin: &Path, git_bin: &Path, bindings: Bindings) -> Github {
        Github {
            folder: folder.canonicalize().unwrap_or_else(|_| folder.to_owned()),
            gh: Gh::new(gh_bin),
            git_bin: git_bin.to_owned(),
            bindings,
        }
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn git(&self) -> Option<Git> {
        let git = Git::new(&self.folder, &self.git_bin);
        git.is_repo().then_some(git)
    }

    fn remote(&self) -> Option<String> {
        self.git().and_then(|g| g.remote_url())
    }

    /// Everything the switcher shows. Never fails: what went wrong is in
    /// the status.
    pub fn status(&self) -> GithubStatus {
        let remote = self.remote();
        let parsed = remote.as_deref().and_then(parse_remote);
        let mut status = GithubStatus {
            folder: self.folder.clone(),
            gh: self.gh.version().map_err(|e| e.to_string()),
            accounts: Vec::new(),
            choice: None,
            problem: None,
            remote: remote.clone(),
            ssh: parsed.as_ref().is_some_and(|r| r.ssh),
        };
        if status.gh.is_err() {
            return status;
        }
        match self.gh.accounts() {
            Ok(a) => status.accounts = a,
            Err(e) => {
                status.problem = Some(e.to_string());
                return status;
            }
        }
        let bound = match self.bindings.get(&self.folder) {
            Ok(b) => b,
            Err(e) => {
                status.problem = Some(e.to_string());
                return status;
            }
        };
        let host = parsed.map(|r| r.host);
        match choose(&status.accounts, bound, host.as_deref()) {
            Ok(c) => status.choice = c,
            Err(e) => status.problem = Some(e.to_string()),
        }
        status
    }

    /// Make the folder use `account`, or (`None`) drop its own binding.
    pub fn bind(&self, account: Option<&Account>) -> Result<(), AppError> {
        let binding = account.map(|a| Binding {
            host: a.host.clone(),
            login: a.login.clone(),
        });
        Ok(self.bindings.set(&self.folder, binding)?)
    }

    /// Make `account` gh's active account on its host, for the whole
    /// computer (`gh auth switch`).
    pub fn make_default(&self, account: &Account) -> Result<(), AppError> {
        Ok(self.gh.switch(account)?)
    }

    /// Set the repository's commit identity from the folder's account: its
    /// name and no-reply address. Returns them.
    pub fn set_identity(&self) -> Result<(String, String), AppError> {
        let git = self.git().ok_or_else(|| {
            AppError::Invalid(format!("{} is not a git repository", self.folder.display()))
        })?;
        let Some((choice, env)) = self.env()? else {
            return Err(AppError::Invalid(
                "no GitHub account to take it from".into(),
            ));
        };
        let user = self.gh.api_user(&env)?;
        let (name, email) = user.commit_identity(&choice.account.host);
        git.set_identity(&name, &email)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok((name, email))
    }

    /// The account the folder uses and the environment to act as it, for
    /// git, gh and terminals. `None` without gh or an account; an error
    /// when the folder's binding cannot be honoured.
    pub fn env(&self) -> Result<Option<(Choice, AccountEnv)>, AppError> {
        let remote = self.remote();
        Ok(env_for_folder(
            &self.gh,
            &self.bindings,
            &self.folder,
            remote.as_deref(),
        )?)
    }
}

/// How many repositories, pull requests or issues one list asks for.
const LIST_LIMIT: usize = 100;

/// A folder's pull requests or issues as last fetched, kept in its cache
/// (`.monk/cache/github/`, or the project's state folder) so the pane
/// shows them without the network until the user refreshes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct WorkList {
    /// `owner/name`.
    pub repo: String,
    /// Pull requests or issues.
    pub kind: Kind,
    /// When they were fetched (seconds since 1970).
    pub fetched: u64,
    /// The open ones, newest first.
    pub items: Vec<Item>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A clone's URL: SSH when the account's gh uses SSH, else HTTPS.
fn clone_url(account: &Account, repo: &str) -> String {
    if account.git_protocol == "ssh" {
        format!("git@{}:{repo}.git", account.host)
    } else {
        format!("https://{}/{repo}.git", account.host)
    }
}

impl Github {
    /// The folder's account and its environment, or why there is none.
    fn need_env(&self) -> Result<(Choice, AccountEnv), AppError> {
        self.env()?.ok_or_else(|| {
            AppError::Invalid(
                "no GitHub account: sign in with `gh auth login` (GitHub > Add account)".into(),
            )
        })
    }

    /// gh acting as `env`'s account, with git's helper for the git it runs.
    fn gh_as(&self, env: &AccountEnv) -> Gh {
        self.gh
            .clone()
            .with_env(monk_git::credential_env(&os_vars(env)))
    }

    /// git in `dir`, acting as `env`'s account.
    fn git_as(&self, dir: &Path, env: &AccountEnv) -> Git {
        Git::new(dir, &self.git_bin).with_env(os_vars(env))
    }

    /// The folder's GitHub repository, `owner/name`, from its remote.
    pub fn repo(&self) -> Option<String> {
        self.remote()
            .as_deref()
            .and_then(parse_remote)
            .and_then(|r| r.repo)
    }

    /// The repositories of `owner`, or of the folder's account.
    pub fn repos(&self, owner: Option<&str>) -> Result<Vec<Repo>, AppError> {
        let (_, env) = self.need_env()?;
        Ok(self.gh.repos(&env, owner, LIST_LIMIT)?)
    }

    /// Clone `repo` (`owner/name`) into a new folder `name` in `parent`, as
    /// the folder's account. A clone of a folder bound to an account is
    /// bound to it too. Returns the new folder.
    pub fn clone_repo(&self, repo: &str, parent: &Path) -> Result<PathBuf, AppError> {
        if !valid_repo(repo) {
            return Err(AppError::Invalid(format!(
                "`{repo}` is not a repository: write owner/name"
            )));
        }
        let (choice, env) = self.need_env()?;
        let name = repo.rsplit('/').next().unwrap_or(repo);
        let dest = parent.join(name);
        self.git_as(parent, &env)
            .clone_into(&clone_url(&choice.account, repo), &dest)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        if matches!(choice.source, Source::Bound(_)) {
            let dest = dest.canonicalize().unwrap_or_else(|_| dest.clone());
            self.bindings.set(
                &dest,
                Some(Binding {
                    host: choice.account.host.clone(),
                    login: choice.account.login.clone(),
                }),
            )?;
        }
        Ok(dest)
    }

    /// Put the folder on GitHub as a new repository `name`: start git if
    /// it is not on, make a first commit if there is none, create the
    /// repository as the folder's account (`gh repo create`, remote
    /// `origin`), then push. Refused when the folder already has a remote.
    /// Returns the repository's page.
    pub fn publish(&self, name: &str, private: bool) -> Result<String, AppError> {
        let (_, env) = self.need_env()?;
        let git = self.git_as(&self.folder, &env);
        let invalid = |e: monk_git::GitError| AppError::Invalid(e.to_string());
        if git.is_repo() {
            if let Some(url) = git.remote_url() {
                return Err(AppError::Invalid(format!(
                    "this folder already has a remote ({url})"
                )));
            }
        } else {
            git.init().map_err(invalid)?;
        }
        if !git.has_commits() {
            git.commit_all(Some("First commit")).map_err(invalid)?;
        }
        let url = self
            .gh_as(&env)
            .create_repo(&env, name, private, &self.folder)?;
        git.push_new("origin").map_err(invalid)?;
        Ok(url)
    }

    /// The folder's open pull requests or issues, fetched now, and saved
    /// in `cache` (a folder) for [`Github::cached_work`].
    pub fn fetch_work(&self, kind: Kind, cache: &Path) -> Result<WorkList, AppError> {
        let repo = self.repo().ok_or_else(|| {
            AppError::Invalid("this folder has no GitHub remote: publish it, or add one".into())
        })?;
        let (_, env) = self.need_env()?;
        let list = WorkList {
            items: self.gh.items(&env, &repo, kind, LIST_LIMIT)?,
            repo,
            kind,
            fetched: now_secs(),
        };
        let file = work_file(cache, &list.repo, kind);
        let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", file.display()));
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let json =
            serde_json::to_vec_pretty(&list).map_err(|e| AppError::Invalid(e.to_string()))?;
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(io)?;
        std::fs::rename(&tmp, &file).map_err(io)?;
        Ok(list)
    }

    /// The pull requests or issues last fetched for the folder's repository.
    pub fn cached_work(&self, kind: Kind, cache: &Path) -> Option<WorkList> {
        let repo = self.repo()?;
        let bytes = std::fs::read(work_file(cache, &repo, kind)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Pull request or issue `number` of the folder's repository, with its
    /// comments.
    pub fn thread(&self, kind: Kind, number: u64) -> Result<(String, Thread), AppError> {
        let repo = self
            .repo()
            .ok_or_else(|| AppError::Invalid("this folder has no GitHub remote".into()))?;
        let (_, env) = self.need_env()?;
        let thread = self.gh.thread(&env, &repo, kind, number)?;
        Ok((repo, thread))
    }

    /// Check out pull request `number`. Only in a project: in a vault git
    /// never writes the files (docs/adr/0010), Monk does, after review.
    pub fn checkout_pr(&self, number: u64, project: bool) -> Result<(), AppError> {
        if !project {
            return Err(AppError::Invalid(
                "a pull request is checked out only in a project: in a vault only Monk writes files, after you review them (ADR 0010)".into(),
            ));
        }
        let (_, env) = self.need_env()?;
        Ok(self.gh_as(&env).checkout_pr(&env, &self.folder, number)?)
    }
}

/// `env`'s variables, for `Git::with_env`.
fn os_vars(env: &AccountEnv) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    env.vars()
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect()
}

/// `<cache>/github/<owner>_<name>.<prs|issues>.json`.
fn work_file(cache: &Path, repo: &str, kind: Kind) -> PathBuf {
    let what = match kind {
        Kind::Pr => "prs",
        Kind::Issue => "issues",
    };
    cache
        .join("github")
        .join(format!("{}.{what}.json", repo.replace('/', "_")))
}

impl App {
    /// Where the GitHub pane keeps what it fetched.
    pub fn github_cache(&self) -> PathBuf {
        self.state_dir().join("cache")
    }

    /// The note a pull request or an issue becomes, for review: new, or
    /// (when a note already has `github: owner/name#N`) that note brought
    /// up to date.
    pub fn plan_github_note(
        &self,
        repo: &str,
        kind: Kind,
        thread: &Thread,
    ) -> Result<crate::research::Plan, AppError> {
        let key = format!("{repo}#{}", thread.number);
        let existing = self
            .notes()
            .iter()
            .find(|n| n.frontmatter.get("github").and_then(|v| v.as_str()) == Some(&key))
            .map(|n| n.path.clone());
        let path = existing.unwrap_or_else(|| monk_github::note::note_path(repo, thread));
        let base_hash = self.vault.read_text(&path).ok().map(|(_, h)| h);
        let what = if base_hash.is_some() {
            "update"
        } else {
            "a new note"
        };
        let op = FileOp::Put {
            path: path.clone(),
            base_hash,
            content: monk_github::note::note_text(repo, kind, thread).into_bytes(),
        };
        Ok(self.plan_of(
            format!("Import {key}"),
            format!("{} {}, {what}: {path}", kind.noun(), thread.number),
            vec![op],
            Vec::new(),
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A fake gh signed in to two accounts.
    #[allow(clippy::unwrap_used)]
    fn fake_gh(dir: &Path) -> PathBuf {
        let bin = dir.join("gh");
        fs::write(
            &bin,
            r#"#!/bin/sh
case "$1 $2" in
  "--version ") echo "gh version 9.9.9 (fake)";;
  "auth status") echo '{"hosts":{"github.com":[
    {"active":true,"host":"github.com","login":"me","scopes":"repo","state":"success","tokenSource":"keyring"},
    {"active":false,"host":"github.com","login":"work","scopes":"repo","state":"success","tokenSource":"keyring"}]}}';;
  "auth token") echo "tok-$6";;
  *) exit 1;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    #[test]
    fn switching_a_folder_changes_its_account_and_environment() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("vault");
        fs::create_dir(&folder).unwrap();
        let gh = Github::new(
            &folder,
            &fake_gh(dir.path()),
            Path::new("git"),
            Bindings::new(dir.path().join("github.toml")),
        );
        let s = gh.status();
        assert_eq!(s.gh.as_deref(), Ok("gh version 9.9.9 (fake)"));
        assert_eq!(s.accounts.len(), 2);
        assert_eq!(s.chip(), "@me");
        assert!(s.problem.is_none() && s.remote.is_none());

        let work = s.accounts.iter().find(|a| a.login == "work").unwrap();
        gh.bind(Some(work)).unwrap();
        assert_eq!(gh.status().chip(), "@work");
        let (_, env) = gh.env().unwrap().unwrap();
        assert!(env.vars().contains(&("GH_TOKEN", "tok-work")));

        gh.bind(None).unwrap();
        assert_eq!(gh.status().chip(), "@me");
    }

    #[test]
    fn without_gh_the_status_says_how_to_get_it() {
        let dir = tempfile::tempdir().unwrap();
        let gh = Github::new(
            dir.path(),
            &dir.path().join("no-gh"),
            Path::new("git"),
            Bindings::new(dir.path().join("github.toml")),
        );
        let s = gh.status();
        assert_eq!(s.chip(), "");
        assert!(s.gh.unwrap_err().contains("cli.github.com"));
        assert!(gh.env().unwrap().is_none());
    }

    /// Run git in `dir`, for setting up a test repository.
    #[allow(clippy::unwrap_used)]
    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn publishing_makes_a_repository_and_pushes_to_it() {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipping: git is not installed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("remote.git");
        git(dir.path(), &["init", "--quiet", "--bare", "remote.git"]);
        // A gh whose `repo create` adds the bare repository as origin.
        let bin = dir.path().join("gh-publish");
        fs::write(
            &bin,
            format!(
                r#"#!/bin/sh
case "$1 $2" in
  "auth status") echo '{{"hosts":{{"github.com":[{{"active":true,"host":"github.com","login":"me","state":"success","tokenSource":"keyring"}}]}}}}';;
  "auth token") echo "tok-$6";;
  "repo create") git -C "$6" remote add origin '{bare}' && echo "https://github.com/me/$3";;
  *) exit 1;;
esac
"#,
                bare = bare.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let folder = dir.path().join("notes");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("A.md"), "a\n").unwrap();
        let gh = Github::new(
            &folder,
            &bin,
            Path::new("git"),
            Bindings::new(dir.path().join("github.toml")),
        );
        let url = gh.publish("notes", true).unwrap();
        assert_eq!(url, "https://github.com/me/notes");
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&bare)
            .args(["log", "--oneline", "--all"])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("First commit"));
        // Again: it already has a remote.
        assert!(
            gh.publish("notes", true)
                .unwrap_err()
                .to_string()
                .contains("already has a remote")
        );
        assert_eq!(gh.repo(), None, "a local remote is not a GitHub repository");
        // A pull request is checked out only in a project.
        let e = gh.checkout_pr(1, false).unwrap_err().to_string();
        assert!(e.contains("only in a project"), "{e}");
    }

    #[test]
    fn clones_use_the_account_protocol() {
        let mut a = Account {
            host: "github.com".into(),
            login: "me".into(),
            active: true,
            scopes: Vec::new(),
            state: "success".into(),
            git_protocol: "https".into(),
            token_source: "keyring".into(),
        };
        assert_eq!(clone_url(&a, "me/notes"), "https://github.com/me/notes.git");
        a.git_protocol = "ssh".into();
        assert_eq!(clone_url(&a, "me/notes"), "git@github.com:me/notes.git");
        assert_eq!(
            work_file(Path::new("/c"), "me/notes", Kind::Pr),
            Path::new("/c/github/me_notes.prs.json")
        );
    }
}
