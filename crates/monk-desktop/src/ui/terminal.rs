//! The terminal panel and terminal views (docs/terminal.md). Drawing and
//! wiring only: the screen comes from `monk_term` snapshots, the list's
//! rules from `monk_app::terminal`, the work from `actions::terminal`.
//!
//! A view draws one row of spans per screen line (text inserted as text,
//! never HTML) and the cursor over them, and takes the keyboard through a
//! hidden text box, so input methods (Vietnamese Telex, Japanese...) and
//! pastes work as in any field.

use std::time::Duration;

use dioxus::html::input_data::MouseButton as DomButton;
use dioxus::prelude::*;
use monk_app::commands::Hotkeys;
use monk_app::terminal::{Place, State, TermInfo, id_of_tab};
use monk_term::{Color, Key as TermKey, Link, MouseButton, Palette, Row, Snapshot, Style};

use crate::actions::terminal as act;
use crate::bridge;
use crate::session::Session;
use crate::state::Ui;
use crate::ui::icons::Icon;

/// At most this often a view redraws: 30 frames a second.
const FRAME: Duration = Duration::from_millis(33);

/// Window commands that stay the window's when a terminal has the
/// keyboard; every other chord goes to the program (Ctrl+D, Ctrl+R...).
const WINDOW_COMMANDS: &[&str] = &[
    "palette.open",
    "terminal.toggle",
    "terminal.new",
    "terminal.attention",
    "tab.next",
    "tab.prev",
    "pane.next",
    "sidebar.toggle",
    "panel.toggle",
    "view.zoom_in",
    "view.zoom_out",
    "view.zoom_reset",
];

