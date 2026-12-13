//! The window: layout, shortcuts, and the pieces that float above it
//! (status bar, quick switcher, new-note prompt, block menu, toasts).

pub(crate) mod agent;
pub(crate) mod ai;
pub(crate) mod bridges;
pub(crate) mod canvas;
pub(crate) mod claims;
pub(crate) mod code;
pub(crate) mod editor;
pub(crate) mod github;
pub(crate) mod graph;
pub(crate) mod graphsvg;
pub(crate) mod icons;
pub(crate) mod layout;
pub(crate) mod library;
pub(crate) mod markdown;
pub(crate) mod palette;
pub(crate) mod panels;
pub(crate) mod panes;
pub(crate) mod pdf;
pub(crate) mod reports;
pub(crate) mod research;
pub(crate) mod search;
pub(crate) mod settings;
pub(crate) mod system;
pub(crate) mod terminal;
pub(crate) mod themes;
pub(crate) mod vaults;
pub(crate) mod views;

use std::time::{Duration, Instant};

use dioxus::prelude::*;
use monk_app::commands::Hotkeys;
use monk_app::handoff::Handoff;
use monk_app::recent::Recent;
use monk_editor::blocks::{self, BlockKind, blocks_of, turn_into};
use monk_editor::fuzzy::fuzzy_filter;
use monk_editor::{Block, Change};
use monk_vault::FileKind;

use crate::actions;
use crate::bridge;
use crate::links;
use crate::session::Session;
use crate::state::{Modal, ResearchTab, Status, Ui, View};

/// The note to open first (a deep link named it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StartNote(pub Option<String>);

/// How often expired toasts are cleared.
const TOAST_TICK: Duration = Duration::from_millis(500);
/// How often the window asks whether a memory backup is due.
const MEMORY_TICK: Duration = Duration::from_secs(600);
/// How often the window looks for `monk://` links handed to it.
pub(crate) const LINK_TICK: Duration = Duration::from_millis(400);

