//! Other vaults and folders: the welcome screen of a window with no vault
//! (first run, or a vault that would not open), and the switcher
//! (Ctrl+Shift+O). A vault or project always opens in a window of its own;
//! a folder that is not a vault opens as a project (docs/adr/0026).

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use monk_app::recent::{FolderKind, Recent, RecentVault};

use crate::open;
use crate::session::Session;
use crate::state::{Modal, Ui};

/// Why no vault opened, shown on the welcome screen.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WelcomeNote(pub Option<String>);

/// The recent-vaults list this window reads and writes (the user's, or a
/// test's).
#[derive(Clone, Debug)]
pub(crate) struct RecentStore(pub Recent);

/// The window of no vault: what Monk is, the recent vaults, and a folder
/// to open or turn into a vault.
#[component]
pub fn Welcome() -> Element {
    let note = use_context::<WelcomeNote>();
    let mut notice = use_signal(|| note.0.clone());
    // The zoom is the one every window uses; its keys work here too.
    let dir = use_context::<RecentStore>().0.dir().to_path_buf();
    let mut look = use_signal(|| monk_app::appearance::Appearance::load(&dir));
    use_hook(|| {
        crate::actions::look::apply_zoom_level(look.peek().zoom);
        crate::bridge::keep_keys();
    });
    let zoom_keys = move |e: KeyboardEvent| {
        let keys = monk_app::commands::Hotkeys::new(&Default::default());
        let Some(id) = crate::actions::chord_of(&e).and_then(|c| keys.command(&c)) else {
            return;
        };
        let z = look.peek().zoom;
        let z = match id {
            "view.zoom_in" => monk_app::appearance::zoom_in(z),
            "view.zoom_out" => monk_app::appearance::zoom_out(z),
            "view.zoom_reset" => 1.0,
            _ => return,
        };
        e.prevent_default();
        look.write().zoom = z;
        _ = look.peek().save(&dir);
        crate::actions::look::apply_zoom_level(z);
    };
    // A link the system sends this window (macOS, when a link started the
    // app) opens in a window of its own, as a picked vault does.
    use_future(move || async move {
        loop {
            tokio::time::sleep(crate::ui::LINK_TICK).await;
            let urls = crate::links::take();
            let mut opened = !urls.is_empty();
            for url in &urls {
                if let Err(e) = open::link_window(url) {
                    notice.set(Some(format!("Cannot open {url}: {e}")));
                    opened = false;
                }
            }
            if opened {
                dioxus::desktop::window().close();
            }
        }
    });
    rsx! {
        main { class: "welcome", tabindex: "-1", onkeydown: zoom_keys,
            div { class: "welcome-brand",
                crate::ui::icons::MonkMark {}
                h1 { "Monk" }
            }
            p { class: "muted",
                "A second brain in a folder of Markdown notes, and a code editor for any folder. Pick a vault, open a folder as a project, or make a vault from it."
            }
            if let Some(text) = notice() {
                div { class: "notice", role: "alert", "{text}" }
            }
            VaultChooser {
                current: None,
                on_opened: move |()| dioxus::desktop::window().close(),
                on_error: move |text| notice.set(Some(text)),
            }
        }
    }
}

/// The switcher of a window that has a vault.
#[component]
pub fn VaultSwitcher() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut modal = ui.modal;
    rsx! {
        div { class: "modal-title", "Vaults and folders" }
        VaultChooser {
            current: Some(s.app.root().to_path_buf()),
            on_opened: move |()| {
                modal.set(Modal::None);
                ui.toast("Opening in a new window…", false);
            },
            on_error: move |text: String| ui.error(text),
        }
    }
}

