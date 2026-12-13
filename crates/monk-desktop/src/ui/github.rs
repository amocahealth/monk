//! GitHub (docs/github.md): the status bar's account chip, the switcher
//! it opens, and the right panel's GitHub pane. Drawing only; the work is
//! in `monk_app::github`, run by `actions::github`.

use dioxus::prelude::*;
use monk_app::github::{Checks, GithubStatus, Kind, Source};

use crate::actions::github::{self as work, GithubAct, act, refresh};
use crate::session::Session;
use crate::state::{GithubWork, Modal, Ui};

/// `@login` in the status bar: the folder's GitHub account. Hidden when
/// the GitHub CLI is not installed; a click opens the switcher.
#[component]
pub(crate) fn GithubChip() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let s_load = s.clone();
    use_hook(move || refresh(&s_load, ui));
    let status = ui.github.read().clone();
    let Some(status) = status.filter(|st| st.gh.is_ok()) else {
        return rsx! {};
    };
    let mut modal = ui.modal;
    let chip = status.chip();
    let (text, title) = if let Some(problem) = &status.problem {
        ("GitHub: problem".to_owned(), problem.clone())
    } else if chip.is_empty() {
        (
            "No GitHub account".to_owned(),
            "The GitHub CLI has no account for this folder; click to see the accounts".to_owned(),
        )
    } else {
        (
            chip.clone(),
            format!(
                "This folder uses the GitHub account {chip} for git, gh and terminals; click to switch"
            ),
        )
    };
    rsx! {
        button {
            class: if status.problem.is_some() { "zoom-chip github-chip problem" } else { "zoom-chip github-chip" },
            title: "{title}",
            onclick: move |_| {
                refresh(&s, ui);
                modal.set(Modal::Github);
            },
            "{text}"
        }
    }
}

/// The switcher: every account by host, the one this folder uses, and
/// what can be done with them.
#[component]
pub(crate) fn GithubSwitcher() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let status = ui.github.read().clone();
    let s_act = s.clone();
    rsx! {
        div { class: "modal-title", "GitHub accounts" }
        match status {
            None => rsx! { div { class: "muted", "Asking the GitHub CLI\u{2026}" } },
            Some(status) => rsx! {
                AccountList {
                    status,
                    on_act: move |a: GithubAct| act(&s_act, ui, a),
                    on_refresh: move |()| refresh(&s, ui),
                }
            },
        }
    }
}