#[component]
pub fn App() -> Element {
    let s = use_context::<Session>();
    let ui = Ui::provide();

    // Once: load the lists and start watching the vault. The watcher runs
    // on its own thread and hands batches over through a channel.
    let start = try_use_context::<StartNote>();
    use_hook({
        let s = s.clone();
        move || {
            actions::refresh_lists(&s, ui);
            actions::lsp::start(&s, ui);
            if s.app.is_project() {
                actions::project_start(ui);
            }
            let start = start.and_then(|StartNote(p)| p);
            actions::terminal::restore(&s, ui);
            actions::restore_layout(&s, ui, start.as_deref());
            actions::look::apply_zoom(ui);
            bridge::keep_keys();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            if let Err(e) = s.app.watch(move |changes| {
                _ = tx.send(changes);
            }) {
                ui.error(format!("cannot watch the vault for changes: {e}"));
            }
            spawn(async move {
                while let Some(changes) = rx.recv().await {
                    actions::on_changes(&s, ui, &changes);
                }
            });
        }
    });
    // Links for this window: from the system (macOS open-URL events) and
    // from a second `monk-app` started with a link for this vault.
    let recent = try_use_context::<vaults::RecentStore>().map_or_else(Recent::user, |r| r.0);
    let s_links = s.clone();
    use_future(move || {
        let (s, recent) = (s_links.clone(), recent.clone());
        async move {
            let handoff = Handoff::new(recent.dir());
            loop {
                tokio::time::sleep(LINK_TICK).await;
                for url in links::take() {
                    actions::follow_link(&s, ui, &recent, &url, true);
                }
                for url in handoff.take(s.app.root()) {
                    actions::follow_link(&s, ui, &recent, &url, false);
                }
            }
        }
    });
    // Scheduled backups of long-term memory ([memory] backup_every_hours):
    // asked now and then; the library decides whether one is due, and a
    // `monk watch` doing the same is skipped by its lock.
    let s_memory = s.clone();
    use_future(move || {
        let s = s_memory.clone();
        async move {
            if s.app.is_project() || s.app.config().memory.backup_every_hours == 0 {
                return;
            }
            loop {
                let app = s.app.clone();
                match ai::off_thread(move || app.memory_backup_if_due()).await {
                    Some(Ok(Some(done))) => ui.toast(done, false),
                    Some(Err(e)) => ui.error(format!("scheduled memory backup failed: {e}")),
                    _ => {}
                }
                tokio::time::sleep(MEMORY_TICK).await;
            }
        }
    });
    // Terminals: their state and title, and marks on the hidden ones that
    // want the user.
    let s_terms = s.clone();
    use_future(move || actions::terminal::watch(s_terms.clone(), ui));
    // Toasts disappear after a while.
    use_future(move || async move {
        let mut toasts = ui.toasts;
        loop {
            tokio::time::sleep(TOAST_TICK).await;
            let now = Instant::now();
            if toasts.peek().iter().any(|t| t.until <= now) {
                toasts.write().retain(|t| t.until > now);
            }
        }
    });

    // Closing the editor or a dialog removes the focused element, and the
    // keys would then go to the page body, past the shortcuts below. So
    // does opening a dialog from the palette (its field goes away): a
    // dialog without a field of its own is then in the window's focus,
    // and Escape still closes it. A focused field is left alone.
    use_effect(move || {
        let editing = ui.edit.read().is_some();
        let _ = ui.modal.read();
        if !editing {
            bridge::refocus();
        }
    });

    let s_key = s.clone();
    let (sidebar, panel) = {
        let look = ui.appearance.read();
        (look.sidebar.open, look.panel.open)
    };
    let resizing = ui.resizing.read().is_some();
    let (term_open, term_max) = {
        let p = ui.term_panel.read();
        (p.open, p.open && p.maximized)
    };
    rsx! {
        div {
            class: if resizing { "app resizing" } else { "app" },
            tabindex: "-1",
            onmounted: move |e| async move { _ = e.set_focus(true).await; },
            onkeydown: move |e| shortcut(&s_key, ui, e),
            // Ctrl/Cmd+scroll zooms the window; the graph and the canvas
            // take the wheel over them for their own zoom.
            onwheel: move |e| {
                let m = e.modifiers();
                if m.ctrl() || m.meta() {
                    e.prevent_default();
                    actions::look::wheel_zoom(ui, e.delta().strip_units().y);
                }
            },
            onmousemove: move |e| {
                if resizing {
                    actions::look::resize_move(ui, e.client_coordinates().x);
                }
            },
            onmouseup: move |_| actions::look::resize_end(ui),
            onmouseleave: move |_| actions::look::resize_end(ui),
            ThemeStyle {}
            Snippets {}
            system::System {}
            if sidebar {
                panels::Sidebar {}
            }
            main { class: "main",
                StatusBar {}
                if !term_max {
                    layout::Panes {}
                }
                if term_open {
                    terminal::TerminalPanel {}
                }
            }
            if panel {
                panels::RightPanel {}
            }
            Modals {}
            markdown::HoverPreview {}
            Toasts {}
        }
    }
}

/// Window-wide keys. Keys typed in a field reach here too (they bubble),
/// so only chords with Ctrl/Cmd or Alt are taken; which command a chord
/// runs comes from `monk_app::commands` and `[app.hotkeys]`.
fn shortcut(s: &Session, mut ui: Ui, e: KeyboardEvent) {
    let m = e.modifiers();
    if e.key() == Key::Escape && !matches!(*ui.modal.peek(), Modal::None) {
        e.prevent_default();
        ui.modal.set(Modal::None);
        return;
    }
    if !(m.ctrl() || m.meta() || m.alt()) {
        return;
    }
    let Some(chord) = actions::chord_of(&e) else {
        return;
    };
    let keys = Hotkeys::new(&s.app.config().app.hotkeys);
    if let Some(id) = keys.command(&chord) {
        e.prevent_default();
        actions::run_command(s, ui, id);
    }
}

