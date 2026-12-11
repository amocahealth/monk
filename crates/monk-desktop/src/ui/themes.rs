//! Themes: the store (Obsidian's community themes, the installed ones,
//! the built-ins and those in the vault's `.obsidian/themes/`) and the
//! live preview a theme card shows. The work is `monk_app::themestore`;
//! downloads run on their own thread. Text from the theme list is always
//! inserted as text.

use dioxus::desktop::DesktopContext;
use dioxus::prelude::*;
use monk_app::theme::{self, Mode};
use monk_app::themestore::{self, Installed, Listing, Source, Store, Web};

use crate::actions::look;
use crate::state::{Modal, Ui};
use crate::ui::ai::off_thread;

/// How many community themes the grid draws at once.
const SHOWN: usize = 150;

/// The CSS that gives a `.theme-preview` of theme `id` its colours, or
/// `None` if the theme cannot be read.
fn preview_css(ui: Ui, scope: &str, id: &str, mode: Mode) -> Option<String> {
    let dir = ui.config_dir.peek().clone();
    let vault = ui.vault_root.peek().clone();
    let vars = themestore::load(&dir, vault.as_deref(), id).ok()?;
    let base = theme::base();
    Some(theme::compose(scope, &[&base, &vars], mode, None, false))
}

/// A class name for `id`: letters, digits and `-`.
fn scope_class(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("tp-{clean}")
}

/// A small window drawn in theme `id`'s own colours.
#[component]
pub(crate) fn ThemePreview(id: String, mode: Mode, #[props(default)] large: bool) -> Element {
    let ui = use_context::<Ui>();
    let class = scope_class(&id);
    let css = use_memo(use_reactive((&id, &mode), move |(id, mode)| {
        preview_css(
            ui,
            &format!(".theme-preview.{}", scope_class(&id)),
            &id,
            mode,
        )
    }));
    let Some(css) = css() else {
        return rsx! { div { class: "theme-preview muted", "No preview" } };
    };
    rsx! {
        style { "{css}" }
        div { class: if large { "theme-preview large {class}" } else { "theme-preview {class}" }, "aria-hidden": "true",
            div { class: "tp-side",
                div { class: "tp-item on" }
                div { class: "tp-item" }
                div { class: "tp-item" }
                div { class: "tp-item" }
            }
            div { class: "tp-main",
                div { class: "tp-title", "Heading" }
                div { class: "tp-text", "Text with a " span { class: "tp-link", "link" } " and " span { class: "tp-tag", "#tag" } }
                div { class: "tp-text", span { class: "tp-code", "let x = 1;" } }
                div { class: "tp-button", "Button" }
            }
        }
    }
}

/// The themes on this machine: built-ins, installed, the vault's.
pub(crate) fn local_themes(ui: Ui) -> Vec<Installed> {
    let dir = ui.config_dir.peek().clone();
    let mut out = themestore::builtins();
    out.extend(Store::new(&dir).installed());
    if let Some(root) = ui.vault_root.peek().clone() {
        out.extend(themestore::vault_themes(&root));
    }
    out
}

/// What the store's detail pane shows.
#[derive(Clone, PartialEq)]
enum Picked {
    Local(Installed),
    Community(Listing),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Dark,
    Light,
}

