//! Terminals in the window (docs/terminal.md): start, stop, move and
//! rename them, keep the list for the next start, and mark the ones that
//! want the user. The list's rules are in `monk_app::terminal`; the
//! processes are `monk_term::Terminal`s in the [`TermHub`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dioxus::core::Runtime;
use dioxus::prelude::*;
use monk_app::terminal::{
    Place, Profile, State, Terminals, TerminalsState, id_of_tab, ids, tab_of,
};
use monk_term::{Palette, Terminal};
use tokio::sync::Notify;

use crate::actions::{open_in_tab, with_layout};
use crate::session::Session;
use crate::state::{TermPanel, Ui};
use crate::ui::ai::off_thread;

/// How often hidden terminals are looked at for the attention marks.
const WATCH_TICK: Duration = Duration::from_millis(500);

/// A running terminal and the signal its view waits on.
#[derive(Clone)]
pub(crate) struct TermEntry {
    /// The program and its screen.
    pub term: Arc<Terminal>,
    /// Woken by the reader thread when the screen changes.
    pub wake: Arc<Notify>,
}

/// The window's running terminals, by id. Window-thread only.
#[derive(Clone, Default)]
pub(crate) struct TermHub {
    terms: Rc<RefCell<HashMap<u64, TermEntry>>>,
    /// The size the last view measured: new terminals start at it.
    size: Rc<RefCell<(u16, u16)>>,
}

impl PartialEq for TermHub {
    fn eq(&self, other: &TermHub) -> bool {
        Rc::ptr_eq(&self.terms, &other.terms)
    }
}

impl TermHub {
    /// Terminal `id`, if it runs.
    pub(crate) fn get(&self, id: u64) -> Option<TermEntry> {
        self.terms.borrow().get(&id).cloned()
    }

    fn insert(&self, id: u64, entry: TermEntry) {
        self.terms.borrow_mut().insert(id, entry);
    }

    fn remove(&self, id: u64) -> Option<TermEntry> {
        self.terms.borrow_mut().remove(&id)
    }

    /// The size to start new terminals at.
    pub(crate) fn last_size(&self) -> (u16, u16) {
        let (c, r) = *self.size.borrow();
        if c == 0 { (100, 30) } else { (c, r) }
    }

    /// Remember a measured size.
    pub(crate) fn measured(&self, cols: u16, rows: u16) {
        *self.size.borrow_mut() = (cols, rows);
    }
}

/// The palette colour queries are answered with: the theme's mode.
fn palette(ui: Ui) -> Palette {
    match ui.appearance.peek().mode {
        monk_app::theme::Mode::Light => Palette::light(),
        _ => Palette::default(),
    }
}

/// The profiles for this folder; a broken `terminal.toml` is a toast and
/// the built-in ones still come.
pub(crate) fn profiles(s: &Session, ui: Ui) -> Vec<Profile> {
    let dir = ui.config_dir.peek().clone();
    s.app.terminal_profiles(&dir).unwrap_or_else(|e| {
        ui.error(e.to_string());
        let empty = std::path::Path::new("");
        s.app.terminal_profiles(empty).unwrap_or_default()
    })
}

/// The profile a new agent terminal uses: the first agent (the reviewed
/// one in a vault).
fn default_agent(list: &[Profile]) -> Option<Profile> {
    list.iter().find(|p| p.agent).cloned()
}

/// Show or hide the panel; showing an empty panel opens a shell.
pub(crate) fn toggle_panel(s: &Session, ui: Ui) {
    let mut panel = ui.term_panel;
    let open = !panel.peek().open;
    panel.write().open = open;
    if open && ui.terms.peek().list.iter().all(|t| t.place != Place::Panel) {
        new_terminal(s, ui, None);
    } else {
        save(s, ui);
    }
}

/// Open a terminal running `profile` (by id; `None`: the shell) in the
/// folder, in the panel.
pub(crate) fn new_terminal(s: &Session, ui: Ui, profile: Option<&str>) {
    let list = profiles(s, ui);
    let wanted = profile.unwrap_or(ids::SHELL);
    let Some(p) = list.iter().find(|p| p.id == wanted).cloned() else {
        return ui.error(format!("There is no terminal profile {wanted:?} here."));
    };
    let mut terms = ui.terms;
    let id = terms.write().add(p, s.app.root().to_path_buf(), None);
    show_panel(ui);
    start(s, ui, id);
}

/// Open the default agent (Claude Code: reviewed in a vault).
pub(crate) fn new_agent(s: &Session, ui: Ui) {
    match default_agent(&profiles(s, ui)) {
        Some(p) => new_terminal(s, ui, Some(&p.id)),
        None => ui.error(
            "No agent is installed: Monk looks for claude, codex, gemini, aider and opencode on PATH.",
        ),
    }
}

