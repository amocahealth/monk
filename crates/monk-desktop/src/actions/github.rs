//! GitHub accounts (docs/github.md): ask `gh` off the window's thread and
//! put the answer in `Ui::github`.

use dioxus::prelude::*;
use monk_app::github::{Account, Kind};
use monk_app::terminal::Profile;

use crate::session::Session;
use crate::state::Ui;
use crate::ui::ai::off_thread;

/// What the account switcher can do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum GithubAct {
    /// Make this folder use the account.
    Use(Account),
    /// Drop this folder's own account.
    Clear,
    /// Make the account gh's active one for the whole computer.
    MakeDefault(Account),
    /// Set the repository's commit identity from the folder's account.
    Identity,
    /// Sign gh in to another account, in a terminal.
    AddAccount,
}

/// Ask gh again for the accounts and this folder's.
pub(crate) fn refresh(s: &Session, ui: Ui) {
    let gh = s.app.github();
    let mut shown = ui.github;
    ui.spawn(async move {
        if let Some(status) = off_thread(move || gh.status()).await {
            shown.set(Some(status));
        }
    });
}

/// Do `act`, then refresh; what happened is a toast.
pub(crate) fn act(s: &Session, ui: Ui, act: GithubAct) {
    if act == GithubAct::AddAccount {
        let mut modal = ui.modal;
        modal.set(crate::state::Modal::None);
        let bin = s.app.config().github.bin.clone();
        return super::terminal::run_profile(s, ui, Profile::gh_login(&bin));
    }
    let gh = s.app.github();
    let s = s.clone();
    ui.spawn(async move {
        let done = off_thread(move || -> Result<String, String> {
            let e = |e: monk_app::AppError| e.to_string();
            match act {
                GithubAct::Use(a) => {
                    gh.bind(Some(&a)).map_err(e)?;
                    Ok(format!("This folder now uses {}", a.label()))
                }
                GithubAct::Clear => {
                    gh.bind(None).map_err(e)?;
                    Ok("This folder uses gh's active account again".into())
                }
                GithubAct::MakeDefault(a) => {
                    gh.make_default(&a).map_err(e)?;
                    Ok(format!(
                        "{} is gh's active account on {}",
                        a.label(),
                        a.host
                    ))
                }
                GithubAct::Identity => {
                    let (name, email) = gh.set_identity().map_err(e)?;
                    Ok(format!("Commits here are now by {name} <{email}>"))
                }
                GithubAct::AddAccount => Ok(String::new()),
            }
        })
        .await;
        match done {
            Some(Ok(text)) => ui.toast(text, false),
            Some(Err(text)) => ui.error(text),
            None => {}
        }
        refresh(&s, ui);
    });
}

/// Read the pane's lists from the cache, once; fetch the one shown when
/// the cache has nothing and the folder is on GitHub.
pub(crate) fn load_work(s: &Session, ui: Ui) {
    if ui.github_work.peek().loaded {
        return;
    }
    let mut work = ui.github_work;
    work.write().loaded = true;
    let gh = s.app.github();
    let cache = s.app.github_cache();
    let s = s.clone();
    ui.spawn(async move {
        let found = off_thread(move || {
            (
                gh.cached_work(Kind::Pr, &cache),
                gh.cached_work(Kind::Issue, &cache),
                gh.repo().is_some(),
            )
        })
        .await;
        if let Some((prs, issues, on_github)) = found {
            let empty = prs.is_none() && issues.is_none();
            {
                let mut w = work.write();
                w.prs = prs;
                w.issue_list = issues;
            }
            if empty && on_github {
                fetch_work(&s, ui);
            }
        }
    });
}

