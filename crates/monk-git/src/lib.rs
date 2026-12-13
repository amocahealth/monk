//! Built-in git for a vault (docs/adr/0010), driving the `git` program.
//!
//! Commits only write `.git/`, so they may run on a schedule. A pull never
//! lets git touch the working tree: [`Git::plan_pull`] computes the merge
//! with `git merge-tree` and turns it into [`FileOp`]s, which
//! [`Git::apply_pull`] writes through `monk_vault::edit` (hash-checked,
//! atomic, history first, deletions into `.trash/`) before recording the
//! merge with `commit-tree` and `update-ref`. A file both sides changed
//! keeps the local version; the other side lands next to it as a conflict
//! copy that `monk conflicts` resolves.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use monk_vault::{Applied, EditError, FileOp, Vault};

/// Paths git must never track in a vault: the trash, Monk's local state
/// and its temp files. Written to `.git/info/exclude`, so they hold for
/// vaults whose `.monk/.gitignore` predates them.
const EXCLUDES: &[&str] = &[
    ".trash/",
    ".monk/graph/",
    // Mission stores (docs/missions.md); like the harness graph, local.
    ".monk/missions/*/graph/",
    ".monk/history/",
    ".monk/views/",
    ".monk/site/",
    ".monk/exports/",
    ".monk/app.lock",
    ".monk/trash.jsonl",
    ".monk/*.env",
    // A running `relate serve`'s port and password.
    ".monk/*.serve.json*",
    ".monk/workspace.json",
    ".monk/*.tmp",
    "*.monk-tmp",
];

/// Identity for commits when the user has none configured.
const FALLBACK_IDENTITY: [&str; 4] = ["-c", "user.name=Monk", "-c", "user.email=monk@localhost"];

/// Why a git operation failed.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// The `git` program could not be started.
    #[error("cannot run {bin}: {source} (install git, or set [git] bin)")]
    Spawn {
        /// The program, as configured.
        bin: String,
        /// The I/O error.
        source: std::io::Error,
    },
    /// git ran and exited with an error.
    #[error("git {args} failed: {stderr}")]
    Failed {
        /// The first two arguments given to git, e.g. `rev-parse HEAD`.
        args: String,
        /// What git printed on stderr, or its exit status.
        stderr: String,
    },
    /// The operation cannot go ahead as things are; nothing was written.
    #[error("{0}")]
    Refused(String),
    /// Writing a pulled file into the vault failed.
    #[error(transparent)]
    Edit(#[from] EditError),
}

/// One commit, newest first in [`Git::log`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// The full commit hash.
    pub id: String,
    /// Seconds since the Unix epoch.
    pub at: i64,
    /// The author's name.
    pub author: String,
    /// The first line of the message.
    pub subject: String,
}

/// `git status`, reduced to what Monk shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Upstream branch, e.g. `origin/main`.
    pub upstream: Option<String>,
    /// Commits on the branch that the upstream lacks.
    pub ahead: u32,
    /// Commits on the upstream that the branch lacks.
    pub behind: u32,
    /// Uncommitted changes: two-letter porcelain code and path.
    pub changes: Vec<(String, String)>,
}

/// What a pull brings in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullKind {
    /// The upstream has nothing this branch lacks.
    UpToDate,
    /// Only the upstream moved: no merge commit.
    FastForward,
    /// Both moved: a merge commit with two parents.
    Merge,
}

/// One incoming file.
#[derive(Debug, Clone)]
pub struct Incoming {
    /// Vault-relative path.
    pub path: String,
    /// `A` added, `M` modified, `D` deleted.
    pub status: char,
    /// Lines added and removed; `None` for binary files.
    pub lines: Option<(u32, u32)>,
    /// The write that brings it in.
    pub op: FileOp,
}

/// A file both sides changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullConflict {
    /// Vault-relative path.
    pub path: String,
    /// Where the upstream's version goes, if it has one and the local
    /// version is kept.
    pub copy: Option<String>,
    /// What happens, for the user.
    pub note: String,
}