/// The theme store (Settings > Appearance > Browse themes, or the palette).
#[component]
pub(crate) fn ThemeStore() -> Element {
    let ui = use_context::<Ui>();
    let dir = ui.config_dir.peek().clone();
    let mut query = use_signal(String::new);
    let mut filter = use_signal(|| Filter::All);
    let mut picked = use_signal(|| None::<Picked>);
    let mut shot = use_signal(|| None::<Result<String, String>>);
    let mut busy = use_signal(|| None::<String>);
    // Bumped after an install or removal: the local list is read again.
    let mut round = use_signal(|| 0u64);
    let mut listing = use_signal({
        let dir = dir.clone();
        move || Store::new(&dir).cached().map(|(l, _)| Ok::<_, String>(l))
    });

    let mut refresh = {
        let dir = dir.clone();
        move || {
            let dir = dir.clone();
            busy.set(Some("Fetching Obsidian's theme list\u{2026}".into()));
            spawn(async move {
                let got =
                    off_thread(move || Store::new(&dir).refresh(&Web).map_err(|e| e.to_string()))
                        .await;
                busy.set(None);
                match got {
                    Some(Ok(list)) => listing.set(Some(Ok(list))),
                    Some(Err(e)) => {
                        // Keep a cached list on screen; say why it is old.
                        if listing.peek().as_ref().is_none_or(|l| l.is_err()) {
                            listing.set(Some(Err(e.clone())));
                        }
                        ui.error(e);
                    }
                    None => {}
                }
            });
        }
    };
    // In a window, fetch the list when there is none or it is a day old.
    // Tests render without a window, and never reach the network.
    use_hook({
        let dir = dir.clone();
        let mut refresh = refresh.clone();
        move || {
            if try_consume_context::<DesktopContext>().is_some() && Store::new(&dir).stale() {
                refresh();
            }
        }
    });

    let _ = round();
    let look = ui.appearance.read().clone();
    let local = local_themes(ui);
    let q = query.read().to_lowercase();
    let f = filter();
    let keep = move |dark: bool, light: bool| match f {
        Filter::All => true,
        Filter::Dark => dark,
        Filter::Light => light,
    };
    let local_shown: Vec<Installed> = local
        .iter()
        .filter(|t| keep(t.dark, t.light))
        .filter(|t| {
            q.is_empty()
                || format!("{} {}", t.name, t.author)
                    .to_lowercase()
                    .contains(&q)
        })
        .cloned()
        .collect();
    let installed_ids: Vec<String> = local.iter().map(|t| t.id.clone()).collect();
    let (community, total, list_error) = match &*listing.read() {
        Some(Ok(list)) => {
            let matching: Vec<Listing> = list
                .iter()
                .filter(|l| keep(l.has_mode(true), l.has_mode(false)))
                .filter(|l| l.matches(&q))
                .cloned()
                .collect();
            let total = matching.len();
            (
                matching.into_iter().take(SHOWN).collect::<Vec<_>>(),
                total,
                None,
            )
        }
        Some(Err(e)) => (Vec::new(), 0, Some(e.clone())),
        None => (Vec::new(), 0, None),
    };

    let mut pick = move |p: Picked| {
        shot.set(None);
        if let Picked::Community(l) = &p
            && themestore::screenshot_url(l).is_some()
        {
            let (dir, l) = (ui.config_dir.peek().clone(), l.clone());
            spawn(async move {
                let got = off_thread(move || {
                    Store::new(&dir)
                        .screenshot(&l, &Web)
                        .map_err(|e| e.to_string())
                })
                .await;
                if let Some(r) = got {
                    shot.set(Some(r));
                }
            });
        }
        picked.set(Some(p));
    };

    let mut install = move |l: Listing, use_it: bool| {
        let dir = ui.config_dir.peek().clone();
        busy.set(Some(format!("Installing {}\u{2026}", l.name)));
        spawn(async move {
            let name = l.name.clone();
            let got = off_thread(move || {
                Store::new(&dir)
                    .install(&l, &Web)
                    .map_err(|e| e.to_string())
            })
            .await;
            busy.set(None);
            match got {
                Some(Ok(t)) => {
                    round += 1;
                    if use_it {
                        look::use_theme(ui, &t.id);
                    } else if ui.appearance.peek().theme == t.id {
                        look::reload_theme(ui);
                    }
                    ui.toast(format!("{name} installed"), false);
                    picked.set(Some(Picked::Local(t)));
                }
                Some(Err(e)) => ui.error(e),
                None => {}
            }
        });
    };

    let detail = match picked() {
        None => rsx! {
            p { class: "muted", "Pick a theme to see it. Monk takes a theme's colours, fonts and corner radii; its layout stays Monk's." }
        },
        Some(Picked::Local(t)) => {
            let on = look.theme == t.id;
            let (id_use, id_rm, name) = (t.id.clone(), t.id.clone(), t.name.clone());
            rsx! {
                h2 { "{t.name}" }
                if !t.author.is_empty() {
                    div { class: "muted", "by {t.author}" }
                }
                ThemePreview { id: t.id.clone(), mode: look.mode, large: true }
                div { class: "theme-card-meta",
                    span { class: "badge", "{source_label(t.source)}" }
                    if t.dark { span { class: "badge", "Dark" } }
                    if t.light { span { class: "badge", "Light" } }
                }
                div { class: "actions",
                    if on {
                        button { disabled: true, "In use" }
                    } else {
                        button { class: "primary", onclick: move |_| look::use_theme(ui, &id_use), "Use" }
                    }
                    if t.source == Source::Store {
                        button {
                            class: "danger",
                            onclick: move |_| {
                                let dir = ui.config_dir.peek().clone();
                                match Store::new(&dir).uninstall(&id_rm) {
                                    Ok(()) => {
                                        if ui.appearance.peek().theme == id_rm {
                                            look::use_theme(ui, theme::DEFAULT_THEME);
                                        }
                                        ui.toast(format!("{name} removed"), false);
                                        picked.set(None);
                                        round += 1;
                                    }
                                    Err(e) => ui.error(e.to_string()),
                                }
                            },
                            "Remove"
                        }
                    }
                }
            }
        }
        Some(Picked::Community(l)) => {
            let installed = installed_ids.contains(&l.id());
            let in_use = look.theme == l.id();
            let (l_use, l_update) = (l.clone(), l.clone());
            let id = l.id();
            let working = busy.read().is_some();
            rsx! {
                h2 { "{l.name}" }
                div { class: "muted", "by {l.author} \u{b7} github.com/{l.repo}" }
                match shot() {
                    Some(Ok(url)) => rsx! { img { class: "store-shot", src: "{url}", alt: "A screenshot of {l.name}" } },
                    Some(Err(_)) => rsx! { div { class: "store-shot loading", "No screenshot" } },
                    None if themestore::screenshot_url(&l).is_some() => rsx! { div { class: "store-shot loading", "Loading the screenshot\u{2026}" } },
                    None => rsx! { div { class: "store-shot loading", "No screenshot" } },
                }
                if installed {
                    ThemePreview { id: id.clone(), mode: look.mode, large: true }
                }
                div { class: "theme-card-meta",
                    for m in l.modes.iter() {
                        span { key: "{m}", class: "badge", "{m}" }
                    }
                    if l.legacy {
                        span { class: "badge", title: "Made for Obsidian before 1.0: fewer of its colours may carry over", "older theme" }
                    }
                }
                div { class: "actions",
                    if in_use {
                        button { disabled: true, "In use" }
                    } else if installed {
                        button { class: "primary", onclick: move |_| look::use_theme(ui, &id), "Use" }
                    } else {
                        button { class: "primary", disabled: working, onclick: move |_| install(l_use.clone(), true), "Install and use" }
                    }
                    if installed {
                        button { disabled: working, onclick: move |_| install(l_update.clone(), false), "Update" }
                    }
                }
            }
        }
    };

    let mut modal = ui.modal;
    rsx! {
        div { class: "modal-title", "Themes" }
        div { class: "store",
            div { class: "store-list",
                div { class: "store-tools",
                    input {
                        class: "modal-input",
                        r#type: "search",
                        placeholder: "Search themes\u{2026}",
                        "aria-label": "Search themes",
                        onmounted: move |e| async move { _ = e.set_focus(true).await; },
                        oninput: move |e| query.set(e.value()),
                    }
                    div { class: "chips", role: "group", "aria-label": "Show",
                        for (fl, label) in [(Filter::All, "All"), (Filter::Dark, "Dark"), (Filter::Light, "Light")] {
                            button {
                                key: "{label}",
                                class: if f == fl { "chip on" } else { "chip" },
                                "aria-pressed": "{f == fl}",
                                onclick: move |_| filter.set(fl),
                                "{label}"
                            }
                        }
                    }
                    button {
                        class: "link-button",
                        disabled: busy.read().is_some(),
                        onclick: move |_| refresh(),
                        "Refresh"
                    }
                }
                if let Some(b) = busy() {
                    div { class: "muted", role: "status", "{b}" }
                }
                div { class: "store-grid",
                    if !local_shown.is_empty() {
                        div { class: "section-title", "On this computer" }
                    }
                    div { class: "theme-list",
                        for t in local_shown {
                            {
                                let on = look.theme == t.id;
                                let selected = matches!(&*picked.read(), Some(Picked::Local(p)) if p.id == t.id);
                                let tc = t.clone();
                                rsx! {
                                    button {
                                        key: "{t.id}",
                                        class: if on || selected { "theme-card on" } else { "theme-card" },
                                        "aria-pressed": "{selected}",
                                        onclick: move |_| pick(Picked::Local(tc.clone())),
                                        ThemePreview { id: t.id.clone(), mode: look.mode }
                                        span { class: "theme-card-name", "{t.name}" }
                                        span { class: "theme-card-meta",
                                            span { class: "badge", "{source_label(t.source)}" }
                                            if on { span { class: "badge accent", "In use" } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "section-title", "Community themes" }
                    if let Some(e) = list_error {
                        div { class: "notice", role: "alert", "{e}" }
                    } else if listing.read().is_none() {
                        p { class: "muted", "Obsidian's theme list is fetched from GitHub when you press Refresh. Nothing from your vault is sent." }
                    } else if total == 0 {
                        p { class: "muted", "No theme matches." }
                    }
                    div { class: "theme-list",
                        for l in community {
                            {
                                let id = l.id();
                                let installed = installed_ids.contains(&id);
                                let selected = matches!(&*picked.read(), Some(Picked::Community(p)) if p.repo == l.repo);
                                let lc = l.clone();
                                rsx! {
                                    button {
                                        key: "{l.repo}",
                                        class: if selected { "theme-card on" } else { "theme-card" },
                                        "aria-pressed": "{selected}",
                                        onclick: move |_| pick(Picked::Community(lc.clone())),
                                        span { class: "theme-card-name", "{l.name}" }
                                        span { class: "theme-card-meta",
                                            "{l.author}"
                                            for m in l.modes.iter() {
                                                span { key: "{m}", class: "badge", "{m}" }
                                            }
                                            if installed { span { class: "badge accent", "Installed" } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if total > SHOWN {
                        p { class: "muted", "{total - SHOWN} more: search to narrow the list." }
                    }
                }
            }
            aside { class: "store-detail", "aria-label": "The theme picked", {detail} }
        }
        div { class: "actions",
            button { onclick: move |_| modal.set(Modal::Settings(monk_app::settings::Section::Appearance)), "Appearance settings" }
            button { onclick: move |_| modal.set(Modal::None), "Done" }
        }
    }
}

fn source_label(s: Source) -> &'static str {
    match s {
        Source::Builtin => "Built in",
        Source::Store => "Installed",
        Source::Vault => "In this vault",
    }
}