/// The theme's variables, once they differ from what the page started
/// with (the head holds the theme chosen at launch). Before the snippets,
/// so a snippet still wins. Inserted as text; `monk_app::theme` took only
/// variables that load nothing.
#[component]
pub(crate) fn ThemeStyle() -> Element {
    let ui = use_context::<Ui>();
    let css = ui.theme_css.read().clone();
    if css.is_empty() {
        return rsx! {};
    }
    rsx! { style { "{css}" } }
}

/// The user's CSS snippets that are on, as a style element. Inserted as
/// text; `monk_app::snippets` refused any that load something.
#[component]
fn Snippets() -> Element {
    let ui = use_context::<Ui>();
    let css = ui.css.read().clone();
    if css.is_empty() {
        return rsx! {};
    }
    rsx! { style { "{css}" } }
}

/// The live view of the active pane's shown tab.
#[component]
pub(crate) fn ShownView() -> Element {
    let view = ui_view_kind();
    match view {
        Kind::Note => rsx! { editor::NoteEditor {} },
        // Keyed: another file starts with a fresh textarea and window.
        Kind::Code(path) => rsx! { code::CodeView { key: "{path}", path } },
        Kind::Base => rsx! { panels::BaseView {} },
        Kind::File => rsx! { panels::FileView {} },
        Kind::Graph => rsx! { graph::GraphView {} },
        Kind::Research(ResearchTab::Library) => rsx! { library::LibraryView {} },
        Kind::Research(ResearchTab::Claims) => rsx! { claims::ClaimsView {} },
        Kind::Research(ResearchTab::Bridges) => rsx! { bridges::BridgesView {} },
        Kind::Canvas => rsx! { canvas::CanvasView {} },
        // Keyed: another PDF starts on its first page, with an empty form.
        Kind::Pdf(path) => rsx! { pdf::PdfView { key: "{path}", path } },
        Kind::Terminal(tab) => rsx! { terminal::TerminalTab { tab } },
        Kind::Empty => rsx! { EmptyState {} },
    }
}

#[derive(Clone, PartialEq)]
enum Kind {
    Empty,
    Note,
    Code(String),
    Base,
    File,
    Graph,
    Research(ResearchTab),
    Canvas,
    Pdf(String),
    Terminal(String),
}

fn ui_view_kind() -> Kind {
    let ui = use_context::<Ui>();
    match &*ui.view.read() {
        View::Empty => Kind::Empty,
        View::Note(n) if n.is_code() => Kind::Code(n.path.clone()),
        View::Note(_) => Kind::Note,
        View::Base { .. } => Kind::Base,
        View::Image { .. } | View::Other { .. } => Kind::File,
        View::Graph => Kind::Graph,
        View::Research(t) => Kind::Research(*t),
        View::Canvas(_) => Kind::Canvas,
        View::Pdf { path } => Kind::Pdf(path.clone()),
        View::Terminal(tab) => Kind::Terminal(tab.clone()),
    }
}

#[component]
fn EmptyState() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    if s.app.is_project() {
        let count = ui
            .files
            .read()
            .iter()
            .filter(|f| f.kind != monk_vault::FileKind::Folder)
            .count();
        return rsx! {
            div { class: "empty",
                h1 { "{s.name}" }
                p { "A folder open as a project: {count} files. Pick one on the left, or:" }
                ul { class: "keys",
                    li { kbd { "Ctrl" } "+" kbd { "O" } " open a file" }
                    li { kbd { "Ctrl" } "+" kbd { "Shift" } "+" kbd { "F" } " search across files" }
                    li { kbd { "Ctrl" } "+" kbd { "Shift" } "+" kbd { "O" } " other vaults and folders" }
                    li { kbd { "Ctrl" } "+" kbd { "," } " settings" }
                }
            }
        };
    }
    let count = ui.notes.read().len();
    rsx! {
        div { class: "empty",
            h1 { "{s.name}" }
            p { "{count} notes. Pick one on the left, or:" }
            ul { class: "keys",
                li { kbd { "Ctrl" } "+" kbd { "O" } " open a note" }
                li { kbd { "Ctrl" } "+" kbd { "N" } " new note" }
                li { kbd { "Ctrl" } "+" kbd { "D" } " today's note" }
                li { kbd { "Ctrl" } "+" kbd { "Shift" } "+" kbd { "F" } " search" }
                li { kbd { "Ctrl" } "+" kbd { "Shift" } "+" kbd { "O" } " other vaults" }
                li { kbd { "Ctrl" } "+" kbd { "," } " settings" }
            }
        }
    }
}