/// A reviewed pull: nothing is written until [`Git::apply_pull`].
#[derive(Debug, Clone)]
pub struct PullPlan {
    /// Up to date, fast-forward or merge.
    pub kind: PullKind,
    /// Upstream branch, e.g. `origin/main`.
    pub upstream: String,
    /// HEAD when the pull was planned; applying refuses if it moved.
    pub head: String,
    /// The upstream's commit when the pull was planned; applying refuses
    /// if it moved.
    pub theirs: String,
    /// Files the upstream changed that only it changed.
    pub incoming: Vec<Incoming>,
    /// Files both sides changed.
    pub conflicts: Vec<PullConflict>,
    /// Writes for the conflicts (conflict copies, restored files).
    pub conflict_ops: Vec<FileOp>,
}

/// What [`Git::apply_pull`] did.
#[derive(Debug, Clone, Default)]
pub struct PullOutcome {
    /// Files written.
    pub written: usize,
    /// Files not written, and why. When any is here, no merge was recorded.
    pub skipped: Vec<(String, String)>,
    /// The new HEAD, if the pull was recorded.
    pub head: Option<String>,
}

/// Environment variables that make git sign in over HTTPS with a token
/// (docs/adr/0036): `MONK_GIT_HOST` names the host, `MONK_GIT_TOKEN` holds
/// the token. `monk-github` sets them for a GitHub account.
pub const TOKEN_HOST_VAR: &str = "MONK_GIT_HOST";
/// See [`TOKEN_HOST_VAR`].
pub const TOKEN_VAR: &str = "MONK_GIT_TOKEN";

/// The credential helper given for [`TOKEN_HOST_VAR`]'s host: it answers
/// git's `get` with the token from the environment, so the token is never
/// on a command line, and ignores `store` and `erase`.
const TOKEN_HELPER: &str = "!f() { test \"$1\" = get || exit 0; echo username=x-access-token; echo \"password=$MONK_GIT_TOKEN\"; }; f";

/// Extra environment for git, e.g. a GitHub account's. Its `Debug` shows
/// only the names, since values may be tokens.
#[derive(Clone, Default)]
struct Env(Vec<(OsString, OsString)>);

impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(k, _)| k))
            .finish()
    }
}

/// `-c` options that make git use [`TOKEN_HELPER`] (and only it) for
/// `https://<host>`, when the environment names a host. Empty otherwise.
pub fn credential_args(env: &[(OsString, OsString)]) -> Vec<String> {
    let Some(host) = env
        .iter()
        .find(|(k, _)| k == TOKEN_HOST_VAR)
        .and_then(|(_, v)| v.to_str())
        .filter(|h| {
            !h.is_empty()
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b))
        })
    else {
        return Vec::new();
    };
    let key = format!("credential.https://{host}.helper");
    vec![
        "-c".into(),
        // An empty helper drops the ones configured before it, for this host.
        format!("{key}="),
        "-c".into(),
        format!("{key}={TOKEN_HELPER}"),
    ]
}

