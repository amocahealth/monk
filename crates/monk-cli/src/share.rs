//! Sync, conflicts, publishing and export (phase 5, docs/adr/0010):
//! argument handling and printing; the work is in `monk-git`,
//! `monk_vault::conflicts` and `monk-publish`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use monk_core::{Config, MONK_DIR};
use monk_git::{Git, PullKind, PullPlan};
use monk_graph::Relate;
use monk_publish::SiteOptions;
use monk_vault::{Applied, FileOp, Keep, Patch, Vault};

use crate::github::as_account;

use super::{
    GitCmd, KeepSide, named_note, open_in_browser, print_hunks, print_patches, reindex, slug,
};

/// The vault's repository. `write` commands also need `[git] enabled`.
fn repo(root: &Path, write: bool) -> Result<Git> {
    let cfg = Config::load(root)?.git;
    if write && !cfg.enabled {
        bail!("built-in git is off for this vault; `monk git init` turns it on (docs/adr/0010)");
    }
    let git = Git::new(root, &cfg.bin);
    if !git.is_repo() {
        bail!(
            "{} is not the top of a git repository; `monk git init` makes it one",
            root.display()
        );
    }
    Ok(git)
}

pub(crate) fn git_cmd(root: &Path, relate: &Relate, action: GitCmd) -> Result<()> {
    match action {
        GitCmd::Init => {
            let mut cfg = Config::load(root)?;
            let git = Git::new(root, &cfg.git.bin);
            let created = git.init()?;
            if !cfg.git.enabled {
                cfg.git.enabled = true;
                cfg.save(root)?;
            }
            println!(
                "{} {}; Monk may commit to it ([git] enabled = true)",
                if created {
                    "created a git repository in"
                } else {
                    "using the git repository in"
                },
                root.display()
            );
            println!(
                "`monk git commit` commits now; `monk watch` commits every {} min ([git] auto_commit_minutes)",
                cfg.git.auto_commit_minutes
            );
        }
        GitCmd::Status => {
            let s = repo(root, false)?.status()?;
            let branch = s.branch.as_deref().unwrap_or("(detached HEAD)");
            match &s.upstream {
                Some(u) => println!("{branch} -> {u}: {} ahead, {} behind", s.ahead, s.behind),
                None => println!("{branch} (no upstream)"),
            }
            if s.changes.is_empty() {
                println!("nothing to commit");
            }
            for (code, path) in &s.changes {
                println!("  {code:>2} {path}");
            }
        }
        GitCmd::Commit { message } => commit(&repo(root, true)?, message.as_deref())?,
        GitCmd::Log { note, limit } => {
            let git = repo(root, false)?;
            let path = match &note {
                Some(name) => Some(note_path(root, name)?),
                None => None,
            };
            let log = git.log(path.as_deref(), limit)?;
            if log.is_empty() {
                println!("no commits yet");
            }
            for c in log {
                println!(
                    "{}  {}  {:<12}  {}",
                    &c.id[..12],
                    super::when(c.at * 1000),
                    c.author.chars().take(12).collect::<String>(),
                    c.subject
                );
            }
        }
        GitCmd::Restore { note, rev, apply } => {
            git_restore(root, relate, &repo(root, false)?, &note, &rev, apply)?;
        }
        GitCmd::Pull { apply } => {
            let git = as_account(root, repo(root, true)?)?;
            git.fetch()?;
            pull(root, relate, &git, apply)?;
        }
        GitCmd::Push => {
            let git = as_account(root, repo(root, true)?)?;
            git.push()?;
            println!("pushed to {}", git.upstream()?);
        }
        GitCmd::Sync { apply } => {
            let git = as_account(root, repo(root, true)?)?;
            commit(&git, None)?;
            git.fetch()?;
            let pulled = pull(root, relate, &git, apply)?;
            if apply && pulled {
                git.push()?;
                println!("pushed to {}", git.upstream()?);
            }
        }
    }
    Ok(())
}