/// The panel under the panes: the shown terminal, and the list of the
/// panel's terminals on the right, as in VS Code.
#[component]
pub(crate) fn TerminalPanel() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let panel = *ui.term_panel.read();
    let terms = ui.terms.read().clone();
    let in_panel: Vec<TermInfo> = terms
        .list
        .iter()
        .filter(|t| t.place == Place::Panel)
        .cloned()
        .collect();
    let active = terms.active.filter(|a| in_panel.iter().any(|t| t.id == *a));
    let mut menu = use_signal(|| false);
    let mut worktree = use_signal(|| false);
    let mut drag = use_signal(|| None::<(f64, u32)>);
    let project = s.app.is_project();
    let style = if panel.maximized {
        "flex: 1 1 auto;".to_owned()
    } else {
        format!("height: {}px;", panel.height)
    };
    let keys = Hotkeys::new(&s.app.config().app.hotkeys);
    let key = |id: &str| {
        keys.chord(id)
            .map(|c| format!(" ({})", c.label()))
            .unwrap_or_default()
    };
    let (new_key, toggle_key) = (key("terminal.new"), key("terminal.toggle"));
    let size_icon: &'static str = if panel.maximized {
        "restore"
    } else {
        "maximize"
    };
    let agent_title = if project {
        "New agent terminal (Claude Code)"
    } else {
        "New agent terminal (Claude Code, reviewed: its changes to the vault wait for you)"
    };
    let profiles = if *menu.read() {
        act::profiles(&s, ui)
    } else {
        Vec::new()
    };
    let (s1, s2, s3, s4, s5, s6, s7) = (
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
        s.clone(),
    );
    rsx! {
        section { class: if panel.maximized { "term-panel maximized" } else { "term-panel" }, style, "aria-label": "Terminals",
            div {
                class: "term-resize",
                title: "Drag to resize",
                onmousedown: move |e| drag.set(Some((e.client_coordinates().y, panel.height))),
            }
            if let Some((y0, h0)) = *drag.read() {
                div {
                    class: "term-drag-cover",
                    onmousemove: move |e| {
                        let h = (f64::from(h0) + y0 - e.client_coordinates().y).clamp(80.0, 2000.0);
                        let mut p = ui.term_panel;
                        p.write().height = h as u32;
                    },
                    onmouseup: move |_| {
                        drag.set(None);
                        act::save(&s7, ui);
                    },
                }
            }
            header { class: "term-head",
                span { class: "term-head-title",
                    Icon { name: "terminal" }
                    "Terminal"
                }
                span { class: "github-spacer" }
                button {
                    class: "icon-button",
                    title: "New terminal{new_key}",
                    "aria-label": "New terminal",
                    onclick: move |_| act::new_terminal(&s1, ui, None),
                    Icon { name: "plus" }
                }
                button {
                    class: "icon-button",
                    title: "{agent_title}",
                    "aria-label": "New agent terminal",
                    onclick: move |_| act::new_agent(&s2, ui),
                    Icon { name: "agent" }
                }
                if project {
                    button {
                        class: "icon-button",
                        title: "New agent in its own git worktree, so agents do not edit the same files",
                        "aria-label": "New agent in a worktree",
                        onclick: move |_| worktree.set(!worktree()),
                        Icon { name: "branch" }
                    }
                }
                button {
                    class: "icon-button",
                    title: "Choose what to run",
                    "aria-label": "Choose what to run",
                    "aria-expanded": "{menu()}",
                    onclick: move |_| menu.set(!menu()),
                    Icon { name: "chevron-down" }
                }
                if let Some(id) = active {
                    button {
                        class: "icon-button",
                        title: "Move to an editor tab (split the pane to watch several)",
                        "aria-label": "Move to an editor tab",
                        onclick: move |_| act::to_editor(&s3, ui, id),
                        Icon { name: "to-editor" }
                    }
                    button {
                        class: "icon-button",
                        title: "Close the terminal (its program is stopped)",
                        "aria-label": "Close the terminal",
                        onclick: move |_| act::kill(&s4, ui, id),
                        Icon { name: "close" }
                    }
                }
                button {
                    class: "icon-button",
                    title: if panel.maximized { "Restore the panel's size" } else { "Maximize the panel" },
                    "aria-label": if panel.maximized { "Restore the panel's size" } else { "Maximize the panel" },
                    onclick: move |_| {
                        let mut p = ui.term_panel;
                        let m = p.peek().maximized;
                        p.write().maximized = !m;
                    },
                    Icon { name: size_icon }
                }
                button {
                    class: "icon-button",
                    title: "Hide the panel{toggle_key}; terminals keep running",
                    "aria-label": "Hide the panel",
                    onclick: move |_| act::toggle_panel(&s5, ui),
                    Icon { name: "chevron-down" }
                }
            }
            if menu() {
                div { class: "term-menu", role: "menu",
                    for p in profiles {
                        {
                            let s = s6.clone();
                            let id = p.id.clone();
                            let icon: &'static str = if p.agent { "agent" } else { "terminal" };
                            rsx! {
                                button {
                                    key: "{p.id}",
                                    role: "menuitem",
                                    title: "{p.note}",
                                    onclick: move |_| {
                                        menu.set(false);
                                        act::new_terminal(&s, ui, Some(&id));
                                    },
                                    Icon { name: icon }
                                    span { "{p.name}" }
                                    if p.reviewed { span { class: "kind-badge", "reviewed" } }
                                }
                            }
                        }
                    }
                }
            }
            if worktree() {
                WorktreeForm { on_done: move |()| worktree.set(false) }
            }
            div { class: "term-body",
                div { class: "term-main",
                    match active {
                        Some(id) => rsx! { TerminalView { key: "{id}", id } },
                        None => rsx! {
                            div { class: "empty",
                                "No terminal here. "
                                button { onclick: move |_| act::new_terminal(&s, ui, None), "New terminal" }
                            }
                        },
                    }
                }
                if in_panel.len() > 1 {
                    TermList { list: in_panel, active }
                }
            }
        }
    }
}

/// The name of a new worktree agent.
#[component]
fn WorktreeForm(on_done: EventHandler<()>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut name = use_signal(String::new);
    let go = move |s: &Session| {
        let n = name.peek().clone();
        if !n.trim().is_empty() {
            act::new_worktree_agent(s, ui, &n);
            on_done.call(());
        }
    };
    let s2 = s.clone();
    rsx! {
        div { class: "term-worktree",
            span { "A branch and folder of its own for the agent: " }
            input {
                class: "modal-input",
                r#type: "text",
                placeholder: "fix-login-bug",
                "aria-label": "Worktree name",
                onmounted: move |e| async move { _ = e.set_focus(true).await; },
                oninput: move |e| name.set(e.value()),
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        go(&s);
                    } else if e.key() == Key::Escape {
                        on_done.call(());
                    }
                    e.stop_propagation();
                },
            }
            button { class: "primary", onclick: move |_| go(&s2), "Start agent" }
            button { onclick: move |_| on_done.call(()), "Cancel" }
        }
    }
}