/// The bar over the panes: the sidebar's toggle when it is hidden, where
/// the open file is, its save state (on a conflict, the two ways out),
/// the zoom when it is not 100%, and the right panel's toggle.
#[component]
fn StatusBar() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let tab = ui.view.read().tab().map(str::to_owned);
    let path = ui.view.read().path().map(str::to_owned);
    let (sidebar, panel, zoom) = {
        let look = ui.appearance.read();
        (look.sidebar.open, look.panel.open, look.zoom)
    };
    let keys = Hotkeys::new(&s.app.config().app.hotkeys);
    let key = |id: &str| keys.chord(id).map(|c| c.label()).unwrap_or_default();
    let (show_key, panel_key, reset_key) = (
        key("sidebar.toggle"),
        key("panel.toggle"),
        key("view.zoom_reset"),
    );
    let status = ui.status.read().clone();
    let crumbs = tab.as_deref().map(breadcrumb).unwrap_or_default();
    let last = crumbs.len().saturating_sub(1);
    let (s_reload, s_keep) = (s.clone(), s.clone());
    rsx! {
        div { class: "status",
            if !sidebar {
                button {
                    class: "icon-button",
                    title: "Show the sidebar ({show_key})",
                    "aria-label": "Show the sidebar",
                    onclick: move |_| actions::look::toggle_side(ui, monk_app::appearance::Which::Sidebar),
                    icons::Icon { name: "sidebar-left" }
                }
            }
            nav { class: "status-path", "aria-label": "Where you are", title: "{tab.clone().unwrap_or_default()}",
                for (i, c) in crumbs.into_iter().enumerate() {
                    span { key: "{i}", class: if i == last { "crumb here" } else { "crumb" },
                        if i > 0 {
                            span { class: "crumb-sep", "aria-hidden": "true", "/ " }
                        }
                        "{c}"
                    }
                }
            }
            if path.is_some() {
                match status {
                    Status::Saved => rsx! { span { class: "status-state", "Saved" } },
                    Status::Dirty => rsx! { span { class: "status-state", "Edited" } },
                    Status::Saving => rsx! { span { class: "status-state", "Saving…" } },
                    Status::Conflict { current } => rsx! {
                        span { class: "status-state conflict", role: "alert",
                            if current.is_some() { "Changed on disk since you opened it." } else { "Deleted on disk." }
                        }
                        button { onclick: move |_| actions::reload(&s_reload, ui), "Load the disk version" }
                        button { class: "danger", onclick: move |_| actions::overwrite(&s_keep, ui), "Keep mine" }
                    },
                }
            }
            github::GithubChip {}
            if (zoom - 1.0).abs() > 0.001 {
                button {
                    class: "zoom-chip",
                    title: "Reset the zoom ({reset_key})",
                    onclick: move |_| actions::look::set_zoom(ui, 1.0),
                    "{monk_app::appearance::zoom_label(zoom)}"
                }
            }
            button {
                class: if panel { "icon-button on" } else { "icon-button" },
                title: if panel { "Hide the right panel ({panel_key})" } else { "Show the right panel ({panel_key})" },
                "aria-label": if panel { "Hide the right panel" } else { "Show the right panel" },
                "aria-pressed": "{panel}",
                onclick: move |_| actions::look::toggle_side(ui, monk_app::appearance::Which::Panel),
                icons::Icon { name: "sidebar-right" }
            }
        }
    }
}