/// Open an agent in a new git worktree named `name` (projects only).
pub(crate) fn new_worktree_agent(s: &Session, ui: Ui, name: &str) {
    let Some(p) = default_agent(&profiles(s, ui)) else {
        return ui.error("No agent is installed to run in the worktree.");
    };
    match s.app.worktree_add(name) {
        Ok(wt) => {
            let cwd = wt.path.clone();
            ui.toast(
                format!("Worktree on branch {} at {}", wt.branch, cwd.display()),
                false,
            );
            let mut terms = ui.terms;
            let id = terms.write().add(p, cwd, Some(wt));
            show_panel(ui);
            start(s, ui, id);
        }
        Err(e) => ui.error(e.to_string()),
    }
}

fn show_panel(ui: Ui) {
    let mut panel = ui.term_panel;
    if !panel.peek().open {
        panel.write().open = true;
    }
}

/// Start (or start again) terminal `id`'s program, as the folder's GitHub
/// account when it has one.
pub(crate) fn start(s: &Session, ui: Ui, id: u64) {
    let Some(info) = ui.terms.peek().get(id).cloned() else {
        return;
    };
    let hub = hub(ui);
    if let Some(old) = hub.remove(id) {
        old.term.shutdown();
    }
    let gh = s.app.github();
    let s = s.clone();
    ui.spawn(async move {
        let github = match off_thread(move || gh.env()).await {
            Some(Ok(Some((_, env)))) => Some(env),
            Some(Err(e)) => {
                ui.toast(format!("Terminal without a GitHub account: {e}"), true);
                None
            }
            _ => None,
        };
        let (cols, rows) = hub.last_size();
        let spawn =
            match s
                .app
                .terminal_spawn(&info.profile, &info.cwd, github.as_ref(), cols, rows)
            {
                Ok(sp) => sp,
                Err(e) => return ui.error(e.to_string()),
            };
        let wake = Arc::new(Notify::new());
        let notify = wake.clone();
        match Terminal::spawn(spawn, move || notify.notify_one()) {
            Ok(term) => {
                term.set_palette(palette(ui));
                hub.insert(
                    id,
                    TermEntry {
                        term: Arc::new(term),
                        wake,
                    },
                );
                let mut terms = ui.terms;
                if let Some(t) = terms.write().get_mut(id) {
                    t.state = State::Running;
                }
                save(&s, ui);
            }
            Err(e) => ui.error(e.to_string()),
        }
    });
}

/// The window's hub, provided with the `Ui` in the root scope, so it is
/// found from any event handler or task.
pub(crate) fn hub(ui: Ui) -> TermHub {
    Runtime::current()
        .consume_context::<TermHub>(ui.scope)
        .expect("the hub is provided with the Ui")
}

/// Close terminal `id`: its program gets a hang-up, its tab goes.
pub(crate) fn kill(s: &Session, ui: Ui, id: u64) {
    if let Some(e) = hub(ui).remove(id) {
        e.term.shutdown();
    }
    let tab = tab_of(id);
    if ui.layout.peek().panes.iter().any(|p| p.tabs.contains(&tab)) {
        with_layout(s, ui, |l| l.retain(|t| t != tab));
    }
    let mut terms = ui.terms;
    terms.write().remove(id);
    if terms.peek().list.iter().all(|t| t.place != Place::Panel) {
        let mut panel = ui.term_panel;
        panel.write().maximized = false;
    }
    save(s, ui);
}

/// Remove the worktree of terminal `id` (its agent has ended) and close
/// the terminal. git refuses while the worktree has uncommitted changes;
/// the branch stays.
pub(crate) fn remove_worktree(s: &Session, ui: Ui, id: u64) {
    let Some(wt) = ui.terms.peek().get(id).and_then(|t| t.worktree.clone()) else {
        return;
    };
    let app = s.app.clone();
    let s = s.clone();
    let path = wt.path.clone();
    ui.spawn(async move {
        match off_thread(move || app.worktree_remove(&path)).await {
            Some(Ok(())) => {
                kill(&s, ui, id);
                ui.toast(
                    format!("Worktree removed; branch {} is kept", wt.branch),
                    false,
                );
            }
            Some(Err(e)) => ui.error(e.to_string()),
            None => {}
        }
    });
}

/// Show terminal `id` in the panel (from an editor tab too).
pub(crate) fn activate(s: &Session, ui: Ui, id: u64) {
    let tab = tab_of(id);
    if ui.layout.peek().panes.iter().any(|p| p.tabs.contains(&tab)) {
        with_layout(s, ui, |l| l.retain(|t| t != tab));
    }
    let mut terms = ui.terms;
    terms.write().activate(id);
    show_panel(ui);
    save(s, ui);
    crate::bridge::focus_term(id);
}