/// `monk watch`'s scheduled commits (`[git] auto_commit_minutes`).
pub(crate) struct AutoCommit {
    git: Git,
    pub every: Duration,
    push: bool,
}

impl AutoCommit {
    /// `None` unless built-in git is on, with a schedule, in a repository.
    pub(crate) fn new(root: &Path) -> Option<AutoCommit> {
        let cfg = Config::load(root).ok()?.git;
        if !cfg.enabled || cfg.auto_commit_minutes == 0 {
            return None;
        }
        let git = Git::new(root, &cfg.bin);
        if !git.is_repo() {
            eprintln!(
                "warning: [git] enabled, but the vault is not a repository; run `monk git init`"
            );
            return None;
        }
        println!(
            "git: committing every {} min{}",
            cfg.auto_commit_minutes,
            if cfg.auto_push { ", then pushing" } else { "" }
        );
        Some(AutoCommit {
            git,
            every: Duration::from_secs(u64::from(cfg.auto_commit_minutes) * 60),
            push: cfg.auto_push,
        })
    }

    /// Commit (and push) now; failures only warn.
    pub(crate) fn run(&self) {
        match self.git.commit_all(None) {
            Ok(Some(c)) => {
                println!("git: committed {}  {}", &c.id[..12], c.subject);
                if self.push {
                    // The folder's GitHub account, looked up at each push.
                    let pushed = as_account(self.git.root(), self.git.clone())
                        .and_then(|git| Ok(git.push()?));
                    if let Err(e) = pushed {
                        eprintln!("warning: git push failed ({e}); `monk git sync` pulls first");
                    }
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("warning: git commit failed: {e}"),
        }
    }
}

fn commit(git: &Git, message: Option<&str>) -> Result<()> {
    match git.commit_all(message)? {
        Some(c) => println!(
            "committed {}  {}",
            &c.id[..12],
            c.subject.lines().next().unwrap_or("")
        ),
        None => println!("nothing to commit"),
    }
    Ok(())
}

/// Show (and with `apply`, carry out) a pull. Returns whether the branch
/// now contains the upstream.
fn pull(root: &Path, relate: &Relate, git: &Git, apply: bool) -> Result<bool> {
    let vault = Vault::open(root)?;
    let plan = git.plan_pull(&vault)?;
    print_pull(&vault, &plan);
    if plan.kind == PullKind::UpToDate {
        return Ok(true);
    }
    if !apply {
        println!(
            "run again with --apply to write these changes (each replaced file is saved to the history first)"
        );
        return Ok(false);
    }
    let out = git.apply_pull(&vault, &plan)?;
    for (path, why) in &out.skipped {
        eprintln!("warning: skipped {path}: {why}");
    }
    println!("wrote {} file(s)", out.written);
    reindex(&vault, relate);
    match out.head {
        Some(head) => {
            println!("now at {}", &head[..12]);
            if !plan.conflicts.is_empty() {
                println!("`monk conflicts` lists the conflict copies to settle");
            }
            Ok(true)
        }
        None => {
            println!("the pull was not recorded; run `monk git sync --apply` to finish it");
            Ok(false)
        }
    }
}

fn print_pull(vault: &Vault, plan: &PullPlan) {
    let n = plan.incoming.len() + plan.conflicts.len();
    match plan.kind {
        PullKind::UpToDate => println!("up to date with {}", plan.upstream),
        PullKind::FastForward => println!("{} brings {n} change(s) (fast-forward)", plan.upstream),
        PullKind::Merge => println!("{} brings {n} change(s) (merge)", plan.upstream),
    }
    for i in &plan.incoming {
        let lines = match i.lines {
            Some((add, del)) => format!("+{add} -{del}"),
            None => "binary".into(),
        };
        println!("  {} {}  ({lines})", i.status, i.path);
        // The change itself, for a text file that is here and stays text.
        if let FileOp::Put {
            content,
            base_hash: Some(_),
            ..
        } = &i.op
            && let Ok(new) = std::str::from_utf8(content)
            && let Ok((old, _)) = vault.read_text(&i.path)
        {
            print_hunks(&monk_vault::diff::line_diff(&old, new));
        }
    }
    for c in &plan.conflicts {
        println!("  C {}: {}", c.path, c.note);
    }
}

fn git_restore(
    root: &Path,
    relate: &Relate,
    git: &Git,
    name: &str,
    rev: &str,
    apply: bool,
) -> Result<()> {
    let path = note_path(root, name)?;
    let commit = git.resolve(rev)?;
    let old = git
        .file_at(&commit, &path)?
        .with_context(|| format!("{path} did not exist in {}", &commit[..12]))?;
    let old = String::from_utf8(old).context("that version is not UTF-8 text")?;
    let vault = Vault::open(root)?;
    println!("restore {path} to its version in {}", &commit[..12]);
    let current = match vault.read_text(&path) {
        Ok((text, _)) => Some(text),
        Err(monk_vault::EditError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            None
        }
        Err(e) => return Err(e.into()),
    };
    let patch = match &current {
        Some(text) if *text == old => {
            println!("{path} already has this content");
            return Ok(());
        }
        Some(text) => {
            let patch = Patch::new(&path, text, old.clone());
            let lines = print_patches(std::slice::from_ref(&patch));
            println!("{lines} would change");
            Some(patch)
        }
        None => {
            println!("{path} does not exist; it would be created");
            None
        }
    };
    if !apply {
        println!("run again with --apply to write it (the current version is saved first)");
        return Ok(());
    }
    match &patch {
        Some(p) => match vault.apply_patch(p)? {
            Applied::Written => println!("restored {path}"),
            Applied::Skipped(why) => bail!("not restored: {why}"),
        },
        None => match vault.write_text(&path, None, &old)? {
            monk_vault::Saved::Written { .. } => println!("restored {path}"),
            monk_vault::Saved::Conflict { .. } => bail!("not restored: {path} exists now"),
        },
    }
    reindex(&vault, relate);
    Ok(())
}

/// A note's path: a note in the vault, else the path as given (a deleted
/// note), with `.md` added.
fn note_path(root: &Path, name: &str) -> Result<String> {
    let scan = Vault::open(root)?.scan()?;
    if let Ok(note) = named_note(&scan.notes, name) {
        return Ok(note.path.clone());
    }
    let rel = name.trim_start_matches("./").trim_start_matches('/');
    Ok(
        if rel.to_ascii_lowercase().ends_with(".md") || root.join(rel).is_file() {
            rel.to_owned()
        } else {
            format!("{rel}.md")
        },
    )
}

pub(crate) fn conflicts_list(root: &Path) -> Result<()> {
    let found = Vault::open(root)?.conflicts()?;
    if found.is_empty() {
        println!("no conflict copies");
        return Ok(());
    }
    for c in &found {
        let gone = if c.original_exists {
            ""
        } else {
            "  (original gone)"
        };
        println!("{}\n  copy of {} ({}){gone}", c.copy, c.original, c.source);
    }
    println!(
        "`monk conflicts resolve <COPY> --keep original|copy|both` settles one ({} found)",
        found.len()
    );
    Ok(())
}

pub(crate) fn conflicts_resolve(
    root: &Path,
    relate: &Relate,
    copy: &str,
    keep: KeepSide,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let keep = match keep {
        KeepSide::Original => Keep::Original,
        KeepSide::Copy => Keep::Copy,
        KeepSide::Both => Keep::Both,
    };
    let plan = vault.plan_resolve(copy, keep)?;
    print_patches(&plan.patches);
    for op in &plan.ops {
        match op {
            FileOp::Put { path, .. } => println!("replace {path} with the copy"),
            FileOp::Move { from, to, .. } => println!("move {from} -> {to}"),
            FileOp::Trash { path, trashed, .. } => {
                println!("trash {path} -> {}/{trashed}", monk_vault::TRASH_DIR);
            }
            FileOp::Restore { .. } => {}
        }
    }
    if !apply {
        println!("run again with --apply to write this (replaced versions go to the history)");
        return Ok(());
    }
    for p in &plan.patches {
        if let Applied::Skipped(why) = vault.apply_patch(p)? {
            bail!("not resolved: {}: {why}", p.path);
        }
    }
    for op in &plan.ops {
        if let Applied::Skipped(why) = vault.apply_op(op)? {
            bail!("not finished: {why}");
        }
    }
    println!("resolved {copy}");
    reindex(&vault, relate);
    Ok(())
}

pub(crate) fn publish(root: &Path, out: Option<PathBuf>, all: bool, open: bool) -> Result<()> {
    let cfg = Config::load(root)?.publish;
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let home = match cfg.home.trim() {
        "" => None,
        name => Some(
            named_note(&scan.notes, name)
                .context("[publish] home")?
                .id
                .clone(),
        ),
    };
    let title = match cfg.title.trim() {
        "" => root
            .canonicalize()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Notes".into()),
        t => t.to_owned(),
    };
    let site = monk_publish::build_site(&vault, &scan.notes, &SiteOptions { title, home, all })?;
    if site.pages.is_empty() {
        println!("no notes to publish: add `publish: true` to a note's properties (or use --all)");
        return Ok(());
    }
    let out = out.unwrap_or_else(|| root.join(&cfg.out));
    site.write(&out, root)?;
    println!(
        "published {} note(s) and {} attachment(s) to {}",
        site.pages.len(),
        site.assets.len(),
        out.display()
    );
    if site.hidden_links > 0 {
        println!(
            "{} link(s) point at notes that are not published and show as plain text",
            site.hidden_links
        );
    }
    println!("upload the folder to any static host (it loads nothing from elsewhere)");
    if open {
        open_in_browser(&out.join("index.html"));
    }
    Ok(())
}

pub(crate) fn export(
    root: &Path,
    relate: &monk_graph::Relate,
    name: &str,
    out: Option<PathBuf>,
    pdf: bool,
    open: bool,
    infographic: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let note = named_note(&scan.notes, name)?;
    // Cypher charts in the note read the graph, read-only.
    let graph = relate.clone().read_only();
    let opts = monk_publish::ExportOptions {
        graph: Some(&graph),
        clock: None,
    };
    let html = if infographic {
        monk_publish::export_infographic(&vault, &scan.notes, &note.id, &opts)?
    } else {
        monk_publish::export_note_with(&vault, &scan.notes, &note.id, &opts)?
    };
    let exports = root.join(MONK_DIR).join("exports");
    let ext = match (infographic, pdf) {
        (true, true) => "infographic.pdf",
        (true, false) => "infographic.html",
        (false, true) => "pdf",
        (false, false) => "html",
    };
    let dest = out.unwrap_or_else(|| exports.join(format!("{}.{ext}", slug(note.id.as_str()))));
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    if pdf {
        fs::create_dir_all(&exports)?;
        let page = exports.join(format!("{}.print.html", slug(note.id.as_str())));
        fs::write(&page, &html).with_context(|| format!("cannot write {}", page.display()))?;
        let printed = monk_publish::print_pdf(&page, &dest);
        let _ = fs::remove_file(&page);
        let browser = printed?;
        println!(
            "wrote {} (printed by {})",
            dest.display(),
            browser.display()
        );
    } else {
        fs::write(&dest, &html).with_context(|| format!("cannot write {}", dest.display()))?;
        println!("wrote {}", dest.display());
    }
    if open {
        open_in_browser(&dest);
    }
    Ok(())
}