/// A tab's place, as the bar shows it: its folders, then its name
/// without `.md`.
pub(crate) fn breadcrumb(tab: &str) -> Vec<String> {
    if let Some(title) = monk_app::layout::app_tab_title(tab) {
        return vec![title.into()];
    }
    let mut parts: Vec<String> = tab
        .split('/')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    if let Some(last) = parts.last_mut()
        && let Some(stem) = last.strip_suffix(".md")
    {
        *last = stem.to_owned();
    }
    parts
}

#[component]
fn Modals() -> Element {
    let ui = use_context::<Ui>();
    match ui.modal.read().clone() {
        Modal::None => rsx! {},
        Modal::Switcher => rsx! { Switcher {} },
        Modal::NewNote => rsx! { NewNote {} },
        Modal::Vaults => rsx! { Shade { vaults::VaultSwitcher {} } },
        Modal::Settings(start) => rsx! { Shade { settings::Settings { start } } },
        Modal::Palette => rsx! { palette::Palette {} },
        Modal::Workspaces => rsx! { layout::Workspaces {} },
        Modal::Themes => rsx! { Shade { themes::ThemeStore {} } },
        Modal::Github => rsx! { Shade { github::GithubSwitcher {} } },
        Modal::Review => rsx! { Shade { code::ReviewDialog {} } },
        Modal::Plan => rsx! { Shade { research::PlanDialog {} } },
        Modal::Import(tab) => rsx! { Shade { research::ImportDialog { start: tab } } },
        Modal::NewReport => rsx! { Shade { reports::NewReport {} } },
        Modal::Rename(what) => rsx! { Rename { what } },
        Modal::Promote(preview) => rsx! { Promote { preview } },
        Modal::Menu { x, y, block } => rsx! { BlockMenu { x, y, block } },
    }
}

/// A dimmed backdrop; a click on it (not on the box) closes the modal.
#[component]
pub(crate) fn Shade(children: Element) -> Element {
    let ui = use_context::<Ui>();
    let mut modal = ui.modal;
    rsx! {
        div { class: "shade", onclick: move |_| modal.set(Modal::None),
            div { class: "modal", onclick: move |e| e.stop_propagation(), {children} }
        }
    }
}

/// One entry of the quick switcher.
#[derive(Clone, PartialEq)]
struct Pick {
    path: String,
    title: String,
    keys: Vec<String>,
}