/// The panel's terminals, one per line, with their state and marks.
#[component]
pub(crate) fn TermList(list: Vec<TermInfo>, active: Option<u64>) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut renaming = use_signal(|| None::<u64>);
    rsx! {
        ul { class: "term-list", role: "tablist", "aria-label": "Terminals in the panel",
            for t in list {
                {
                    let id = t.id;
                    let (s_click, s_rename, s_kill, s_wt) = (s.clone(), s.clone(), s.clone(), s.clone());
                    let shown = active == Some(id);
                    let (dot, dot_title) = match t.state {
                        State::Running => ("term-dot running", "Running".to_owned()),
                        State::Exited(Some(c)) => ("term-dot exited", format!("Ended (exit code {c})")),
                        State::Exited(None) => ("term-dot exited", "Ended".to_owned()),
                        State::NotStarted => ("term-dot idle", "Not started".to_owned()),
                    };
                    let label = t.label();
                    let icon: &'static str = if t.profile.agent { "agent" } else { "terminal" };
                    let tip = match &t.worktree {
                        Some(w) => format!("{} \u{2014} branch {}, {}", t.profile.name, w.branch, t.cwd.display()),
                        None => format!("{} \u{2014} {}", t.profile.name, t.cwd.display()),
                    };
                    rsx! {
                        li {
                            key: "{id}",
                            role: "tab",
                            "aria-selected": "{shown}",
                            class: if shown { "term-item shown" } else { "term-item" },
                            title: "{tip}",
                            onclick: move |_| act::activate(&s_click, ui, id),
                            ondoubleclick: move |_| renaming.set(Some(id)),
                            Icon { name: icon }
                            span { class: "{dot}", title: "{dot_title}" }
                            if *renaming.read() == Some(id) {
                                input {
                                    class: "term-rename",
                                    r#type: "text",
                                    initial_value: "{t.name}",
                                    "aria-label": "Terminal name",
                                    onmounted: move |e| async move { _ = e.set_focus(true).await; },
                                    onclick: move |e| e.stop_propagation(),
                                    onkeydown: move |e| {
                                        e.stop_propagation();
                                        if e.key() == Key::Escape {
                                            renaming.set(None);
                                        }
                                    },
                                    onchange: move |e| {
                                        act::rename(&s_rename, ui, id, &e.value());
                                        renaming.set(None);
                                    },
                                }
                            } else {
                                span { class: "term-label", "{label}" }
                            }
                            if t.worktree.is_some() {
                                span { class: "kind-badge", title: "Runs in its own git worktree", "worktree" }
                                if matches!(t.state, State::Exited(_) | State::NotStarted) {
                                    button {
                                        class: "link-button",
                                        title: "git worktree remove: refused while it has uncommitted changes; the branch is kept",
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            act::remove_worktree(&s_wt, ui, id);
                                        },
                                        "Remove"
                                    }
                                }
                            }
                            if t.attention {
                                span { class: "term-attention", title: "Wants you: it rang, finished, or went quiet", "\u{25cf}" }
                            }
                            button {
                                class: "icon-button term-item-close",
                                title: "Close the terminal",
                                "aria-label": "Close the terminal {label}",
                                onclick: move |e| {
                                    e.stop_propagation();
                                    act::kill(&s_kill, ui, id);
                                },
                                Icon { name: "close" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Terminal `id`'s screen, live, wherever it is shown (the panel, or an
/// editor tab in any pane, so several agents can be watched at once).
#[component]
pub(crate) fn TerminalView(id: u64) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let hub = act::hub(ui);
    let mut snap = use_signal(Snapshot::default);
    let mut cell = use_signal(|| (8.0_f64, 17.0_f64));
    let mut composing = use_signal(|| false);
    let mut pasting = use_signal(|| false);
    let mut composed = use_signal(|| None::<String>);
    let mut dragging = use_signal(|| None::<(u16, u16)>);
    let mut wheel_rest = use_signal(|| 0.0_f64);
    let info = ui.terms.read().get(id).cloned();
    let running = hub.get(id).is_some();

    // Redraw when the reader thread says the screen changed, at most one
    // frame per FRAME; a hidden view is not mounted and does not draw.
    let hub_loop = hub.clone();
    use_future(move || {
        let hub = hub_loop.clone();
        async move {
            let mut last = u64::MAX;
            loop {
                let Some(e) = hub.get(id) else {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                };
                let g = e.term.generation();
                if g != last {
                    last = g;
                    snap.set(e.term.snapshot());
                }
                let _ = tokio::time::timeout(Duration::from_millis(500), e.wake.notified()).await;
                tokio::time::sleep(FRAME).await;
            }
        }
    });
    use_effect(move || {
        let _ = running;
        bridge::watch_term(id);
    });

    let Some(info) = info else {
        return rsx! { div { class: "empty", "This terminal was closed." } };
    };
    let screen = snap.read().clone();
    let term = hub.get(id).map(|e| e.term);
    let hub_size = hub.clone();
    let (t_key, t_input, t_comp, t_mouse, t_move, t_up, t_wheel, t_dbl) = (
        term.clone(),
        term.clone(),
        term.clone(),
        term.clone(),
        term.clone(),
        term.clone(),
        term.clone(),
        term.clone(),
    );
    let t_size = term.clone();
    let s_key = s.clone();
    let s_link = s.clone();
    let s_start = s.clone();
    let cell_at = move |x: f64, y: f64| -> (u16, u16) {
        let (cw, ch) = *cell.peek();
        let col = ((x - 6.0).max(0.0) / cw) as u16;
        let line = ((y - 2.0).max(0.0) / ch) as u16;
        (line, col)
    };
    let palette = match ui.appearance.read().mode {
        monk_app::theme::Mode::Light => Palette::light(),
        _ => Palette::default(),
    };
    let ended = match info.state {
        State::Exited(code) => Some(code),
        _ => None,
    };
    rsx! {
        div { class: "term-view", "data-term": "{id}",
            div {
                class: "term-screen",
                style: "--term-cols: {screen.cols};",
                for (i , row) in screen.lines.iter().enumerate() {
                    TermRow { key: "{i}", row: row.clone(), palette }
                }
                if let Some(c) = screen.cursor {
                    div {
                        class: match c.shape {
                            monk_term::CursorShape::Block => "term-cursor block",
                            monk_term::CursorShape::Underline => "term-cursor underline",
                            monk_term::CursorShape::Beam => "term-cursor beam",
                            monk_term::CursorShape::HollowBlock => "term-cursor hollow",
                        },
                        style: "left: calc(6px + {c.col}ch); top: calc(2px + {c.line} * var(--term-line));",
                    }
                }
                // The mouse layer: clicks select or go to the program.
                div {
                    class: "term-hit",
                    onmousedown: move |e| {
                        bridge::focus_term(id);
                        let Some(t) = &t_mouse else { return };
                        let p = e.element_coordinates();
                        let (line, col) = cell_at(p.x, p.y);
                        let m = e.modifiers();
                        let k = TermKey { key: "", ctrl: m.ctrl(), alt: m.alt(), shift: m.shift(), meta: m.meta() };
                        let button = match e.trigger_button() {
                            Some(DomButton::Secondary) => MouseButton::Right,
                            Some(DomButton::Auxiliary) => MouseButton::Middle,
                            _ => MouseButton::Left,
                        };
                        if m.ctrl() || m.meta() {
                            let text = screen_line(&snap.peek(), line);
                            if let Some(link) = monk_term::link_at(&text, usize::from(col)) {
                                open_link(&s_link, ui, &info_cwd(ui, id), link);
                            }
                            return;
                        }
                        if t.mouse(button, true, line, col, &k) {
                            return;
                        }
                        if button == MouseButton::Left {
                            t.select_start(line, col, false);
                            dragging.set(Some((line, col)));
                        }
                    },
                    onmousemove: move |e| {
                        let (Some(t), Some(_)) = (&t_move, *dragging.peek()) else { return };
                        let p = e.element_coordinates();
                        let (line, col) = cell_at(p.x, p.y);
                        t.select_to(line, col);
                    },
                    onmouseup: move |e| {
                        let Some(t) = &t_up else { return };
                        let p = e.element_coordinates();
                        let (line, col) = cell_at(p.x, p.y);
                        match dragging.take() {
                            Some(start) if start == (line, col) => t.clear_selection(),
                            Some(_) => {}
                            None => {
                                let m = e.modifiers();
                                let k = TermKey { key: "", ctrl: m.ctrl(), alt: m.alt(), shift: m.shift(), meta: m.meta() };
                                t.mouse(MouseButton::Left, false, line, col, &k);
                            }
                        }
                    },
                    ondoubleclick: move |e| {
                        let Some(t) = &t_dbl else { return };
                        let p = e.element_coordinates();
                        let (line, col) = cell_at(p.x, p.y);
                        t.select_start(line, col, true);
                        t.select_to(line, col);
                    },
                    onwheel: move |e| {
                        let Some(t) = &t_wheel else { return };
                        e.prevent_default();
                        let (_, ch) = *cell.peek();
                        let dy = -e.delta().strip_units().y / ch + *wheel_rest.peek();
                        let lines = dy.trunc();
                        wheel_rest.set(dy - lines);
                        if lines != 0.0 {
                            let p = e.element_coordinates();
                            let (line, col) = cell_at(p.x, p.y);
                            let m = e.modifiers();
                            let k = TermKey { key: "", ctrl: m.ctrl(), alt: m.alt(), shift: m.shift(), meta: m.meta() };
                            t.wheel(lines as i32, line, col, &k);
                        }
                    },
                }
            }
            if !running || ended.is_some() {
                div { class: "term-over",
                    match ended {
                        Some(Some(code)) => rsx! { span { "{info.profile.name} ended (exit code {code})." } },
                        Some(None) => rsx! { span { "{info.profile.name} ended." } },
                        None => rsx! { span { "{info.profile.name} is not running." } },
                    }
                    button { class: "primary", onclick: move |_| act::start(&s_start, ui, id),
                        if ended.is_some() { "Run again" } else { "Start" }
                    }
                }
            }
            span { class: "term-measure", "aria-hidden": "true", "MMMMMMMMMM" }
            input {
                class: "term-size",
                r#type: "hidden",
                oninput: move |e| {
                    let v: Vec<f64> = e.value().split(',').filter_map(|x| x.parse().ok()).collect();
                    if let [cols, rows, cw, ch] = v[..] {
                        cell.set((cw, ch));
                        let (cols, rows) = (cols as u16, rows as u16);
                        hub_size.measured(cols, rows);
                        if let Some(t) = &t_size {
                            t.resize(cols, rows, cw.round() as u16, ch.round() as u16);
                        }
                    }
                },
            }
            textarea {
                class: "term-input",
                "aria-label": "Terminal {info.label()}: type here",
                autocomplete: "off",
                spellcheck: "false",
                onfocus: {
                    let t = term.clone();
                    move |_| if let Some(t) = &t { t.focus(true) }
                },
                onblur: {
                    let t = term.clone();
                    move |_| if let Some(t) = &t { t.focus(false) }
                },
                onkeydown: move |e| key_down(&s_key, t_key.as_deref(), &e, pasting),
                onpaste: move |_| pasting.set(true),
                oncompositionstart: move |_| composing.set(true),
                oncompositionend: move |e| {
                    composing.set(false);
                    let text = e.data().data();
                    if let Some(t) = &t_comp && !text.is_empty() {
                        t.type_text(&text);
                        composed.set(Some(text));
                    }
                    bridge::clear_term_input(id);
                },
                oninput: move |e| {
                    if *composing.peek() {
                        return;
                    }
                    let text = e.value();
                    if text.is_empty() {
                        return;
                    }
                    // Some engines send the composed text again after
                    // the composition ended: it was sent already.
                    if composed.take().as_deref() == Some(text.as_str()) {
                        bridge::clear_term_input(id);
                        return;
                    }
                    if let Some(t) = &t_input {
                        if pasting.take() {
                            t.paste(&text);
                        } else {
                            t.type_text(&text);
                        }
                    }
                    bridge::clear_term_input(id);
                },
            }
        }
    }
}

/// The folder terminal `id` runs in, for paths it prints.
fn info_cwd(ui: Ui, id: u64) -> std::path::PathBuf {
    ui.terms
        .peek()
        .get(id)
        .map(|t| t.cwd.clone())
        .unwrap_or_default()
}

/// Screen line `line`'s text.
fn screen_line(s: &Snapshot, line: u16) -> String {
    s.lines
        .get(usize::from(line))
        .map(Row::text)
        .unwrap_or_default()
}

/// Open what a Ctrl/Cmd+click found: a web address in the browser, a file
/// in the vault or project in Monk, any other file with the system.
fn open_link(s: &Session, ui: Ui, cwd: &std::path::Path, link: Link) {
    match link {
        Link::Url(url) => {
            if let Err(e) = crate::open::external(&url) {
                ui.error(format!("cannot open {url}: {e}"));
            }
        }
        Link::File { path, .. } => {
            let full = cwd.join(&path);
            let root = s.app.root();
            let inside = full.canonicalize().ok().and_then(|f| {
                f.strip_prefix(root.canonicalize().ok()?)
                    .ok()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
            });
            match inside {
                Some(rel) => crate::actions::open(s, ui, &rel),
                None => ui.toast(format!("{path} is not in this folder"), false),
            }
        }
    }
}

/// A key pressed in a terminal: the window keeps a few chords; copy and
/// paste have their own; everything else goes to the program, and does
/// not reach the window's shortcuts.
fn key_down(
    s: &Session,
    term: Option<&monk_term::Terminal>,
    e: &KeyboardEvent,
    mut pasting: Signal<bool>,
) {
    if e.is_composing() {
        return;
    }
    let m = e.modifiers();
    if (m.ctrl() || m.meta() || m.alt())
        && let Some(chord) = crate::actions::chord_of(e)
        && let Some(cmd) = Hotkeys::new(&s.app.config().app.hotkeys).command(&chord)
        && WINDOW_COMMANDS.contains(&cmd)
    {
        return;
    }
    let key = e.key().to_string();
    let lower = key.to_lowercase();
    let mac = cfg!(target_os = "macos");
    // Copy: Ctrl+Shift+C (Cmd+C on macOS) copies the selection.
    if lower == "c" && ((mac && m.meta()) || (!mac && m.ctrl() && m.shift())) {
        e.prevent_default();
        e.stop_propagation();
        if let Some(text) = term.and_then(|t| t.selection_text()) {
            bridge::copy_text(&text);
        }
        return;
    }
    // Paste: Ctrl+Shift+V (Cmd+V on macOS) lets the text box take it.
    if lower == "v" && ((mac && m.meta()) || (!mac && m.ctrl() && m.shift())) {
        pasting.set(true);
        e.stop_propagation();
        return;
    }
    let Some(t) = term else {
        return;
    };
    // Option on macOS types characters (Option+e, ...): keep them.
    let alt = m.alt() && !(mac && key.chars().count() == 1 && !key.is_ascii());
    let k = TermKey {
        key: &key,
        ctrl: m.ctrl(),
        alt,
        shift: m.shift(),
        meta: m.meta(),
    };
    if t.key(&k) {
        e.prevent_default();
        e.stop_propagation();
    }
}

/// One screen line. Equal rows are not drawn again.
#[component]
fn TermRow(row: Row, palette: Palette) -> Element {
    rsx! {
        div { class: "term-row",
            for (i , run) in row.runs.iter().enumerate() {
                span { key: "{i}", class: class_of(&run.style), style: style_of(&run.style, &palette), "{run.text}" }
            }
        }
    }
}

/// The classes of a style: the theme's ANSI colours and the attributes.
pub(super) fn class_of(s: &Style) -> String {
    let mut c = String::new();
    if let Color::Ansi(n) = s.fg {
        c.push_str(&format!("fg{n} "));
    }
    if let Color::Ansi(n) = s.bg {
        c.push_str(&format!("bg{n} "));
    }
    if s.fg == Color::Bg {
        c.push_str("fgbg ");
    }
    if s.bg == Color::Fg {
        c.push_str("bgfg ");
    }
    for (on, name) in [
        (s.bold, "b"),
        (s.italic, "i"),
        (s.underline, "u"),
        (s.dim, "d"),
        (s.strike, "s"),
        (s.selected, "sel"),
    ] {
        if on {
            c.push_str(name);
            c.push(' ');
        }
    }
    c.trim_end().to_owned()
}

/// Inline colours for what the theme does not name: xterm's 256 colours
/// and true colours.
pub(super) fn style_of(s: &Style, p: &Palette) -> String {
    let rgb = |c: Color| match c {
        Color::Indexed(i) => Some(p.xterm(i)),
        Color::Rgb(r, g, b) => Some((r, g, b)),
        _ => None,
    };
    let mut out = String::new();
    if let Some((r, g, b)) = rgb(s.fg) {
        out.push_str(&format!("color:#{r:02x}{g:02x}{b:02x};"));
    }
    if let Some((r, g, b)) = rgb(s.bg) {
        out.push_str(&format!("background:#{r:02x}{g:02x}{b:02x};"));
    }
    out
}

/// The terminal a tab shows, drawn in a pane.
#[component]
pub(crate) fn TerminalTab(tab: String) -> Element {
    match id_of_tab(&tab) {
        Some(id) => rsx! { TerminalView { key: "{id}", id } },
        None => rsx! { div { class: "empty", "Not a terminal." } },
    }
}