/// The recent vaults (but `current`), and a folder field.
#[component]
fn VaultChooser(
    current: Option<PathBuf>,
    on_opened: EventHandler<()>,
    on_error: EventHandler<String>,
) -> Element {
    let store = use_context::<RecentStore>();
    let mut list = use_signal(|| store.0.list());
    let mut folder = use_signal(String::new);
    let mut research = use_signal(|| false);
    let current_real = current.as_deref().and_then(|c| c.canonicalize().ok());
    let shown: Vec<RecentVault> = list
        .read()
        .iter()
        .filter(|v| current_real.as_deref() != Some(v.path.as_path()))
        .cloned()
        .collect();

    let open = move |root: PathBuf| match open::vault_window(&root) {
        Ok(()) => on_opened.call(()),
        Err(e) => on_error.call(e.to_string()),
    };
    let store_forget = store.clone();
    rsx! {
        section { class: "vaults",
            if shown.is_empty() {
                div { class: "muted", "No other vaults or folders yet." }
            }
            for v in shown {
                {
                    let path = v.path.clone();
                    let gone = !v.exists();
                    let shown_path = v.path.display().to_string();
                    let (badge, badge_title) = match v.kind {
                        FolderKind::Vault => ("vault", "A Monk vault"),
                        FolderKind::Project => ("project", "A folder opened as a project"),
                    };
                    let store = store_forget.clone();
                    rsx! {
                        div { key: "{shown_path}", class: if gone { "vault gone" } else { "vault" },
                            div { class: "vault-text",
                                span { class: "vault-title", "{v.name}"
                                    span { class: "kind-badge {badge}", title: "{badge_title}", "{badge}" }
                                }
                                span { class: "pick-path", title: "{shown_path}", "{shown_path}" }
                            }
                            if gone {
                                span { class: "muted", "moved or deleted" }
                            } else {
                                button { onclick: move |_| open(path.clone()), "Open" }
                            }
                            button {
                                title: "Take it off this list; the folder is not touched",
                                onclick: move |_| {
                                    match store.0.forget(&v.path) {
                                        Ok(()) => list.set(store.0.list()),
                                        Err(e) => on_error.call(e.to_string()),
                                    }
                                },
                                "Forget"
                            }
                        }
                    }
                }
            }
            div { class: "vault-folder",
                input {
                    class: "modal-input",
                    r#type: "text",
                    placeholder: "A folder, e.g. ~/Notes or ~/code/app",
                    "aria-label": "Folder to open",
                    oninput: move |e| folder.set(e.value()),
                }
                button {
                    title: "A vault opens as a vault; any other folder opens as a project, and nothing is written into it",
                    onclick: move |_| {
                        let root = expand(&folder.peek());
                        match vault_state(&root) {
                            // A folder that is not a vault opens as a
                            // project: nothing is written into it.
                            Folder::Vault | Folder::Plain => open(root),
                            Folder::Missing => on_error.call(format!("There is no folder {}", root.display())),
                        }
                    },
                    "Open folder"
                }
                button {
                    title: "Adds .monk/ with the settings; your notes are not changed",
                    onclick: move |_| {
                        let root = expand(&folder.peek());
                        if root.as_os_str().is_empty() {
                            return on_error.call("Type a folder first".into());
                        }
                        let made = match research() {
                            true => monk_app::init_research_vault(&root),
                            false => monk_app::init_vault(&root).map(|_| ()),
                        };
                        match made {
                            Ok(()) => open(root),
                            Err(e) => on_error.call(e.to_string()),
                        }
                    },
                    "Make it a vault"
                }
                label {
                    class: "muted",
                    title: "Adds types for sources, claims, evidence, questions, hypotheses, concepts and fields, with their templates (docs/research.md)",
                    input {
                        r#type: "checkbox",
                        checked: research(),
                        onchange: move |e| research.set(e.checked()),
                    }
                    " For research"
                }
            }
            div { class: "vault-examples",
                span { class: "muted", "Or load an example:" }
                for ex in monk_app::examples::ALL {
                    button {
                        key: "{ex.id}",
                        title: "{ex.about} It is copied to {ex.default_dir().display()} and opens from there; a copy made before opens as you left it.",
                        onclick: move |_| match ex.install(&ex.default_dir()) {
                            Ok(done) => open(done.path),
                            Err(e) => on_error.call(e.to_string()),
                        },
                        "{ex.title}"
                    }
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Folder {
    Vault,
    Plain,
    Missing,
}

fn vault_state(root: &Path) -> Folder {
    if root.join(monk_core::MONK_DIR).is_dir() {
        Folder::Vault
    } else if root.is_dir() {
        Folder::Plain
    } else {
        Folder::Missing
    }
}

/// A typed folder: trimmed, `~` for the home folder.
fn expand(typed: &str) -> PathBuf {
    let typed = typed.trim();
    match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map_or_else(
                || PathBuf::from(typed),
                |h| PathBuf::from(h).join(rest.trim_start_matches(['/', '\\'])),
            ),
        _ => PathBuf::from(typed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_folders() {
        assert_eq!(expand("  /a/b "), PathBuf::from("/a/b"));
        assert_eq!(expand("~user"), PathBuf::from("~user"));
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(vault_state(dir.path()), Folder::Plain);
        assert_eq!(vault_state(&dir.path().join("nope")), Folder::Missing);
        std::fs::create_dir(dir.path().join(monk_core::MONK_DIR)).unwrap();
        assert_eq!(vault_state(dir.path()), Folder::Vault);
    }
}