/// The same helper as [`credential_args`], as environment variables
/// (`GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`, `GIT_CONFIG_VALUE_<n>`), for
/// git run by another program: `gh`, or a shell in a terminal. Empty when
/// the environment names no host.
pub fn credential_env(env: &[(OsString, OsString)]) -> Vec<(String, String)> {
    let args = credential_args(env);
    let pairs: Vec<(String, String)> = args
        .iter()
        .filter(|a| *a != "-c")
        .filter_map(|a| a.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    if pairs.is_empty() {
        return Vec::new();
    }
    let mut out = vec![("GIT_CONFIG_COUNT".to_owned(), pairs.len().to_string())];
    for (i, (k, v)) in pairs.into_iter().enumerate() {
        out.push((format!("GIT_CONFIG_KEY_{i}"), k));
        out.push((format!("GIT_CONFIG_VALUE_{i}"), v));
    }
    out
}

/// The `git` program, run in a vault.
#[derive(Debug, Clone)]
pub struct Git {
    root: PathBuf,
    bin: PathBuf,
    env: Env,
}

impl Git {
    /// Run `bin` (a name on `PATH` or a path) in the vault at `root`.
    pub fn new(root: impl Into<PathBuf>, bin: impl Into<PathBuf>) -> Self {
        Git {
            root: root.into(),
            bin: bin.into(),
            env: Env::default(),
        }
    }

    /// Run git with these environment variables too. With
    /// [`TOKEN_HOST_VAR`] and [`TOKEN_VAR`] among them, fetches and pushes
    /// to that host sign in with the token (docs/adr/0036).
    pub fn with_env<K, V>(mut self, env: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: Into<OsString>,
        V: Into<OsString>,
    {
        self.env
            .0
            .extend(env.into_iter().map(|(k, v)| (k.into(), v.into())));
        self
    }

    /// Clone `url` into `dest`, a folder that must not exist yet (git
    /// refuses a folder with files in it). Runs in this `Git`'s root, which
    /// need not be a repository.
    pub fn clone_into(&self, url: &str, dest: &Path) -> Result<(), GitError> {
        if dest.exists() {
            return Err(GitError::Refused(format!(
                "{} already exists",
                dest.display()
            )));
        }
        self.text(&["clone", "--", url, utf8(dest)?]).map(drop)
    }

    /// Add a working tree at `path` (outside the repository) on a new
    /// branch `branch` from HEAD, so another program (an agent) can change
    /// files without touching this one (docs/terminal.md).
    pub fn worktree_add(&self, path: &Path, branch: &str) -> Result<(), GitError> {
        let path = utf8(path)?;
        self.text(&["worktree", "add", "--quiet", "-b", branch, path])?;
        Ok(())
    }

    /// Remove the working tree at `path`. git refuses while it has
    /// uncommitted changes; its branch stays.
    pub fn worktree_remove(&self, path: &Path) -> Result<(), GitError> {
        self.text(&["worktree", "remove", utf8(path)?])?;
        Ok(())
    }

    /// The working trees: path and branch (`None` when detached), this one
    /// first.
    pub fn worktrees(&self) -> Result<Vec<(PathBuf, Option<String>)>, GitError> {
        let out = self.text(&["worktree", "list", "--porcelain"])?;
        let mut trees = Vec::new();
        for block in out.split("\n\n") {
            let mut path = None;
            let mut branch = None;
            for line in block.lines() {
                if let Some(p) = line.strip_prefix("worktree ") {
                    path = Some(PathBuf::from(p));
                } else if let Some(b) = line.strip_prefix("branch ") {
                    branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_owned());
                }
            }
            if let Some(p) = path {
                trees.push((p, branch));
            }
        }
        Ok(trees)
    }

    /// Set this repository's own commit identity (`git config --local
    /// user.name` and `user.email`); only `.git/config` changes.
    pub fn set_identity(&self, name: &str, email: &str) -> Result<(), GitError> {
        self.text(&["config", "--local", "user.name", name])?;
        self.text(&["config", "--local", "user.email", email])?;
        Ok(())
    }

    /// The URL of the remote the branch pushes to: its upstream's remote,
    /// else `origin`. `None` without one.
    pub fn remote_url(&self) -> Option<String> {
        let remote = self
            .text(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
            .ok()
            .and_then(|u| u.trim().split_once('/').map(|(r, _)| r.to_owned()))
            .unwrap_or_else(|| "origin".to_owned());
        self.text(&["remote", "get-url", &remote])
            .ok()
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty())
    }

    /// The vault root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `git --version`.
    pub fn version(&self) -> Result<String, GitError> {
        Ok(self.text(&["--version"])?.trim().to_owned())
    }

    /// Whether the vault root is the top level of a repository.
    pub fn is_repo(&self) -> bool {
        let Ok(top) = self.text(&["rev-parse", "--show-toplevel"]) else {
            return false;
        };
        match (
            Path::new(top.trim()).canonicalize(),
            self.root.canonicalize(),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    /// Make the vault a repository (if it is not one) and exclude what git
    /// must never track. Returns whether a repository was created.
    pub fn init(&self) -> Result<bool, GitError> {
        let created = if self.is_repo() {
            false
        } else {
            if self.text(&["rev-parse", "--git-dir"]).is_ok() {
                return Err(GitError::Refused(format!(
                    "{} is inside another repository; Monk only manages a repository whose top level is the vault",
                    self.root.display()
                )));
            }
            self.text(&["init", "--quiet"])?;
            true
        };
        self.ensure_excludes()?;
        Ok(created)
    }

    /// Add `EXCLUDES` to `.git/info/exclude`.
    pub fn ensure_excludes(&self) -> Result<(), GitError> {
        let rel = self.text(&["rev-parse", "--git-path", "info/exclude"])?;
        let path = self.root.join(rel.trim());
        let old = fs::read_to_string(&path).unwrap_or_default();
        let have: HashSet<&str> = old.lines().map(str::trim).collect();
        let missing: Vec<&str> = EXCLUDES
            .iter()
            .copied()
            .filter(|e| !have.contains(e))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let mut text = old.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("# Monk: the trash and local state (docs/adr/0010)\n");
        for e in missing {
            text.push_str(e);
            text.push('\n');
        }
        let io = |source| GitError::Failed {
            args: "info/exclude".into(),
            stderr: format!("cannot write {}: {source}", path.display()),
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io)?;
        }
        fs::write(&path, text).map_err(io)
    }

    /// Branch, upstream and uncommitted changes.
    pub fn status(&self) -> Result<Status, GitError> {
        let out = self.text(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--untracked-files=all",
        ])?;
        let mut status = Status::default();
        let mut entries = out.split('\0').filter(|e| !e.is_empty());
        while let Some(entry) = entries.next() {
            if let Some(head) = entry.strip_prefix("## ") {
                parse_branch_line(head, &mut status);
                continue;
            }
            let (code, path) = entry.split_at(entry.len().min(3));
            let code = code.trim_end().to_owned();
            if code.starts_with('R') || code.starts_with('C') {
                entries.next(); // the old path
            }
            status.changes.push((code, path.to_owned()));
        }
        Ok(status)
    }

    /// Commit every change in the vault. `None` if there was nothing to
    /// commit. The default message lists the changed files.
    pub fn commit_all(&self, message: Option<&str>) -> Result<Option<Commit>, GitError> {
        self.ensure_excludes()?;
        self.text(&["add", "--all"])?;
        let staged = self.text(&["diff", "--cached", "--name-only", "-z"])?;
        let files: Vec<&str> = staged.split('\0').filter(|f| !f.is_empty()).collect();
        if files.is_empty() {
            return Ok(None);
        }
        let message = match message {
            Some(m) => m.to_owned(),
            None => default_message(&files),
        };
        let mut args: Vec<&str> = self.identity();
        args.extend(["commit", "--quiet", "--no-verify", "-m", &message]);
        self.text(&args)?;
        Ok(self.log(None, 1)?.into_iter().next())
    }

    /// Commits, newest first; with `path`, those that changed that file
    /// (following renames).
    pub fn log(&self, path: Option<&str>, limit: usize) -> Result<Vec<Commit>, GitError> {
        if self
            .text(&["rev-parse", "--verify", "--quiet", "HEAD"])
            .is_err()
        {
            return Ok(Vec::new()); // no commits yet
        }
        let n = format!("-n{limit}");
        let mut args = vec!["log", &n, "-z", "--format=%H%x1f%at%x1f%an%x1f%s"];
        if let Some(p) = path {
            args.extend(["--follow", "--", p]);
        }
        Ok(self
            .text(&args)?
            .split('\0')
            .filter_map(|rec| {
                let mut f = rec.trim_start_matches('\n').splitn(4, '\x1f');
                Some(Commit {
                    id: f.next()?.to_owned(),
                    at: f.next()?.parse().ok()?,
                    author: f.next()?.to_owned(),
                    subject: f.next().unwrap_or_default().to_owned(),
                })
            })
            .collect())
    }

    /// The commit a user means by `rev` (a hash prefix, `HEAD~2`, ...).
    pub fn resolve(&self, rev: &str) -> Result<String, GitError> {
        if rev.starts_with('-') {
            return Err(GitError::Refused(format!("{rev:?} is not a revision")));
        }
        let spec = format!("{rev}^{{commit}}");
        self.text(&["rev-parse", "--verify", "--quiet", &spec])
            .map(|s| s.trim().to_owned())
            .map_err(|_| GitError::Refused(format!("no commit {rev:?}")))
    }

    /// A file as it was in `rev`, as git would check it out (line endings
    /// and filters applied). `None` if it did not exist there.
    pub fn file_at(&self, rev: &str, path: &str) -> Result<Option<Vec<u8>>, GitError> {
        let spec = format!("{rev}:{path}");
        let out = self.output(&["cat-file", "--filters", &spec])?;
        Ok(out.status.success().then_some(out.stdout))
    }

    /// `git fetch` from the upstream's remote.
    pub fn fetch(&self) -> Result<(), GitError> {
        self.upstream()?;
        self.text(&["fetch", "--quiet"])?;
        Ok(())
    }

    /// `git push` to the upstream.
    pub fn push(&self) -> Result<(), GitError> {
        self.upstream()?;
        self.text(&["push", "--quiet"])?;
        Ok(())
    }

    /// Push the current branch to `remote` for the first time and make it
    /// the branch's upstream (`git push -u <remote> HEAD`).
    pub fn push_new(&self, remote: &str) -> Result<(), GitError> {
        if remote.starts_with('-') {
            return Err(GitError::Refused(format!("`{remote}` is not a remote")));
        }
        self.text(&["push", "--quiet", "-u", remote, "HEAD"])
            .map(drop)
    }

    /// Whether the repository has a commit yet.
    pub fn has_commits(&self) -> bool {
        self.text(&["rev-parse", "--verify", "--quiet", "HEAD"])
            .is_ok()
    }

    /// The current branch's upstream, e.g. `origin/main`.
    pub fn upstream(&self) -> Result<String, GitError> {
        self.text(&[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ])
        .map(|s| s.trim().to_owned())
        .map_err(|_| {
            GitError::Refused(
                "this branch has no upstream; push it once with `git push -u <remote> <branch>`"
                    .into(),
            )
        })
    }

    /// Plan bringing in the upstream (already fetched). Needs a clean
    /// working tree: commit first.
    pub fn plan_pull(&self, vault: &Vault) -> Result<PullPlan, GitError> {
        let status = self.status()?;
        if !status.changes.is_empty() {
            return Err(GitError::Refused(format!(
                "{} uncommitted change(s); commit them first (`monk git commit`, or `monk git sync` which does both)",
                status.changes.len()
            )));
        }
        let upstream = self.upstream()?;
        let head = self.resolve("HEAD")?;
        let theirs = self.resolve("@{upstream}")?;
        let mut plan = PullPlan {
            kind: PullKind::UpToDate,
            upstream,
            head,
            theirs,
            incoming: Vec::new(),
            conflicts: Vec::new(),
            conflict_ops: Vec::new(),
        };
        if self.is_ancestor(&plan.theirs, &plan.head)? {
            return Ok(plan);
        }
        let (tree, conflicted) = if self.is_ancestor(&plan.head, &plan.theirs)? {
            plan.kind = PullKind::FastForward;
            (format!("{}^{{tree}}", plan.theirs), Vec::new())
        } else {
            plan.kind = PullKind::Merge;
            self.merge_tree(&plan.head, &plan.theirs)?
        };
        let conflicted: HashSet<String> = conflicted.into_iter().collect();

        let numstat = self.numstat(&plan.head, &tree)?;
        let changed = self.text(&[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            &plan.head,
            &tree,
        ])?;
        let mut fields = changed.split('\0').filter(|f| !f.is_empty());
        let mut refused = Vec::new();
        while let (Some(code), Some(path)) = (fields.next(), fields.next()) {
            if conflicted.contains(path) {
                continue;
            }
            if !vault.may_sync(path) {
                refused.push(path.to_owned());
                continue;
            }
            let status = code.chars().next().unwrap_or('M');
            let op = match status {
                'D' => vault.plan_trash(path)?,
                _ => {
                    let content = self.file_at(&tree, path)?.ok_or_else(|| GitError::Failed {
                        args: format!("cat-file {tree}:{path}"),
                        stderr: "missing from the merged tree".into(),
                    })?;
                    let base_hash = disk_hash(&self.root.join(path));
                    if base_hash.as_deref() == Some(&monk_vault::history::hash_of(&content)) {
                        continue; // only the mode changed, or already there
                    }
                    FileOp::Put {
                        path: path.to_owned(),
                        base_hash,
                        content,
                    }
                }
            };
            plan.incoming.push(Incoming {
                path: path.to_owned(),
                status: if status == 'D' {
                    'D'
                } else if status == 'A' {
                    'A'
                } else {
                    'M'
                },
                lines: numstat.get(path).copied().flatten(),
                op,
            });
        }

        let mut conflicted: Vec<&String> = conflicted.iter().collect();
        conflicted.sort();
        let stamp = chrono::Local::now().format("%Y-%m-%d %H%M").to_string();
        let mut taken = HashSet::new();
        for path in conflicted {
            if !vault.may_sync(path) {
                refused.push(path.clone());
                continue;
            }
            let ours = self.file_at(&plan.head, path)?;
            let theirs = self.file_at(&plan.theirs, path)?;
            match (ours, theirs) {
                (Some(_), Some(content)) => {
                    let copy = copy_name(path, &plan.upstream, &stamp, |c| {
                        self.root.join(c).exists() || !taken.insert(c.to_owned())
                    });
                    plan.conflict_ops.push(FileOp::Put {
                        path: copy.clone(),
                        base_hash: None,
                        content,
                    });
                    plan.conflicts.push(PullConflict {
                        path: path.clone(),
                        note: format!("both changed it; theirs goes to {copy}"),
                        copy: Some(copy),
                    });
                }
                (None, Some(content)) => {
                    plan.conflict_ops.push(FileOp::Put {
                        path: path.clone(),
                        base_hash: None,
                        content,
                    });
                    plan.conflicts.push(PullConflict {
                        path: path.clone(),
                        copy: None,
                        note: "deleted here but changed there; their version comes back".into(),
                    });
                }
                (Some(_), None) => plan.conflicts.push(PullConflict {
                    path: path.clone(),
                    copy: None,
                    note: "changed here but deleted there; yours is kept".into(),
                }),
                (None, None) => {}
            }
        }
        if !refused.is_empty() {
            return Err(GitError::Refused(format!(
                "the upstream changes paths Monk does not write ({}); pull with git yourself",
                refused.join(", ")
            )));
        }
        Ok(plan)
    }

    /// Write a planned pull through the vault's reviewed edits, then record
    /// it (fast-forward or merge commit). If any file was skipped, nothing
    /// is recorded: run the pull again.
    pub fn apply_pull(&self, vault: &Vault, plan: &PullPlan) -> Result<PullOutcome, GitError> {
        let mut out = PullOutcome::default();
        if plan.kind == PullKind::UpToDate {
            return Ok(out);
        }
        if self.resolve("HEAD")? != plan.head || self.resolve("@{upstream}")? != plan.theirs {
            return Err(GitError::Refused(
                "the branch or its upstream moved since the pull was planned; run it again".into(),
            ));
        }
        let ops = plan
            .incoming
            .iter()
            .map(|i| (&i.path, &i.op))
            .chain(plan.conflict_ops.iter().map(|op| (op_path(op), op)));
        for (path, op) in ops {
            match vault.apply_op(op)? {
                Applied::Written => out.written += 1,
                Applied::Skipped(why) => out.skipped.push((path.clone(), why)),
            }
        }
        if !out.skipped.is_empty() {
            return Ok(out);
        }
        self.ensure_excludes()?;
        self.text(&["add", "--all"])?;
        let tree = self.text(&["write-tree"])?.trim().to_owned();
        let their_tree = self.resolve_tree(&plan.theirs)?;
        let new_head = if plan.kind == PullKind::FastForward && tree == their_tree {
            plan.theirs.clone()
        } else {
            let message = format!("monk: merge {}", plan.upstream);
            let mut args: Vec<&str> = self.identity();
            args.extend([
                "commit-tree",
                &tree,
                "-p",
                &plan.head,
                "-p",
                &plan.theirs,
                "-m",
                &message,
            ]);
            self.text(&args)?.trim().to_owned()
        };
        let reason = format!("monk: pull {}", plan.upstream);
        self.text(&["update-ref", "-m", &reason, "HEAD", &new_head, &plan.head])?;
        out.head = Some(new_head);
        Ok(out)
    }

    fn resolve_tree(&self, commit: &str) -> Result<String, GitError> {
        let spec = format!("{commit}^{{tree}}");
        Ok(self.text(&["rev-parse", &spec])?.trim().to_owned())
    }

    fn is_ancestor(&self, a: &str, b: &str) -> Result<bool, GitError> {
        let out = self.output(&["merge-base", "--is-ancestor", a, b])?;
        match out.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed(&["merge-base", "--is-ancestor"], &out)),
        }
    }

    /// The merged tree and the conflicted paths, without touching files.
    fn merge_tree(&self, ours: &str, theirs: &str) -> Result<(String, Vec<String>), GitError> {
        let args = [
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            ours,
            theirs,
        ];
        let out = self.output(&args)?;
        if !matches!(out.status.code(), Some(0 | 1)) {
            return Err(failed(&args, &out));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut parts = text.split('\0');
        let tree = parts.next().unwrap_or_default().trim().to_owned();
        let conflicted = parts
            .take_while(|p| !p.is_empty())
            .map(str::to_owned)
            .collect();
        Ok((tree, conflicted))
    }

    fn numstat(
        &self,
        from: &str,
        to: &str,
    ) -> Result<HashMap<String, Option<(u32, u32)>>, GitError> {
        let out = self.text(&[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--numstat",
            from,
            to,
        ])?;
        Ok(out
            .split('\0')
            .filter_map(|rec| {
                let mut f = rec.trim_start_matches('\n').splitn(3, '\t');
                let (add, del, path) = (f.next()?, f.next()?, f.next()?);
                Some((path.to_owned(), add.parse().ok().zip(del.parse().ok())))
            })
            .collect())
    }

    /// `-c user.name=… -c user.email=…` when the user has no identity.
    fn identity(&self) -> Vec<&'static str> {
        match self.text(&["config", "user.email"]) {
            Ok(e) if !e.trim().is_empty() => Vec::new(),
            _ => FALLBACK_IDENTITY.to_vec(),
        }
    }

    fn output(&self, args: &[&str]) -> Result<Output, GitError> {
        monk_core::process::no_console(&mut Command::new(&self.bin))
            .arg("-C")
            .arg(&self.root)
            .args(credential_args(&self.env.0))
            .args(args.iter().map(OsStr::new))
            .envs(self.env.0.iter().map(|(k, v)| (k, v)))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|source| GitError::Spawn {
                bin: self.bin.display().to_string(),
                source,
            })
    }

    fn text(&self, args: &[&str]) -> Result<String, GitError> {
        let out = self.output(args)?;
        if !out.status.success() {
            return Err(failed(args, &out));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

fn failed(args: &[&str], out: &Output) -> GitError {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    GitError::Failed {
        args: args.iter().take(2).copied().collect::<Vec<_>>().join(" "),
        stderr: if stderr.is_empty() {
            format!("exit status {}", out.status)
        } else {
            stderr
        },
    }
}

fn op_path(op: &FileOp) -> &String {
    match op {
        FileOp::Put { path, .. } | FileOp::Trash { path, .. } => path,
        FileOp::Move { from, .. } => from,
        FileOp::Restore { to, .. } => to,
    }
}

fn disk_hash(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|b| monk_vault::history::hash_of(&b))
}

/// `## main...origin/main [ahead 1, behind 2]`
fn parse_branch_line(line: &str, status: &mut Status) {
    let (names, counts) = match line.split_once(" [") {
        Some((n, c)) => (n, c.trim_end_matches(']')),
        None => (line, ""),
    };
    let (branch, upstream) = match names.split_once("...") {
        Some((b, u)) => (b, Some(u)),
        None => (names, None),
    };
    let branch = branch.strip_prefix("No commits yet on ").unwrap_or(branch);
    status.branch = (!branch.starts_with("HEAD (no branch)")).then(|| branch.to_owned());
    status.upstream = upstream.map(str::to_owned);
    for part in counts.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            status.ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            status.behind = n.parse().unwrap_or(0);
        }
    }
}