/// The accounts and actions for `status`, drawn from it alone.
#[component]
pub(crate) fn AccountList(
    status: GithubStatus,
    on_act: EventHandler<GithubAct>,
    on_refresh: EventHandler<()>,
) -> Element {
    let folder = status.folder.display().to_string();
    if let Err(why) = &status.gh {
        return rsx! {
            div { class: "github",
                p { "Monk uses the accounts of the GitHub CLI (gh), which is not available here." }
                p { class: "muted", "{why}" }
                button { onclick: move |_| on_refresh.call(()), "Check again" }
            }
        };
    }
    let current = status.choice.clone();
    let bound_here =
        matches!(&current, Some(c) if c.source == Source::Bound(status.folder.clone()));
    let why = match current.as_ref().map(|c| &c.source) {
        Some(Source::Bound(f)) if *f == status.folder => "chosen for this folder".to_owned(),
        Some(Source::Bound(f)) => format!("chosen for {}", f.display()),
        Some(Source::Active) => "gh's active account".to_owned(),
        None => String::new(),
    };
    rsx! {
        div { class: "github",
            p { class: "muted", title: "{folder}",
                "Which account git, gh and Monk's terminals use in {folder}. gh's own active account is changed only by \u{201c}Make gh's default\u{201d}."
            }
            if let Some(problem) = &status.problem {
                p { class: "github-problem", role: "alert", "{problem}" }
            }
            if status.accounts.is_empty() {
                p { "The GitHub CLI is not signed in to any account yet: add one." }
            }
            ul { class: "github-accounts", "aria-label": "GitHub accounts",
                for a in status.accounts.clone() {
                    {
                        let in_use = current.as_ref().is_some_and(|c| c.account == a);
                        let key = format!("{}/{}", a.host, a.login);
                        let (a_use, a_default) = (a.clone(), a.clone());
                        rsx! {
                            li { key: "{key}", class: if in_use { "github-account in-use" } else { "github-account" },
                                span { class: "github-login", "@{a.login}" }
                                span { class: "kind-badge", "{a.host}" }
                                if a.active {
                                    span { class: "muted", title: "gh uses it when nothing says otherwise", "gh's active" }
                                }
                                if !a.ok() {
                                    span { class: "github-problem", title: "Run gh auth status for details", "problem: {a.state}" }
                                }
                                span { class: "github-spacer" }
                                if in_use {
                                    span { class: "muted", "in use \u{2014} {why}" }
                                } else {
                                    button {
                                        title: "Use this account in this folder and the folders in it",
                                        onclick: move |_| on_act.call(GithubAct::Use(a_use.clone())),
                                        "Use here"
                                    }
                                }
                                if !a.active {
                                    button {
                                        title: "gh auth switch: every terminal on this computer uses it by default",
                                        onclick: move |_| on_act.call(GithubAct::MakeDefault(a_default.clone())),
                                        "Make gh's default"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if status.ssh {
                p { class: "muted",
                    "This repository's remote is reached over SSH, so git signs in with your SSH key; the account applies to gh and the terminals."
                }
            }
            div { class: "github-actions",
                if bound_here {
                    button {
                        title: "Forget this folder's choice: gh's active account (or a folder above's choice) holds again",
                        onclick: move |_| on_act.call(GithubAct::Clear),
                        "Use gh's active account"
                    }
                }
                if status.remote.is_some() && current.is_some() {
                    button {
                        title: "Sets user.name and user.email in this repository's .git/config to the account's name and no-reply address",
                        onclick: move |_| on_act.call(GithubAct::Identity),
                        "Commit as this account"
                    }
                }
                button { onclick: move |_| on_refresh.call(()), "Check again" }
            }
            p { class: "muted",
                button {
                    title: "Runs gh auth login in a terminal; the list is read again when it ends",
                    onclick: move |_| on_act.call(GithubAct::AddAccount),
                    "Add account\u{2026}"
                }
                " Signs the GitHub CLI in to another account, in a terminal."
            }
        }
    }
}

/// What the GitHub pane can ask for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WorkAct {
    /// Fetch the list shown again.
    Refresh,
    /// Show issues (`true`) or pull requests.
    Show(bool),
    /// Open a page in the browser.
    Open(String),
    /// Show the note a thread becomes, for review.
    Import(Kind, u64),
    /// Check out a pull request (projects).
    Checkout(u64),
    /// `gh … view` in a terminal.
    View(Kind, u64),
    /// Make the repository and push.
    Publish { name: String, private: bool },
    /// Clone `owner/name` into a folder, and open it.
    Clone { repo: String, parent: String },
    /// Open the account switcher.
    Accounts,
}

/// The right panel's GitHub pane: the folder's pull requests and issues,
/// or a way to publish it; cloning.
#[component]
pub(crate) fn GithubPane() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let s_load = s.clone();
    use_hook(move || {
        if ui.github.peek().is_none() {
            refresh(&s_load, ui);
        }
        work::load_work(&s_load, ui);
    });
    let status = ui.github.read().clone();
    let shown = ui.github_work.read().clone();
    let project = s.app.is_project();
    let folder_name = s
        .app
        .root()
        .file_name()
        .map(|n| n.to_string_lossy().replace(' ', "-"))
        .unwrap_or_default();
    let parent = s
        .app
        .root()
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    rsx! {
        WorkView {
            status,
            work: shown,
            project,
            folder_name,
            parent,
            on_act: move |a: WorkAct| {
                let mut modal = ui.modal;
                let mut w = ui.github_work;
                match a {
                    WorkAct::Refresh => work::fetch_work(&s, ui),
                    WorkAct::Show(issues) => {
                        w.write().issues = issues;
                        if w.peek().shown().is_none() {
                            work::fetch_work(&s, ui);
                        }
                    }
                    WorkAct::Open(url) => work::open_page(ui, &url),
                    WorkAct::Import(kind, n) => work::import(&s, ui, kind, n),
                    WorkAct::Checkout(n) => work::checkout(&s, ui, n),
                    WorkAct::View(kind, n) => work::view_in_terminal(&s, ui, kind, n),
                    WorkAct::Publish { name, private } => work::publish(&s, ui, name, private),
                    WorkAct::Clone { repo, parent } => {
                        work::clone_repo(&s, ui, repo, std::path::PathBuf::from(parent));
                    }
                    WorkAct::Accounts => {
                        refresh(&s, ui);
                        modal.set(Modal::Github);
                    }
                }
            },
        }
    }
}

/// "5 min ago" for a time in seconds since 1970.
fn ago(secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    match now.saturating_sub(secs) {
        0..60 => "just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86400 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86400),
    }
}

/// The pane, drawn from its state alone.
#[component]
pub(crate) fn WorkView(
    status: Option<GithubStatus>,
    work: GithubWork,
    project: bool,
    folder_name: String,
    parent: String,
    on_act: EventHandler<WorkAct>,
) -> Element {
    let mut name = use_signal(|| folder_name.clone());
    let mut private = use_signal(|| true);
    let mut cloning = use_signal(|| false);
    let mut clone_repo = use_signal(String::new);
    let mut clone_parent = use_signal(|| parent.clone());
    let Some(status) = status else {
        return rsx! { div { class: "muted", "Asking the GitHub CLI\u{2026}" } };
    };
    if let Err(why) = &status.gh {
        return rsx! {
            div { class: "github-pane",
                p { "Monk reaches GitHub through the GitHub CLI (gh), which is not available here." }
                p { class: "muted", "{why}" }
            }
        };
    }
    let chip = status.chip();
    let who = if chip.is_empty() {
        "no account".to_owned()
    } else {
        chip.clone()
    };
    let repo = status.repo();
    let list = work.shown().cloned();
    let (pr_count, issue_count) = (
        work.prs
            .as_ref()
            .map(|l| format!(" ({})", l.items.len()))
            .unwrap_or_default(),
        work.issue_list
            .as_ref()
            .map(|l| format!(" ({})", l.items.len()))
            .unwrap_or_default(),
    );
    let kind = if work.issues { Kind::Issue } else { Kind::Pr };
    rsx! {
        div { class: "github-pane",
            div { class: "github-pane-head",
                match &repo {
                    Some(r) => {
                        let url = format!("https://{}/{r}", status.choice.as_ref().map_or("github.com", |c| c.account.host.as_str()));
                        rsx! {
                            button { class: "link-button github-repo", title: "Open {url}", onclick: move |_| on_act.call(WorkAct::Open(url.clone())), "{r}" }
                        }
                    }
                    None => rsx! { span { class: "muted", "Not on GitHub" } },
                }
                span { class: "github-spacer" }
                button {
                    class: "zoom-chip github-chip",
                    title: "The account used here; click to switch",
                    onclick: move |_| on_act.call(WorkAct::Accounts),
                    "{who}"
                }
            }
            if let Some(problem) = &status.problem {
                p { class: "github-problem", role: "alert", "{problem}" }
            }
            if let Some(e) = &work.error {
                p { class: "github-problem", role: "alert", "{e}" }
            }
            if repo.is_none() {
                div { class: "github-publish",
                    if status.remote.is_some() {
                        p { class: "muted", "This folder's remote is not on GitHub." }
                    } else {
                        p { "Put this folder on GitHub as a new repository, as {who}: git is started if needed, a first commit made, and it is pushed." }
                        label { "Name "
                            input {
                                class: "modal-input",
                                r#type: "text",
                                initial_value: "{folder_name}",
                                "aria-label": "Repository name",
                                oninput: move |e| name.set(e.value()),
                            }
                        }
                        label { class: "github-check",
                            input {
                                r#type: "checkbox",
                                initial_checked: true,
                                oninput: move |e| private.set(e.checked()),
                            }
                            " Private"
                        }
                        button {
                            class: "primary",
                            disabled: work.busy || chip.is_empty(),
                            onclick: move |_| on_act.call(WorkAct::Publish { name: name(), private: private() }),
                            "Publish to GitHub"
                        }
                    }
                }
            } else {
                div { class: "tabs github-tabs", role: "tablist",
                    button {
                        class: if work.issues { "tab" } else { "tab active" },
                        role: "tab",
                        onclick: move |_| on_act.call(WorkAct::Show(false)),
                        "Pull requests{pr_count}"
                    }
                    button {
                        class: if work.issues { "tab active" } else { "tab" },
                        role: "tab",
                        onclick: move |_| on_act.call(WorkAct::Show(true)),
                        "Issues{issue_count}"
                    }
                    span { class: "github-spacer" }
                    if work.busy {
                        span { class: "muted", "Asking GitHub\u{2026}" }
                    } else {
                        if let Some(l) = &list {
                            span { class: "muted", "{ago(l.fetched)}" }
                        }
                        button { class: "link-button", title: "Fetch again from GitHub", onclick: move |_| on_act.call(WorkAct::Refresh), "Refresh" }
                    }
                }
                match list {
                    None => rsx! { p { class: "muted", "Not fetched yet." } },
                    Some(l) if l.items.is_empty() => rsx! { p { class: "muted", "No open {kind.noun()}s." } },
                    Some(l) => rsx! {
                        ul { class: "github-items", "aria-label": "Open {kind.noun()}s",
                            for i in l.items {
                                {
                                    let n = i.number;
                                    let url = i.url.clone();
                                    let checks = match i.checks {
                                        Some(Checks::Passing) => Some(("github-checks passing", "Checks pass")),
                                        Some(Checks::Failing) => Some(("github-checks failing", "Checks fail")),
                                        Some(Checks::Pending) => Some(("github-checks pending", "Checks are running")),
                                        None => None,
                                    };
                                    rsx! {
                                        li { key: "{n}", class: "github-item",
                                            div { class: "github-item-title",
                                                if let Some((class, title)) = checks {
                                                    span { class, title, "\u{25cf}" }
                                                }
                                                button { class: "link-button", title: "Open on GitHub", onclick: move |_| on_act.call(WorkAct::Open(url.clone())), "#{n}" }
                                                " {i.title}"
                                            }
                                            div { class: "github-item-meta",
                                                span { "@{i.author.login}" }
                                                if i.is_draft { span { class: "kind-badge", "draft" } }
                                                for l in i.labels {
                                                    span { key: "{l.name}", class: "kind-badge", "{l.name}" }
                                                }
                                            }
                                            div { class: "github-item-actions",
                                                if !project {
                                                    button {
                                                        title: "Show it as a note, with its comments, for review",
                                                        onclick: move |_| on_act.call(WorkAct::Import(kind, n)),
                                                        "Import as note"
                                                    }
                                                }
                                                if project && kind == Kind::Pr {
                                                    button {
                                                        title: "gh pr checkout: switch this repository to the pull request's branch",
                                                        onclick: move |_| on_act.call(WorkAct::Checkout(n)),
                                                        "Check out"
                                                    }
                                                }
                                                button {
                                                    title: "Read it with its comments in a terminal",
                                                    onclick: move |_| on_act.call(WorkAct::View(kind, n)),
                                                    "In terminal"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            div { class: "github-clone",
                if cloning() {
                    label { "Repository "
                        input {
                            class: "modal-input",
                            r#type: "text",
                            placeholder: "owner/name",
                            "aria-label": "Repository to clone, owner/name",
                            oninput: move |e| clone_repo.set(e.value()),
                        }
                    }
                    label { "Into "
                        input {
                            class: "modal-input",
                            r#type: "text",
                            initial_value: "{parent}",
                            "aria-label": "Folder to clone into",
                            oninput: move |e| clone_parent.set(e.value()),
                        }
                    }
                    div { class: "github-actions",
                        button {
                            class: "primary",
                            disabled: work.busy || !monk_app::github::valid_repo(clone_repo.read().trim()),
                            onclick: move |_| {
                                cloning.set(false);
                                on_act.call(WorkAct::Clone {
                                    repo: clone_repo.read().trim().to_owned(),
                                    parent: clone_parent.read().trim().to_owned(),
                                });
                            },
                            "Clone and open"
                        }
                        button { onclick: move |_| cloning.set(false), "Cancel" }
                    }
                } else {
                    button {
                        class: "link-button",
                        title: "Clone a repository as {who}, and open it in a new window",
                        onclick: move |_| cloning.set(true),
                        "Clone a repository\u{2026}"
                    }
                }
            }
        }
    }
}
