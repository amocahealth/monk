//! `monk github` (docs/github.md, docs/adr/0036): argument handling and
//! printing; the work is in `monk-github`.

use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use monk_app::github::{Github, Kind};
use monk_core::Config;
use monk_git::Git;
use monk_github::{Account, Binding, Bindings, Choice, Gh, GhError, Source, choose};

use crate::cli::GithubCmd;
use crate::setup::open_vault;

pub(crate) fn run(
    vault: Option<PathBuf>,
    folder: Option<PathBuf>,
    action: GithubCmd,
) -> Result<()> {
    // The vault's `[github] bin` when there is a vault; the folder named,
    // else the vault, else where we are.
    let opened = open_vault(vault).ok();
    let cfg = opened.as_ref().map(|v| v.1.clone()).unwrap_or_default();
    let folder = match folder {
        Some(f) => f,
        None => match &opened {
            Some((root, _)) => root.clone(),
            None => env::current_dir()?,
        },
    };
    let folder = folder
        .canonicalize()
        .with_context(|| format!("{}", folder.display()))?;
    let gh = Gh::new(&cfg.github.bin);
    let bindings = Bindings::in_data_dir();
    match action {
        GithubCmd::Accounts => accounts(&gh, &bindings, &folder, &cfg),
        GithubCmd::Use {
            login: None,
            clear: false,
            ..
        } => {
            let accounts = gh.accounts()?;
            print_choice(&accounts, &bindings, &folder, &cfg)
        }
        GithubCmd::Use {
            login,
            host,
            clear,
            gh_default,
            identity,
        } => {
            let accounts = gh.accounts()?;
            if clear {
                bindings.set(&folder, None)?;
                println!("{} no longer has an account of its own", folder.display());
            } else if let Some(login) = login {
                let account = find(&accounts, &login, host.as_deref())?;
                let binding = Binding {
                    host: account.host.clone(),
                    login: account.login.clone(),
                };
                bindings.set(&folder, Some(binding))?;
                println!("{} now uses {}", folder.display(), account.label());
                if !account.ok() {
                    eprintln!(
                        "warning: gh reports a problem with this account ({}); `gh auth status` says more",
                        account.state
                    );
                }
            }
            let choice = current(&accounts, &bindings, &folder, &cfg)?;
            if gh_default {
                match &choice {
                    Some(c) => {
                        gh.switch(&c.account)?;
                        println!(
                            "{} is now gh's active account on {}",
                            c.account.label(),
                            c.account.host
                        );
                    }
                    None => bail!("no account to make gh's default"),
                }
            }
            if identity {
                let Some(c) = &choice else {
                    bail!("no account to take a commit identity from");
                };
                set_identity(&gh, &cfg, &folder, c)?;
            }
            print_choice(&accounts, &bindings, &folder, &cfg)
        }
        work => {
            let hub = Github::new(&folder, &cfg.github.bin, &cfg.git.bin, bindings);
            run_work(&hub, &folder, opened.as_ref().map(|o| o.0.as_path()), work)
        }
    }
}

