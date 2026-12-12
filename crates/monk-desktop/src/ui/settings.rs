//! The settings view (Ctrl+,): the keys `monk_app::settings` offers, a
//! page per section. Edits are collected across pages, shown as a diff of
//! `.monk/config.toml`, and written only when confirmed. The AI and
//! Embeddings pages are `ui::ai`.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use monk_app::appearance::{ACCENTS, Which, zoom_label};
use monk_app::settings::{self, ConfigChange, Field, Kind, Section};
use monk_app::theme::{Hsl, Mode};
use monk_vault::diff::DiffLine;

use crate::actions;
use crate::session::Session;
use crate::state::{Modal, Ui};
use crate::ui::ai::{AiSettings, EmbedSettings};
use crate::ui::themes::ThemePreview;

#[component]
pub fn Settings(start: Section) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    // A project has no vault config: only the app-wide pages.
    let project = s.app.is_project();
    let fields = use_hook({
        let root = s.app.root().to_path_buf();
        move || match project {
            true => Ok(Vec::new()),
            false => settings::fields(&root).map_err(|e| e.to_string()),
        }
    });
    let edits = use_signal(BTreeMap::<String, String>::new);
    let mut review = use_signal(|| None::<ConfigChange>);
    let mut problem = use_signal(|| None::<String>);
    let mut section = use_signal(|| match project && !start.in_project() {
        true => Section::Appearance,
        false => start,
    });
    let sections: Vec<Section> = Section::ALL
        .iter()
        .copied()
        .filter(|s| !project || s.in_project())
        .collect();

    let fields = match fields {
        Ok(f) => f,
        Err(e) => {
            return rsx! {
                div { class: "modal-title", "Settings" }
                div { class: "notice", role: "alert", "{e}" }
            };
        }
    };
    let root = s.app.root().to_path_buf();
    let root_save = root.clone();
    let mut modal = ui.modal;
    let here = section();
    let on_page: Vec<Field> = fields
        .iter()
        .filter(|f| f.setting.section == here)
        .cloned()
        .collect();
    rsx! {
        div { class: "modal-title", "Settings" }
        if here.app_wide() {
            p { class: "muted", "Saved for every vault and folder on this computer, and applied at once." }
        } else {
            p { class: "muted", "Saved in .monk/config.toml. Graph settings apply the next time the vault opens; AI settings, to the next question." }
        }
        if let Some(change) = review() {
            if change.hunks.is_empty() {
                div { class: "muted", "Nothing changed." }
            } else {
                div { class: "diff", "aria-label": "Changes to .monk/config.toml",
                    for (h, hunk) in change.hunks.iter().enumerate() {
                        for (i, (n, line)) in hunk.numbered().into_iter().enumerate() {
                            {
                                let (class, mark, text) = match line {
                                    DiffLine::Added(t) => ("diff-line add", "+", t.clone()),
                                    DiffLine::Removed(t) => ("diff-line del", "-", t.clone()),
                                    DiffLine::Context(t) => ("diff-line", " ", t.clone()),
                                };
                                rsx! {
                                    div { key: "{h}-{i}", class,
                                        span { class: "diff-n", "{n}" }
                                        span { class: "diff-mark", "{mark}" }
                                        span { "{text}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "actions",
                button { onclick: move |_| review.set(None), "Back" }
                if !change.hunks.is_empty() {
                    button {
                        onclick: move |_| match settings::apply(&root_save, &change) {
                            Ok(()) => {
                                let agent = edits.peek().keys().any(|k| k.starts_with("agent."));
                                modal.set(Modal::None);
                                ui.toast("Settings saved", false);
                                if agent {
                                    crate::actions::chat_reload(ui);
                                }
                            }
                            Err(e) => ui.error(e.to_string()),
                        },
                        "Save"
                    }
                }
            }
        } else {
            div { class: "settings-layout",
                nav { class: "settings-nav", "aria-label": "Settings sections",
                    for sec in sections {
                        button {
                            key: "{sec.label()}",
                            class: if sec == here { "on" } else { "" },
                            "aria-current": if sec == here { "page" } else { "false" },
                            onclick: move |_| section.set(sec),
                            "{sec.label()}"
                        }
                    }
                }
                div { class: "settings", key: "{here.label()}",
                    match here {
                        Section::Ai => rsx! { AiSettings { fields: on_page, edits } },
                        Section::Embeddings => rsx! { EmbedSettings { fields: on_page, edits } },
                        Section::Appearance => rsx! { AppearancePage {} },
                        Section::Code => rsx! { CodePage {} },
                        Section::About => rsx! { About {} },
                        Section::Memory => rsx! {
                            MemoryPage {}
                            for f in on_page {
                                SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
                            }
                        },
                        Section::General => rsx! {
                            for f in on_page {
                                SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
                            }
                            ResearchTypes {}
                        },
                        _ => rsx! {
                            for f in on_page {
                                SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
                            }
                        },
                    }
                }
            }
            if let Some(p) = problem() {
                div { class: "notice", role: "alert", "{p}" }
            }
            if here.app_wide() {
                // Applied as it changes: there is nothing to review.
                div { class: "actions",
                    button { onclick: move |_| modal.set(Modal::None), "Done" }
                }
            } else {
            div { class: "actions",
                button { onclick: move |_| modal.set(Modal::None), "Cancel" }
                button {
                    onclick: move |_| {
                        let list: Vec<(String, String)> = edits.peek().clone().into_iter().collect();
                        match settings::preview(&root, &list) {
                            Ok(c) => {
                                problem.set(None);
                                review.set(Some(c));
                            }
                            Err(e) => problem.set(Some(e.to_string())),
                        }
                    },
                    "Review changes"
                }
            }
            }
        }
    }
}

/// Settings > General: the research type pack (docs/research.md).
#[component]
fn ResearchTypes() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let has = s.app.has_research_types();
    rsx! {
        div { class: "setting-group",
            div { class: "setting-group-title", "Research" }
            if has {
                p { class: "muted", "This vault has the research types: sources, claims, evidence, questions, hypotheses, concepts and fields. The Library, Claims and evidence, and Bridges tabs are in the sidebar." }
            } else {
                p { class: "muted", "Add types for sources, claims, evidence, questions, hypotheses, concepts and fields, with their templates. Only new files are written, after you review them; the notes stay plain Markdown." }
                div { button { onclick: move |_| actions::research::add_types(&s, ui), "Add the research types..." } }
            }
        }
    }
}

/// Settings > Memory: what long-term memory holds, its backups and their
/// schedule (docs/memory.md). The keys below it are saved like any other.
#[component]
fn MemoryPage() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut view = use_signal(|| s.app.memory_view());
    let mut busy = use_signal(|| false);
    let v = view();
    let backup_label = match v.neo4j {
        true => "Back up now",
        false => "Back up now (a snapshot)",
    };
    let app = s.app.clone();
    let app_snap = s.app.clone();
    let store = v.store.clone();
    rsx! {
        div { class: "setting-group",
            div { class: "setting-group-title", "Long-term memory" }
            p { class: "muted", "Notes you promote, from every vault, kept in one store on this computer: {v.store}" }
            if v.vaults.is_empty() {
                p { class: "muted", "Nothing promoted yet. Promote a note from the command palette (Promote this note to long-term memory), or with monk promote." }
            } else {
                table { class: "memory-vaults",
                    thead { tr { th { "Vault" } th { "Notes" } th { "Archived" } th { "Last promoted" } } }
                    tbody {
                        for r in v.vaults.iter() {
                            tr { key: "{r.vault}",
                                td { if r.vault == v.vault { "{r.vault} (this vault)" } else { "{r.vault}" } }
                                td { "{r.notes}" }
                                td { "{r.archived}" }
                                td { "{r.last_promoted}" }
                            }
                        }
                    }
                }
            }
            div { class: "setting-group-title", "Backups" }
            if v.neo4j {
                p { class: "muted",
                    "Neo4j backup at {v.neo4j_origin.clone().unwrap_or_else(|| \"?\".into())}"
                    if let Some(p) = &v.password { "; {p}" }
                    "."
                }
            } else {
                p { class: "muted", "No Neo4j backup set up (optional): backups are snapshots beside the store. See docs/memory.md to add one, and monk memory login for its password." }
            }
            p { class: "muted",
                match &v.last_backup {
                    Some(b) => format!("Last backup to Neo4j: {b}."),
                    None => "Not backed up to Neo4j yet.".to_owned(),
                }
                " "
                match &v.schedule {
                    Some(s) => format!("Scheduled {s}."),
                    None => "Scheduled backups are off.".to_owned(),
                }
            }
            p { class: "muted",
                "{v.snapshots.len()} snapshot(s), keeping the newest {v.keep_snapshots}."
                if let Some(newest) = v.snapshots.first() { " Newest: {newest}" }
            }
            div { class: "actions",
                button {
                    disabled: busy() || !v.exists,
                    onclick: move |_| {
                        let (app, after) = (app.clone(), app.clone());
                        busy.set(true);
                        spawn(async move {
                            match crate::ui::ai::off_thread(move || app.memory_backup_now()).await {
                                Some(Ok(done)) => ui.toast(done, false),
                                Some(Err(e)) => ui.error(e.to_string()),
                                None => {}
                            }
                            view.set(after.memory_view());
                            busy.set(false);
                        });
                    },
                    if busy() { "Backing up..." } else { "{backup_label}" }
                }
                button {
                    disabled: busy() || !v.exists,
                    onclick: move |_| {
                        match app_snap.memory_snapshot() {
                            Ok(done) => ui.toast(done, false),
                            Err(e) => ui.error(e.to_string()),
                        }
                        view.set(app_snap.memory_view());
                    },
                    "Make a snapshot"
                }
                button {
                    disabled: !v.exists,
                    onclick: move |_| {
                        if let Err(e) = crate::open::memory_folder(std::path::Path::new(&store)) {
                            ui.error(e.to_string());
                        }
                    },
                    "Open the store's folder"
                }
            }
        }
    }
}

/// Settings > About: the product, this version and who makes it.
#[component]
fn About() -> Element {
    rsx! {
        dl { class: "about",
            for (label, value) in settings::about() {
                div { key: "{label}",
                    dt { "{label}" }
                    dd { "{value}" }
                }
            }
        }
    }
}

/// One setting: a checkbox, a list of choices, or a field. Fields are
/// uncontrolled; what is typed goes into `edits`, and a row made again
/// (another page, a new `key`) starts from the edit.
#[component]
pub(crate) fn SettingRow(field: Field, edits: Signal<BTreeMap<String, String>>) -> Element {
    let key = field.setting.key.to_owned();
    let id = format!("setting-{}", key.replace('.', "-"));
    let help = field.setting.help;
    let label = field.setting.label;
    let current = edits
        .peek()
        .get(&key)
        .cloned()
        .unwrap_or_else(|| field.value.clone());
    let mut set = move |v: String| {
        edits.write().insert(key.clone(), v);
    };
    let input = if field.kind == Kind::Bool {
        rsx! {
            input {
                id: "{id}",
                r#type: "checkbox",
                initial_checked: current == "true",
                onchange: move |e| set(e.checked().to_string()),
            }
        }
    } else if !field.setting.choices.is_empty() {
        rsx! {
            select { id: "{id}", onchange: move |e| set(e.value()),
                for c in field.setting.choices {
                    option { value: "{c}", selected: *c == current, "{c}" }
                }
            }
        }
    } else {
        rsx! {
            input {
                id: "{id}",
                r#type: "text",
                initial_value: "{current}",
                oninput: move |e| set(e.value()),
            }
        }
    };
    rsx! {
        div { class: "setting",
            label { r#for: "{id}", title: "{field.setting.key}", "{label}" }
            {input}
            div { class: "muted", "{help}" }
        }
    }
}

/// Settings > Appearance: the theme, light or dark, the accent, the zoom
/// and the sides, for every vault. A change applies at once and is saved
/// to `appearance.toml` in the user's config folder (no diff to review:
/// it is not the vault's config). Then the CSS snippets.
#[component]
fn AppearancePage() -> Element {
    let ui = use_context::<Ui>();
    let look = ui.appearance.read().clone();
    let local = crate::ui::themes::local_themes(ui);
    let mut modal = ui.modal;
    let accent = look.accent.clone();
    let zoom = look.zoom;
    rsx! {
        div { class: "setting-group",
            div { class: "setting-group-title", "Theme" }
            div { class: "theme-list", role: "radiogroup", "aria-label": "Theme",
                for t in local {
                    {
                        let on = look.theme == t.id;
                        let id = t.id.clone();
                        rsx! {
                            button {
                                key: "{t.id}",
                                class: if on { "theme-card on" } else { "theme-card" },
                                role: "radio",
                                "aria-checked": "{on}",
                                onclick: move |_| actions::look::use_theme(ui, &id),
                                ThemePreview { id: t.id.clone(), mode: look.mode }
                                span { class: "theme-card-name", "{t.name}" }
                            }
                        }
                    }
                }
            }
            div { class: "presets",
                button { class: "primary", onclick: move |_| modal.set(Modal::Themes), "Browse themes\u{2026}" }
                span { class: "muted", "Obsidian's community themes work in Monk: their colours, fonts and corner radii." }
            }
        }
        div { class: "setting-group",
            div { class: "appearance-row",
                span { "Mode" }
                div { class: "segmented", role: "radiogroup", "aria-label": "Mode",
                    for m in Mode::ALL {
                        button {
                            key: "{m.label()}",
                            class: if look.mode == m { "on" } else { "" },
                            role: "radio",
                            "aria-checked": "{look.mode == m}",
                            onclick: move |_| actions::look::update(ui, |a| a.mode = m),
                            "{m.label()}"
                        }
                    }
                }
            }
            div { class: "appearance-row",
                span { "Accent" }
                div { class: "swatches", role: "radiogroup", "aria-label": "Accent colour",
                    button {
                        class: if accent.is_empty() { "swatch theme-default on" } else { "swatch theme-default" },
                        role: "radio",
                        "aria-checked": "{accent.is_empty()}",
                        title: "The theme's own",
                        "aria-label": "The theme's own",
                        onclick: move |_| actions::look::update(ui, |a| a.accent.clear()),
                    }
                    for (name, hex) in ACCENTS.iter().copied() {
                        button {
                            key: "{hex}",
                            class: if accent.eq_ignore_ascii_case(hex) { "swatch on" } else { "swatch" },
                            role: "radio",
                            "aria-checked": "{accent.eq_ignore_ascii_case(hex)}",
                            style: "background: {hex}",
                            title: "{name}",
                            "aria-label": "{name}",
                            onclick: move |_| actions::look::update(ui, |a| a.accent = hex.to_owned()),
                        }
                    }
                    input {
                        class: "swatch-input",
                        r#type: "text",
                        placeholder: "#rrggbb",
                        "aria-label": "Your own accent colour, as #rrggbb",
                        initial_value: "{accent}",
                        oninput: move |e| {
                            let v = e.value().trim().to_owned();
                            if v.is_empty() || Hsl::from_hex(&v).is_some() {
                                actions::look::update(ui, |a| a.accent = v);
                            }
                        },
                    }
                }
            }
            div { class: "appearance-row",
                span { "Zoom" }
                div { class: "stepper",
                    button { title: "Zoom out", "aria-label": "Zoom out", onclick: move |_| actions::look::step_zoom(ui, false), "\u{2212}" }
                    span { class: "stepper-value", "aria-live": "polite", "{zoom_label(zoom)}" }
                    button { title: "Zoom in", "aria-label": "Zoom in", onclick: move |_| actions::look::step_zoom(ui, true), "+" }
                    button { class: "link-button", onclick: move |_| actions::look::set_zoom(ui, 1.0), "Reset" }
                }
                span { class: "muted", "Ctrl+= and Ctrl+\u{2212} zoom, Ctrl+0 resets, or hold Ctrl and scroll." }
            }
            div { class: "appearance-row",
                span { "Sides" }
                div { class: "presets",
                    label {
                        input {
                            r#type: "checkbox",
                            checked: look.sidebar.open,
                            onchange: move |_| actions::look::toggle_side(ui, Which::Sidebar),
                        }
                        " Left sidebar"
                    }
                    label {
                        input {
                            r#type: "checkbox",
                            checked: look.panel.open,
                            onchange: move |_| actions::look::toggle_side(ui, Which::Panel),
                        }
                        " Right panel"
                    }
                }
                span { class: "muted", "Drag a side's edge to resize it." }
            }
        }
        SnippetList {}
    }
}

/// The CSS snippets in `.monk/snippets/`, each with a switch. A switch
/// takes effect at once; a refused snippet says why.
#[component]
fn SnippetList() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut round = use_signal(|| 0u64);
    let _ = round();
    let list = s.app.snippets();
    let s_reload = s.clone();
    rsx! {
        div { class: "snippets",
            div { class: "snippets-head",
                span { class: "snippets-title", "CSS snippets" }
                button {
                    class: "link-button",
                    onclick: move |_| {
                        crate::actions::reload_snippets(&s_reload, ui);
                        round.with_mut(|r| *r += 1);
                    },
                    "Reload"
                }
            }
            if list.is_empty() {
                p { class: "muted", "Put .css files in .monk/snippets/ to restyle the app. They may not load anything from outside." }
            }
            for sn in list {
                {
                    let s = s.clone();
                    let name = sn.name.clone();
                    rsx! {
                        label { key: "{sn.name}", class: "snippet",
                            input {
                                r#type: "checkbox",
                                checked: sn.enabled,
                                onchange: move |e| {
                                    match s.app.set_snippet(&name, e.checked()) {
                                        Ok(()) => crate::actions::reload_snippets(&s, ui),
                                        Err(err) => ui.error(err.to_string()),
                                    }
                                    round.with_mut(|r| *r += 1);
                                },
                            }
                            " {sn.name}"
                            if let Some(p) = &sn.problem {
                                span { class: "snippet-problem", " {p}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The code editor's language servers: on or off, the server for each
/// language, the trusted folders, and the servers running with their logs.
#[component]
fn CodePage() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let dir = ui.config_dir.read().clone();
    let mut settings = use_signal({
        let dir = dir.clone();
        move || monk_app::code::CodeSettings::load(&dir)
    });
    let mut trusted = use_signal({
        let dir = dir.clone();
        move || monk_app::project::Trust::new(&dir).list()
    });
    let mut log_of = use_signal(|| None::<String>);
    let path = std::env::var_os("PATH");
    let current = settings.read().clone();
    let rows = monk_app::code::rows(&current, path.as_ref());
    let status = s.lsp.status();
    let save = {
        let (dir, s) = (dir.clone(), s.clone());
        move |new: monk_app::code::CodeSettings| match new.save(&dir) {
            Ok(()) => {
                settings.set(new);
                s.lsp.reload_settings();
            }
            Err(e) => ui.error(e.to_string()),
        }
    };
    let here = s.lsp.root().to_path_buf();
    let here_trusted = s.lsp.is_trusted();
    let log = log_of().map(|name| (s.lsp.log(&name), name));
    rsx! {
        h3 { "Language servers" }
        p { class: "muted",
            "A language server gives code files their problems, completion, hover, go to definition, references and rename. Monk starts one only in a folder you trust, and finds it on your PATH unless you name one below."
        }
        label { class: "check",
            input {
                r#type: "checkbox",
                checked: current.servers_enabled,
                onchange: {
                    let mut save = save.clone();
                    move |e: FormEvent| {
                        let mut new = settings.peek().clone();
                        new.servers_enabled = e.checked();
                        save(new);
                    }
                },
            }
            " Start language servers"
        }
        table { class: "code-servers",
            thead {
                tr {
                    th { "Language" }
                    th { "Server" }
                    th { "Command" }
                    th { "Off" }
                }
            }
            tbody {
                for row in rows {
                    {
                        let language = row.language;
                        let name = monk_editor::lang::by_id(language).map_or(language, |l| l.name);
                        let found = match &row.program {
                            Some(p) => p.display().to_string(),
                            None => "not found on PATH".to_owned(),
                        };
                        let (mut save_cmd, mut save_off) = (save.clone(), save.clone());
                        rsx! {
                            tr { key: "{language}",
                                td { "{name}" }
                                td {
                                    div { "{row.servers.join(\", \")}" }
                                    div { class: if row.program.is_some() { "muted small" } else { "muted small missing" }, "{found}" }
                                }
                                td {
                                    input {
                                        r#type: "text",
                                        placeholder: "from PATH",
                                        "aria-label": "Command for {name}",
                                        initial_value: "{row.setting.command.clone().unwrap_or_default()}",
                                        onchange: move |e| {
                                            let mut new = settings.peek().clone();
                                            let cmd = e.value().trim().to_owned();
                                            new.servers.entry(language.to_owned()).or_default().command =
                                                (!cmd.is_empty()).then_some(cmd);
                                            save_cmd(new);
                                        },
                                    }
                                }
                                td {
                                    input {
                                        r#type: "checkbox",
                                        "aria-label": "No server for {name}",
                                        checked: row.setting.disabled,
                                        onchange: move |e: FormEvent| {
                                            let mut new = settings.peek().clone();
                                            new.servers.entry(language.to_owned()).or_default().disabled = e.checked();
                                            save_off(new);
                                        },
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        h3 { "Trusted folders" }
        p { class: "muted",
            "Language servers run code from the folder they serve (build scripts, procedural macros). Kept in trust.toml in Monk's config folder."
        }
        div { class: "folder-row",
            span { "This folder: {here.display()}" }
            if here_trusted {
                span { class: "muted", " trusted" }
            } else {
                button {
                    onclick: {
                        let s = s.clone();
                        let dir = dir.clone();
                        move |_| {
                            crate::actions::lsp::trust(&s, ui, true);
                            trusted.set(monk_app::project::Trust::new(&dir).list());
                        }
                    },
                    "Trust this folder"
                }
            }
        }
        if trusted.read().is_empty() {
            p { class: "muted", "No folder is trusted yet." }
        }
        for folder in trusted.read().clone() {
            {
                let dir = dir.clone();
                let shown = folder.display().to_string();
                rsx! {
                    div { key: "{shown}", class: "folder-row",
                        span { class: "mono", "{shown}" }
                        button {
                            onclick: move |_| {
                                let t = monk_app::project::Trust::new(&dir);
                                if let Err(e) = t.set(&folder, false) {
                                    ui.error(e.to_string());
                                }
                                trusted.set(t.list());
                            },
                            "Remove"
                        }
                    }
                }
            }
        }
        h3 { "Running" }
        if status.is_empty() {
            p { class: "muted", "No language server runs in this window." }
        }
        for st in status {
            {
                let name = st.name.clone();
                let state = match &st.state {
                    monk_app::lsp::ServerState::Starting => "starting".to_owned(),
                    monk_app::lsp::ServerState::Running(None) => "ready".to_owned(),
                    monk_app::lsp::ServerState::Running(Some(b)) => b.clone(),
                    monk_app::lsp::ServerState::Stopped(why) => why.clone(),
                };
                rsx! {
                    div { key: "{st.name}-{st.root.display()}", class: "folder-row",
                        span { "{st.name}" }
                        span { class: "muted", " {state} in {st.root.display()}" }
                        button { onclick: move |_| log_of.set(Some(name.clone())), "Log" }
                    }
                }
            }
        }
        if let Some((lines, name)) = log {
            div { class: "server-log", "aria-label": "Log of {name}",
                pre { "{lines.join(\"\\n\")}" }
            }
        }
    }
}