/// Move terminal `id` into a tab of the editor area, beside notes and
/// other terminals (split the pane to see several at once).
pub(crate) fn to_editor(s: &Session, ui: Ui, id: u64) {
    let mut terms = ui.terms;
    terms.write().place(id, Place::Editor);
    open_in_tab(s, ui, &tab_of(id));
    save(s, ui);
}

/// Name terminal `id` (empty: its program's title again).
pub(crate) fn rename(s: &Session, ui: Ui, id: u64, name: &str) {
    let mut terms = ui.terms;
    terms.write().rename(id, name);
    save(s, ui);
}

/// Show the next terminal that wants the user.
pub(crate) fn next_attention(s: &Session, ui: Ui) {
    let next = ui.terms.peek().next_attention();
    match next {
        Some(id) => match ui.terms.peek().get(id).map(|t| t.place) {
            Some(Place::Editor) => open_in_tab(s, ui, &tab_of(id)),
            _ => activate(s, ui, id),
        },
        None => ui.toast("No terminal is waiting for you.", false),
    }
}

/// The panel's terminal, else the shown editor tab's.
pub(crate) fn current(ui: Ui) -> Option<u64> {
    let view_tab = ui.view.peek().tab().and_then(id_of_tab);
    view_tab.or_else(|| {
        let open = ui.term_panel.peek().open;
        open.then(|| ui.terms.peek().active).flatten()
    })
}

/// Keep the panel and its terminals for the next start.
pub(crate) fn save(s: &Session, ui: Ui) {
    let terms = ui.terms.peek();
    let panel = *ui.term_panel.peek();
    let state = TerminalsState {
        terminals: terms.saved(),
        active: terms.active,
        open: panel.open,
        height: panel.height,
    };
    if let Err(e) = s.app.save_terminals_state(&state) {
        ui.error(format!("cannot keep the terminals: {e}"));
    }
}

/// The terminals as left last time, none started: each shows a Start
/// button (a program is never run just by opening the window).
pub(crate) fn restore(s: &Session, ui: Ui) {
    let state = s.app.terminals_state();
    if state.terminals.is_empty() && !state.open {
        return;
    }
    let restored = Terminals::restore(&state, &profiles(s, ui));
    let mut panel = ui.term_panel;
    panel.set(TermPanel {
        open: state.open && restored.list.iter().any(|t| t.place == Place::Panel),
        height: if state.height == 0 {
            TermPanel::default().height
        } else {
            state.height
        },
        maximized: false,
    });
    let mut terms = ui.terms;
    terms.set(restored);
}

/// Look at every terminal now and then: its program's state and title,
/// and whether a hidden one wants the user.
pub(crate) async fn watch(s: Session, ui: Ui) {
    let hub = hub(ui);
    loop {
        tokio::time::sleep(WATCH_TICK).await;
        let shown_panel = {
            let p = ui.term_panel.peek();
            p.open.then(|| ui.terms.peek().active).flatten()
        };
        let shown_tabs: Vec<u64> = ui
            .layout
            .peek()
            .panes
            .iter()
            .filter_map(|p| p.current().and_then(id_of_tab))
            .collect();
        let now = Instant::now();
        let ids: Vec<u64> = ui.terms.peek().list.iter().map(|t| t.id).collect();
        let mut next = ui.terms.peek().clone();
        let mut signed_in = false;
        for id in ids {
            let Some(e) = hub.get(id) else { continue };
            let state = match e.term.exit() {
                Some(x) => State::Exited(x.code),
                None => State::Running,
            };
            // A GitHub sign-in that just ended: read the accounts again.
            signed_in |= matches!(state, State::Exited(_))
                && next
                    .get(id)
                    .is_some_and(|t| t.state == State::Running && t.profile.id == ids::GH_LOGIN);
            let shown = shown_panel == Some(id) || shown_tabs.contains(&id);
            next.update(
                id,
                state,
                e.term.title(),
                e.term.bells(),
                e.term.last_output(),
                shown,
                now,
            );
            if let Some(text) = e.term.take_clipboard() {
                crate::bridge::copy_text(&text);
                ui.toast("Copied from the terminal", false);
            }
        }
        if next != *ui.terms.peek() {
            let mut terms = ui.terms;
            terms.set(next);
        }
        if signed_in {
            super::github::refresh(&s, ui);
        }
    }
}

/// Run `profile` in a new terminal in the panel, in the folder.
pub(crate) fn run_profile(s: &Session, ui: Ui, profile: monk_app::terminal::Profile) {
    let mut terms = ui.terms;
    let id = terms.write().add(profile, s.app.root().to_path_buf(), None);
    show_panel(ui);
    start(s, ui, id);
}