/// Repositories, clone, publish, pull requests and issues: all go to
/// GitHub, as the folder's account.
fn run_work(hub: &Github, folder: &Path, vault: Option<&Path>, action: GithubCmd) -> Result<()> {
    match action {
        GithubCmd::Repos { owner } => {
            for r in hub.repos(owner.as_deref())? {
                let private = if r.is_private { "  private" } else { "" };
                let about = r.description.as_deref().unwrap_or_default();
                println!("{}{private}  {about}", r.name_with_owner);
            }
        }
        GithubCmd::Clone { repo, dir } => {
            let parent = match dir {
                Some(d) => d,
                None => env::current_dir()?,
            };
            let dest = hub.clone_repo(&repo, &parent)?;
            println!("cloned {repo} into {}", dest.display());
            println!("open it with `monk-app {}`", dest.display());
        }
        GithubCmd::Publish {
            name,
            public,
            apply,
        } => {
            let name = match name {
                Some(n) => n,
                None => folder
                    .file_name()
                    .map(|n| n.to_string_lossy().replace(' ', "-"))
                    .context("this folder has no name: give --name")?,
            };
            let kind = if public { "public" } else { "private" };
            let who = hub
                .status()
                .choice
                .map(|c| c.account.label())
                .context("no GitHub account: run `gh auth login`")?;
            if !apply {
                println!(
                    "would create the {kind} repository {name} as {who}, add it as `origin` of {}, and push",
                    folder.display()
                );
                println!("(dry run: add --apply to do it)");
                return Ok(());
            }
            let url = hub.publish(&name, !public)?;
            println!("published as {who}: {url}");
        }
        GithubCmd::Prs => print_work(hub, Kind::Pr)?,
        GithubCmd::Issues => print_work(hub, Kind::Issue)?,
        GithubCmd::Import { number, pr, apply } => {
            let (number, from_url) = parse_number(&number)?;
            let kind = if pr || from_url == Some(Kind::Pr) {
                Kind::Pr
            } else {
                Kind::Issue
            };
            let root =
                vault.context("importing writes a note: run it in a vault, or give --vault")?;
            let app = monk_app::App::open(root)?;
            let (repo, thread) = hub.thread(kind, number)?;
            let plan = app.plan_github_note(&repo, kind, &thread)?;
            println!("{}: {}", plan.title, plan.summary);
            for f in &plan.files {
                println!("{}{}", f.path, if f.new { " (new)" } else { "" });
                crate::print_hunks(&f.hunks);
            }
            if !apply {
                println!("(dry run: add --apply to write it)");
                return Ok(());
            }
            let done = app.apply_plan(&plan)?;
            println!("wrote {}", done.written.join(", "));
        }
        GithubCmd::Accounts | GithubCmd::Use { .. } => unreachable!("handled in run"),
    }
    Ok(())
}

fn print_work(hub: &Github, kind: Kind) -> Result<()> {
    // A vault's `.monk/cache`, or the project's folder in the data folder.
    let monk = hub.folder().join(monk_core::MONK_DIR);
    let state = if monk.is_dir() {
        monk
    } else {
        monk_app::project::state_dir(hub.folder())
    };
    let list = hub.fetch_work(kind, &state.join("cache"))?;
    if list.items.is_empty() {
        println!("{}: no open {}s", list.repo, kind.noun());
    }
    for i in &list.items {
        let mut notes = vec![format!("@{}", i.author.login)];
        if i.is_draft {
            notes.push("draft".into());
        }
        if let Some(c) = i.checks {
            notes.push(format!("checks {}", format!("{c:?}").to_lowercase()));
        }
        for l in &i.labels {
            notes.push(l.name.clone());
        }
        println!("#{:<5} {}  ({})", i.number, i.title, notes.join(", "));
    }
    Ok(())
}

/// `12`, `#12` or a URL ending in `/issues/12` or `/pull/12`.
fn parse_number(s: &str) -> Result<(u64, Option<Kind>)> {
    let s = s.trim().trim_end_matches('/');
    let kind = if s.contains("/pull/") {
        Some(Kind::Pr)
    } else if s.contains("/issues/") {
        Some(Kind::Issue)
    } else {
        None
    };
    let last = s.rsplit('/').next().unwrap_or(s).trim_start_matches('#');
    let n = last
        .parse()
        .with_context(|| format!("`{s}` is not an issue or pull request number"))?;
    Ok((n, kind))
}

fn accounts(gh: &Gh, bindings: &Bindings, folder: &Path, cfg: &Config) -> Result<()> {
    let accounts = match gh.accounts() {
        Ok(a) => a,
        Err(e @ GhError::NotInstalled { .. }) => bail!("{e}"),
        Err(e) => return Err(e.into()),
    };
    if accounts.is_empty() {
        println!("the GitHub CLI is not signed in to any account: run `gh auth login`");
        return Ok(());
    }
    let mut host = "";
    for a in &accounts {
        if a.host != host {
            host = &a.host;
            println!("{host}");
        }
        let mark = if a.active { "*" } else { " " };
        let mut notes = Vec::new();
        if a.active {
            notes.push("gh's active account".to_owned());
        }
        if !a.ok() {
            notes.push(format!("problem: {}", a.state));
        }
        if !a.scopes.is_empty() {
            notes.push(format!("scopes: {}", a.scopes.join(", ")));
        }
        println!("  {mark} @{:<24} {}", a.login, notes.join("; "));
    }
    let bound = bindings.list()?;
    if !bound.is_empty() {
        println!("bound folders ({}):", bindings.path().display());
        for (f, b) in bound {
            println!("  {} -> @{} ({})", f.display(), b.login, b.host);
        }
    }
    print_choice(&accounts, bindings, folder, cfg)
}