/// Fetch the list shown again from GitHub.
pub(crate) fn fetch_work(s: &Session, ui: Ui) {
    let mut work = ui.github_work;
    if work.peek().busy {
        return;
    }
    let kind = if work.peek().issues {
        Kind::Issue
    } else {
        Kind::Pr
    };
    {
        let mut w = work.write();
        w.busy = true;
        w.error = None;
    }
    let gh = s.app.github();
    let cache = s.app.github_cache();
    ui.spawn(async move {
        let got = off_thread(move || gh.fetch_work(kind, &cache)).await;
        let mut w = work.write();
        w.busy = false;
        match got {
            Some(Ok(list)) => match kind {
                Kind::Pr => w.prs = Some(list),
                Kind::Issue => w.issue_list = Some(list),
            },
            Some(Err(e)) => w.error = Some(e.to_string()),
            None => {}
        }
    });
}

/// Show pull request or issue `number` as the note it becomes, for review.
pub(crate) fn import(s: &Session, ui: Ui, kind: Kind, number: u64) {
    let gh = s.app.github();
    let s = s.clone();
    busy(ui, true);
    ui.spawn(async move {
        let got = off_thread(move || gh.thread(kind, number)).await;
        busy(ui, false);
        match got {
            Some(Ok((repo, thread))) => match s.app.plan_github_note(&repo, kind, &thread) {
                Ok(plan) => super::research::review(ui, plan),
                Err(e) => ui.error(e.to_string()),
            },
            Some(Err(e)) => ui.error(e.to_string()),
            None => {}
        }
    });
}

/// Check out pull request `number` (projects only).
pub(crate) fn checkout(s: &Session, ui: Ui, number: u64) {
    let gh = s.app.github();
    let project = s.app.is_project();
    busy(ui, true);
    ui.spawn(async move {
        let got = off_thread(move || gh.checkout_pr(number, project)).await;
        busy(ui, false);
        match got {
            Some(Ok(())) => ui.toast(format!("Checked out pull request #{number}"), false),
            Some(Err(e)) => ui.error(e.to_string()),
            None => {}
        }
    });
}

/// `gh pr view` (or `gh issue view`) in a terminal, as the folder's account.
pub(crate) fn view_in_terminal(s: &Session, ui: Ui, kind: Kind, number: u64) {
    let bin = s.app.config().github.bin.clone();
    super::terminal::run_profile(s, ui, Profile::gh_view(&bin, kind, number));
}

/// Open a GitHub page in the browser.
pub(crate) fn open_page(ui: Ui, url: &str) {
    if let Err(e) = crate::open::external(url) {
        ui.error(e.to_string());
    }
}

/// Put the folder on GitHub as `name`, then show it.
pub(crate) fn publish(s: &Session, ui: Ui, name: String, private: bool) {
    let gh = s.app.github();
    let s = s.clone();
    busy(ui, true);
    ui.spawn(async move {
        let got = off_thread(move || gh.publish(&name, private)).await;
        busy(ui, false);
        match got {
            Some(Ok(url)) => {
                ui.toast(format!("Published: {url}"), false);
                refresh(&s, ui);
                let mut work = ui.github_work;
                work.set(crate::state::GithubWork::default());
                load_work(&s, ui);
            }
            Some(Err(e)) => ui.error(e.to_string()),
            None => {}
        }
    });
}

/// Clone `repo` into `parent` as the folder's account, and open the clone
/// in a window of its own.
pub(crate) fn clone_repo(s: &Session, ui: Ui, repo: String, parent: std::path::PathBuf) {
    let gh = s.app.github();
    busy(ui, true);
    ui.spawn(async move {
        let got = off_thread(move || gh.clone_repo(&repo, &parent)).await;
        busy(ui, false);
        match got {
            Some(Ok(dest)) => match crate::open::vault_window(&dest) {
                Ok(()) => ui.toast(format!("Cloned into {}; opening it", dest.display()), false),
                Err(e) => ui.error(e.to_string()),
            },
            Some(Err(e)) => ui.error(e.to_string()),
            None => {}
        }
    });
}

fn busy(ui: Ui, on: bool) {
    let mut work = ui.github_work;
    let mut w = work.write();
    w.busy = on;
    if on {
        w.error = None;
    }
}