/// Quick switcher (Ctrl+O): fuzzy over note titles, aliases and paths, and
/// every other file by name.
#[component]
fn Switcher() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut query = use_signal(String::new);
    let mut selected = use_signal(|| 0usize);
    let picks: Vec<Pick> = {
        let notes = ui.notes.read();
        let files = ui.files.read();
        notes
            .iter()
            .map(|n| Pick {
                path: n.path.clone(),
                title: n.title.clone(),
                keys: [n.title.clone(), n.path.clone()]
                    .into_iter()
                    .chain(n.aliases.iter().cloned())
                    .collect(),
            })
            .chain(
                files
                    .iter()
                    .filter(|f| !matches!(f.kind, FileKind::Folder | FileKind::Note))
                    .map(|f| Pick {
                        path: f.path.clone(),
                        title: f.path.rsplit('/').next().unwrap_or(&f.path).to_owned(),
                        keys: vec![f.path.clone()],
                    }),
            )
            .collect()
    };
    let q = query.read().clone();
    let shown: Vec<Pick> = fuzzy_filter(
        &q,
        &picks,
        |p| p.keys.iter().map(String::as_str).collect(),
        30,
    )
    .into_iter()
    .cloned()
    .collect();
    let sel = (*selected.read()).min(shown.len().saturating_sub(1));

    let (s_key, shown_key) = (s.clone(), shown.clone());
    rsx! {
        Shade {
            input {
                class: "modal-input",
                r#type: "text",
                placeholder: "Open a note or file…",
                "aria-label": "Open a note or file",
                initial_value: "{q}",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                oninput: move |e| {
                    query.set(e.value());
                    selected.set(0);
                },
                onkeydown: move |e| {
                    let n = shown_key.len();
                    match e.key() {
                        Key::ArrowDown if n > 0 => { e.prevent_default(); selected.set((sel + 1) % n); }
                        Key::ArrowUp if n > 0 => { e.prevent_default(); selected.set((sel + n - 1) % n); }
                        Key::Enter => {
                            e.prevent_default();
                            if let Some(p) = shown_key.get(sel) {
                                actions::open(&s_key, ui, &p.path);
                            }
                        }
                        _ => {}
                    }
                },
            }
            div { class: "picks", role: "listbox",
                if shown.is_empty() {
                    div { class: "muted", "Nothing matches." }
                }
                for (i, p) in shown.into_iter().enumerate() {
                    {
                        let s = s.clone();
                        let path = p.path.clone();
                        rsx! {
                            div {
                                key: "{p.path}",
                                class: if i == sel { "pick selected" } else { "pick" },
                                role: "option",
                                onclick: move |_| actions::open(&s, ui, &path),
                                span { class: "pick-title", "{p.title}" }
                                span { class: "pick-path", "{p.path}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The new-note prompt (Ctrl+N): a title, Enter creates it.
#[component]
fn NewNote() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut title = use_signal(String::new);
    rsx! {
        Shade {
            div { class: "modal-title", "New note" }
            input {
                class: "modal-input",
                r#type: "text",
                placeholder: "Title",
                "aria-label": "Title of the new note",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                oninput: move |e| title.set(e.value()),
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        e.prevent_default();
                        let t = title.peek().trim().to_owned();
                        if !t.is_empty() {
                            actions::new_note(&s, ui, &t);
                        }
                    }
                },
            }
        }
    }
}

/// Rename a note (a vault path, so it can move too) or a heading. Enter
/// shows the plan, with every link that follows, for review.
#[component]
fn Rename(what: crate::state::Renaming) -> Element {
    use crate::state::Renaming;
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let (title, start, label) = match &what {
        Renaming::Note(path) => (
            "Rename or move note".to_owned(),
            path.trim_end_matches(".md").to_owned(),
            "New path of the note, without .md",
        ),
        Renaming::Heading { text, .. } => (
            format!("Rename heading {text}"),
            text.clone(),
            "New text of the heading",
        ),
    };
    let mut to = use_signal(|| start.clone());
    rsx! {
        Shade {
            div { class: "modal-title", "{title}" }
            input {
                class: "modal-input",
                r#type: "text",
                initial_value: "{start}",
                "aria-label": "{label}",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                oninput: move |e| to.set(e.value()),
                onkeydown: move |e| {
                    if e.key() != Key::Enter {
                        return;
                    }
                    e.prevent_default();
                    let new = to.peek().trim().to_owned();
                    if new.is_empty() {
                        return;
                    }
                    let plan = match &what {
                        Renaming::Note(path) => s.app.plan_rename_note(path, &new),
                        Renaming::Heading { path, text } => s.app.plan_rename_heading(path, text, &new),
                    };
                    match plan {
                        Ok(plan) => actions::research::review(ui, plan),
                        Err(e) => ui.error(e.to_string()),
                    }
                },
            }
            p { class: "muted", "Links to it are rewritten. You review every change first." }
        }
    }
}

/// Promote the open note to long-term memory: what the dry run found,
/// then **Promote** writes it in one transaction (docs/memory.md).
#[component]
fn Promote(preview: monk_app::memory::PromotePreview) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut modal = ui.modal;
    let what = match preview.outcome {
        "new" => "It is not in long-term memory yet: it will be added.",
        "kept" => "The copy in memory is newer than this note: it is kept as it is.",
        _ => "It is in long-term memory: the copy there will be updated.",
    };
    let bodies = match preview.bodies {
        true => "Its title, tags, properties, links and body go.",
        false => "Its title, tags, properties and links go; not its body ([memory] bodies).",
    };
    let staged = format!(
        "With {} entit(ies), {} tag(s) and {} link(s).",
        preview.entities, preview.tags, preview.links
    );
    let path = preview.path.clone();
    rsx! {
        Shade {
            div { class: "modal-title", "Promote to long-term memory" }
            p { "{preview.key}" }
            p { class: "muted", "{what}" }
            p { class: "muted", "{bodies} {staged}" }
            div { class: "actions",
                button { onclick: move |_| modal.set(Modal::None), "Cancel" }
                if preview.outcome != "kept" {
                    button {
                        onclick: move |_| {
                            modal.set(Modal::None);
                            match s.app.promote(&path) {
                                Ok(done) => ui.toast(done, false),
                                Err(e) => ui.error(e.to_string()),
                            }
                        },
                        "Promote"
                    }
                }
            }
        }
    }
}

/// What a block's menu does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MenuAction {
    Turn(BlockKind),
    Duplicate,
    Up,
    Down,
    Delete,
}

/// The change a menu action makes to `text`, or `None` when it does
/// nothing (moving the first block up). `block` must be one of
/// `blocks_of(text)`.
pub(crate) fn menu_change(text: &str, block: &Block, action: MenuAction) -> Option<Change> {
    match action {
        MenuAction::Turn(kind) => {
            let turned = turn_into(block.text(text), kind);
            (turned != block.text(text)).then(|| Change::new(block.from, block.to, turned))
        }
        MenuAction::Duplicate => Some(blocks::duplicate(text, block)),
        MenuAction::Delete => Some(blocks::delete(text, block)),
        MenuAction::Up | MenuAction::Down => {
            let all = blocks_of(text);
            let index = all.iter().position(|b| b.from == block.from)?;
            blocks::move_by(text, &all, index, action == MenuAction::Up).map(|m| m.change)
        }
    }
}

/// The menu of a block's handle: turn into, duplicate, move, delete.
#[component]
fn BlockMenu(x: f64, y: f64, block: Block) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut modal = ui.modal;
    let run = move |action: MenuAction| {
        let s = s.clone();
        move |_: MouseEvent| {
            modal.set(Modal::None);
            let Some(note) = ui.note() else { return };
            // The block must still be where the menu was opened.
            if !blocks_of(&note.text).contains(&block) {
                return ui.error("The note changed; open the menu again.");
            }
            if let Some(change) = menu_change(&note.text, &block, action) {
                actions::end_edit(ui);
                actions::apply_change(&s, ui, &change);
            }
        }
    };
    // Keep the menu inside the window (about 15 rows of 28 px).
    let style = format!(
        "left: {}px; top: max(4px, min({}px, calc(100vh - 440px)))",
        x.max(4.0),
        y
    );
    rsx! {
        div { class: "menu-shade", onclick: move |_| modal.set(Modal::None),
            div { class: "menu", role: "menu", style, onclick: move |e| e.stop_propagation(),
                for (kind, label) in BlockKind::ALL {
                    button { class: "menu-item", role: "menuitem", onclick: run(MenuAction::Turn(kind)), "Turn into {label}" }
                }
                div { class: "menu-sep" }
                button { class: "menu-item", role: "menuitem", onclick: run(MenuAction::Duplicate), "Duplicate" }
                button { class: "menu-item", role: "menuitem", onclick: run(MenuAction::Up), "Move up" }
                button { class: "menu-item", role: "menuitem", onclick: run(MenuAction::Down), "Move down" }
                div { class: "menu-sep" }
                button { class: "menu-item danger", role: "menuitem", onclick: run(MenuAction::Delete), "Delete" }
            }
        }
    }
}

#[component]
fn Toasts() -> Element {
    let ui = use_context::<Ui>();
    let toasts = ui.toasts.read().clone();
    rsx! {
        div { class: "toasts",
            for t in toasts {
                div {
                    key: "{t.id}",
                    class: if t.error { "toast error" } else { "toast" },
                    role: if t.error { "alert" } else { "status" },
                    "{t.text}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