fn find<'a>(accounts: &'a [Account], login: &str, host: Option<&str>) -> Result<&'a Account> {
    let login = login.trim_start_matches('@');
    let hits: Vec<&Account> = accounts
        .iter()
        .filter(|a| a.login.eq_ignore_ascii_case(login))
        .filter(|a| host.is_none_or(|h| a.host.eq_ignore_ascii_case(h)))
        .collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => bail!(
            "the GitHub CLI is not signed in to @{login}{}: `gh auth login{}` adds it (`monk github accounts` lists them)",
            host.map(|h| format!(" on {h}")).unwrap_or_default(),
            host.map(|h| format!(" --hostname {h}")).unwrap_or_default(),
        ),
        many => bail!(
            "@{login} is signed in on {}; pick one with --host",
            many.iter()
                .map(|a| a.host.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// The remote of `folder`'s repository, if it is one.
fn remote(folder: &Path, cfg: &Config) -> Option<String> {
    let git = Git::new(folder, &cfg.git.bin);
    git.remote_url()
}

fn current(
    accounts: &[Account],
    bindings: &Bindings,
    folder: &Path,
    cfg: &Config,
) -> Result<Option<Choice>> {
    let remote = remote(folder, cfg);
    let host = remote
        .as_deref()
        .and_then(monk_github::parse_remote)
        .map(|r| r.host);
    Ok(choose(accounts, bindings.get(folder)?, host.as_deref())?)
}

fn print_choice(
    accounts: &[Account],
    bindings: &Bindings,
    folder: &Path,
    cfg: &Config,
) -> Result<()> {
    let remote = remote(folder, cfg);
    match current(accounts, bindings, folder, cfg) {
        Ok(Some(c)) => {
            let why = match &c.source {
                Source::Bound(f) if f == folder => "bound to this folder".to_owned(),
                Source::Bound(f) => format!("bound to {}", f.display()),
                Source::Active => {
                    "gh's active account; `monk github use <login>` picks another".to_owned()
                }
            };
            println!("{} uses {} ({why})", folder.display(), c.account.label());
        }
        Ok(None) => println!("{} uses no GitHub account", folder.display()),
        Err(e) => println!("{e}"),
    }
    if let Some(r) = remote.as_deref().and_then(monk_github::parse_remote)
        && r.ssh
    {
        println!(
            "note: the remote is reached over SSH, so git signs in with your SSH key; the account applies to gh and Monk's terminals"
        );
    }
    Ok(())
}

fn set_identity(gh: &Gh, cfg: &Config, folder: &Path, c: &Choice) -> Result<()> {
    let git = Git::new(folder, &cfg.git.bin);
    if !git.is_repo() {
        bail!("{} is not the top of a git repository", folder.display());
    }
    let env = monk_github::AccountEnv::new(&c.account, gh.token(&c.account)?);
    let user = gh.api_user(&env)?;
    let (name, email) = user.commit_identity(&c.account.host);
    git.set_identity(&name, &email)?;
    println!(
        "commits in {} are now by {name} <{email}>",
        folder.display()
    );
    Ok(())
}

/// `git` acting as `root`'s GitHub account (docs/adr/0036): its binding,
/// else gh's active account for the remote's host. Without gh or an
/// account, git as it is (its own credentials). A binding that cannot be
/// honoured is an error, so nothing is pushed as someone else.
pub(crate) fn as_account(root: &Path, git: Git) -> Result<Git> {
    let cfg = Config::load(root)?;
    let gh = Gh::new(&cfg.github.bin);
    let bindings = Bindings::in_data_dir();
    let bound = bindings.get(root)?.is_some();
    let remote = git.remote_url();
    match monk_github::env_for_folder(&gh, &bindings, root, remote.as_deref()) {
        Ok(Some((choice, env))) => {
            println!("github: as {}", choice.account.label());
            Ok(git.with_env(env.vars()))
        }
        Ok(None) => Ok(git),
        Err(e) if bound => Err(e.into()),
        Err(e) => {
            eprintln!("warning: not using a GitHub account ({e})");
            Ok(git)
        }
    }
}