fn default_message(files: &[&str]) -> String {
    let mut m = match files {
        [one] => format!("monk: {one}"),
        _ => format!("monk: {} files changed", files.len()),
    };
    if files.len() > 1 {
        m.push('\n');
        for f in files.iter().take(30) {
            m.push_str("\n- ");
            m.push_str(f);
        }
        if files.len() > 30 {
            m.push_str(&format!("\n- … and {} more", files.len() - 30));
        }
    }
    m
}

/// `Notes/Plan.md` -> `Notes/Plan (conflicted copy origin-main 2026-12-08 1530).md`,
/// numbered if `taken`. `monk_vault::conflicts` recognizes the name.
fn copy_name(
    path: &str,
    upstream: &str,
    stamp: &str,
    mut taken: impl FnMut(&str) -> bool,
) -> String {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n),
        None => (String::new(), path),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let from = upstream.replace(['/', '(', ')'], "-");
    for n in 1.. {
        let label = match n {
            1 => format!("conflicted copy {from} {stamp}"),
            n => format!("conflicted copy {from} {stamp} {n}"),
        };
        let candidate = format!("{dir}{stem} ({label}){ext}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!("some name is free")
}

/// `path` as UTF-8 text, for an argument.
fn utf8(path: &Path) -> Result<&str, GitError> {
    path.to_str()
        .ok_or_else(|| GitError::Refused(format!("{} is not a UTF-8 path", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_branch_lines() {
        let mut s = Status::default();
        parse_branch_line("main...origin/main [ahead 1, behind 2]", &mut s);
        assert_eq!(
            (
                s.branch.as_deref(),
                s.upstream.as_deref(),
                s.ahead,
                s.behind
            ),
            (Some("main"), Some("origin/main"), 1, 2)
        );
        let mut s = Status::default();
        parse_branch_line("No commits yet on main", &mut s);
        assert_eq!((s.branch.as_deref(), s.upstream), (Some("main"), None));
    }

    #[test]
    fn conflict_copies_are_named_for_monk_conflicts() {
        let name = copy_name("Notes/Plan.md", "origin/main", "2026-12-08 1530", |_| false);
        assert_eq!(
            name,
            "Notes/Plan (conflicted copy origin-main 2026-12-08 1530).md"
        );
        assert_eq!(
            monk_vault::conflicts::original_of(&name).map(|o| o.0),
            Some("Notes/Plan.md".into())
        );
        let mut first = true;
        let second = copy_name("a.png", "o/m", "t", |_| std::mem::take(&mut first));
        assert_eq!(second, "a (conflicted copy o-m t 2).png");
    }

    #[test]
    fn messages_list_files() {
        assert_eq!(default_message(&["A.md"]), "monk: A.md");
        assert_eq!(
            default_message(&["A.md", "B.md"]),
            "monk: 2 files changed\n\n- A.md\n- B.md"
        );
    }
}
