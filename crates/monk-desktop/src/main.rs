//! `monk-app`: the Monk desktop app. One window on one vault: a file tree,
//! a live-preview block editor, backlinks and search, `.base` views and
//! quick capture, drawn with Dioxus in the system webview.
//!
//! All logic is Rust: `monk_app` reads and writes the vault, `monk_editor`
//! decides what the editor shows and how edits change the text, and the
//! `ui` components only draw. The page loads nothing from the network
//! (see [`desktop_config`]).

// A release build on Windows is a windowed program: no console opens with it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod bridge;
mod links;
mod open;
mod session;
mod state;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use dioxus::desktop::{Config, LogicalSize, WindowBuilder};
use dioxus::prelude::*;
use monk_app::appearance::Appearance;
use monk_app::deeplink;
use monk_app::handoff::Handoff;
use monk_app::recent::Recent;
use monk_core::find_vault_root;

use crate::session::{OpenError, Session};
use crate::ui::vaults::RecentStore;

/// The app icon (window and tray), rendered by `packaging/icons/render.sh`;
/// packages install the same design as the desktop entry's icon.
pub const APP_ICON: &[u8] = include_bytes!("../packaging/icons/hicolor/64x64/apps/monk.png");

const USAGE: &str = "usage: monk-app [FOLDER | monk://open?vault=NAME&note=PATH]\n\
    Opens FOLDER: a Monk vault, or any other folder as a project. Else $MONK_VAULT,\n\
    else the vault around the current folder, else a window to pick or make one.";

/// What the window shows first.
#[derive(Debug, PartialEq)]
enum Start {
    Vault {
        root: PathBuf,
        note: Option<String>,
        /// The `monk://` link that named it, if one did.
        link: Option<String>,
    },
    /// No vault to open: the welcome screen, with the reason when there is one.
    Welcome(Option<String>),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Claude Code starts the app this way for Monk's tools (MCP on stdio).
    if let [flag, vault] = args.as_slice()
        && flag == monk_app::mcp::FLAG
    {
        return match monk_app::mcp::serve(std::path::Path::new(vault)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("monk-app {flag}: {e}");
                ExitCode::from(1)
            }
        };
    }
    let recent = Recent::user();
    let start = match start(args, &recent) {
        Ok(start) => start,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    let store = RecentStore(recent.clone());
    let (root, note, link) = match start {
        Start::Vault { root, note, link } => (root, note, link),
        Start::Welcome(why) => return welcome(why, store),
    };
    let session = match Session::open(&root) {
        Ok(s) => s,
        // The window that has the vault open shows the note instead.
        Err(OpenError::InUse(why)) if link.is_some() => {
            let link = link.unwrap_or_default();
            return match Handoff::new(recent.dir()).send(&root, &link) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    let why = format!("{why}, and the link could not be handed to it: {e}");
                    eprintln!("monk-app: {why}");
                    welcome(Some(why), store)
                }
            };
        }
        Err(e) => {
            eprintln!("monk-app: {e}");
            return welcome(Some(e.to_string()), store);
        }
    };
    if let Err(e) = recent.touch(&root) {
        eprintln!("monk-app: cannot remember this folder: {e}");
    }
    let name = session.name.clone();
    let look = theme_css(recent.dir(), Some(&root));
    dioxus::LaunchBuilder::desktop()
        .with_cfg(desktop_config(&format!("{name} — Monk"), &look))
        .with_context(session)
        .with_context(store)
        .with_context(ui::StartNote(note))
        .launch(ui::App);
    ExitCode::SUCCESS
}

fn welcome(why: Option<String>, store: RecentStore) -> ExitCode {
    let look = theme_css(store.0.dir(), None);
    dioxus::LaunchBuilder::desktop()
        .with_cfg(desktop_config("Monk", &look))
        .with_context(ui::vaults::WelcomeNote(why))
        .with_context(store)
        .launch(ui::vaults::Welcome);
    ExitCode::SUCCESS
}

/// The vault to open: the argument (a folder or a `monk://` link), then
/// `$MONK_VAULT`, then the nearest folder with a `.monk/` above the current
/// one. With none, or a link that cannot be followed, the welcome screen.
fn start(args: Vec<String>, recent: &Recent) -> Result<Start, String> {
    let vault = |root| Start::Vault {
        root,
        note: None,
        link: None,
    };
    match args.as_slice() {
        [flag] if flag == "-h" || flag == "--help" => Err(USAGE.to_owned()),
        [link] if deeplink::is_link(link) => Ok(match deeplink::parse(link, recent) {
            Ok(l) => Start::Vault {
                root: l.vault,
                note: l.note,
                link: Some(link.clone()),
            },
            Err(e) => Start::Welcome(Some(format!("Cannot open {link}: {e}"))),
        }),
        [path] => Ok(vault(PathBuf::from(path))),
        [] => Ok(std::env::var_os("MONK_VAULT")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|d| find_vault_root(&d))
            })
            .map_or(Start::Welcome(None), vault)),
        _ => Err(USAGE.to_owned()),
    }
}

/// The chosen theme's CSS (`appearance.toml` in the config folder), for
/// the page's head: the window is in its colours from the first paint.
fn theme_css(config_dir: &std::path::Path, vault: Option<&std::path::Path>) -> String {
    let (css, problem) = Appearance::load(config_dir).css(config_dir, vault);
    if let Some(p) = problem {
        eprintln!("monk-app: {p}");
    }
    css
}

/// Content Security Policy of the page. Scripts are Dioxus's own
/// interpreter (inline, plus `eval` for the caret bridge), which receives
/// its DOM updates over a websocket on loopback (a random port and a
/// secret key per window); images are `data:` URLs made by Rust from vault
/// files; audio, video and PDFs come from the `monkfile` protocol, which
/// serves only files the app shared for an embed; a theme's fonts are
/// `data:` URLs (docs/adr/0025). Nothing else loads: no network, no
/// `file:`, no remote fonts.
pub fn csp() -> String {
    let files = actions::ASSET_SOURCE;
    format!(
        "default-src 'none'; \
         script-src 'self' 'unsafe-inline' 'unsafe-eval' dioxus:; \
         style-src 'self' 'unsafe-inline'; \
         img-src data:; \
         font-src data:; \
         media-src {files}; \
         object-src {files}; \
         connect-src 'self' dioxus: ipc: ws://127.0.0.1:*; \
         base-uri 'none'; form-action 'none'"
    )
}

/// The window and page: CSP, the stylesheet (compiled in), the theme's
/// variables (`look`, see [`theme_css`]), and a navigation handler that
/// refuses every page change, so a link can never replace the app. Web
/// links open in the system browser instead (see `open::external`).
fn desktop_config(title: &str, look: &str) -> Config {
    let head = format!(
        "<meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\
         <meta name=\"color-scheme\" content=\"light dark\">\
         <style>{}</style><style id=\"monk-theme\">{}</style>",
        csp(),
        include_str!("../assets/monk.css"),
        // A theme's text cannot close the element (monk_app::theme refuses
        // `</style`), and it is ASCII (CSS escapes).
        look
    );
    let config = Config::new()
        .with_window(
            WindowBuilder::new()
                .with_title(title)
                .with_inner_size(LogicalSize::new(1280.0, 820.0))
                .with_min_inner_size(LogicalSize::new(720.0, 480.0)),
        )
        .with_custom_head(head)
        .with_custom_protocol("monkfile", |_, request| {
            let range = request.headers().get("range").and_then(|v| v.to_str().ok());
            let reply = actions::ASSETS.serve(request.uri().path(), range);
            let mut response = dioxus::desktop::wry::http::Response::builder().status(reply.status);
            for (name, value) in reply.headers {
                response = response.header(name, value);
            }
            response
                .body(std::borrow::Cow::Owned(reply.body))
                .unwrap_or_default()
        })
        .with_disable_context_menu(true)
        // On Windows, wry's file-drop handler swallows HTML drag and drop
        // (the board's cards, canvas cards); the app takes no file drops.
        .with_disable_drag_drop_handler(cfg!(windows))
        .with_navigation_handler(|_| false)
        .with_menu(None)
        // macOS sends `monk://` links as events, not arguments.
        .with_custom_event_handler(|event, _| links::on_event(event));
    // Without an icon of its own, the window would show Dioxus's.
    match dioxus::desktop::icon_from_memory(APP_ICON) {
        Ok(icon) => config.with_icon(icon),
        Err(_) => config,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_argument() {
        let dir = tempfile::tempdir().unwrap();
        let recent = Recent::new(dir.path());
        let start = |a: &[&str]| start(a.iter().map(|s| s.to_string()).collect(), &recent);
        assert_eq!(
            start(&["/v"]),
            Ok(Start::Vault {
                root: PathBuf::from("/v"),
                note: None,
                link: None,
            })
        );
        assert!(start(&["--help"]).is_err());
        assert!(start(&["a", "b"]).is_err());
        // A link to a vault never opened shows the welcome screen, saying why.
        let Ok(Start::Welcome(Some(why))) = start(&["monk://open?vault=Elsewhere"]) else {
            panic!("welcome expected");
        };
        assert!(why.contains("not a vault you have opened"), "{why}");
        let vault = dir.path().join("Notes");
        std::fs::create_dir_all(vault.join(".monk")).unwrap();
        std::fs::write(vault.join("A.md"), "# A\n").unwrap();
        recent.touch(&vault).unwrap();
        assert_eq!(
            start(&["monk://open?vault=Notes&note=A"]),
            Ok(Start::Vault {
                root: vault.canonicalize().unwrap(),
                note: Some("A.md".into()),
                link: Some("monk://open?vault=Notes&note=A".into()),
            })
        );
    }

    #[test]
    fn the_linux_entry_handles_monk_links() {
        let entry = include_str!("../packaging/linux/monk.desktop");
        assert!(entry.contains("MimeType=x-scheme-handler/monk;"));
        assert!(entry.contains("Exec=monk-app %u"));
        // The package installs the icon as `monk`; GTK names the window
        // after the program, so the dock files it under this entry.
        assert!(entry.contains("Icon=monk\n"));
        assert!(entry.contains("StartupWMClass=monk-app\n"));
    }

    #[test]
    fn the_macos_and_windows_packages_register_monk_links() {
        let manifest: toml::Table = include_str!("../Cargo.toml").parse().unwrap();
        let packager = &manifest["package"]["metadata"]["packager"];
        let schemes = &packager["deep-link-protocols"][0]["schemes"];
        assert_eq!(schemes.as_array().unwrap(), &[toml::Value::from("monk")]);
        // ADR 0024: the bundle and link ids are AMOCA's.
        assert_eq!(packager["identifier"].as_str(), Some("com.amoca.monk"));
        assert_eq!(
            packager["deep-link-protocols"][0]["name"].as_str(),
            Some("com.amoca.monk.link")
        );
        assert_eq!(packager["publisher"].as_str(), Some("AMOCA Inc."));
        assert_eq!(packager["binaries"][0]["path"].as_str(), Some("monk-app"));
        assert_eq!(packager["binaries"][0]["main"].as_bool(), Some(true));
    }

    #[test]
    fn the_app_icon_decodes() {
        let icon =
            dioxus::desktop::icon_from_memory::<dioxus::desktop::tao::window::Icon>(APP_ICON);
        assert!(icon.is_ok());
    }

    #[test]
    fn the_page_loads_nothing_remote() {
        let css = include_str!("../assets/monk.css");
        // The only http(s) source a page may name is the asset protocol's
        // host, on the platforms that serve custom protocols over http.
        let csp = csp().replace(actions::ASSET_ORIGIN, "");
        for page in [css, csp.as_str()] {
            assert!(!page.contains("http://") && !page.contains("https://"));
            assert!(!page.contains("@import") && !page.contains("url("));
        }
        assert!(csp.contains("default-src 'none'"));
        // Theme fonts are data: URLs, and nothing else.
        assert!(csp.contains("font-src data:;"));
    }

    /// Every variable the stylesheet reads (without a fallback) is set by
    /// Monk's base layer, so any theme, however few names it sets, leaves
    /// nothing undefined.
    #[test]
    fn the_stylesheet_reads_only_variables_the_base_defines() {
        let css = include_str!("../assets/monk.css");
        let base = monk_app::theme::base();
        let defined = |name: &str| {
            [&base.base, &base.light, &base.dark]
                .iter()
                .any(|v| v.iter().any(|(n, _)| n == name))
        };
        // Variables a rule sets for its own children (a terminal sets its
        // line height and its 16 colours, `--term-*`).
        let local = ["--callout-color", "--edge", "--gutter", "--sq", "--shade"];
        for use_ in css.split("var(").skip(1) {
            let name = use_.split([',', ')']).next().unwrap().trim();
            assert!(
                defined(name) || local.contains(&name) || name.starts_with("--term-"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_default_look_is_ascii_and_marine() {
        let dir = tempfile::tempdir().unwrap();
        let css = theme_css(dir.path(), None);
        assert!(css.is_ascii());
        assert!(css.contains("--color-base-00: #07111c;"), "Marine dark");
        assert!(css.contains("@media (prefers-color-scheme: dark)"));
        assert!(!css.contains("</style"));
    }

    /// The webview may read the page as Latin-1 (the charset meta can come
    /// too late to count), so the stylesheet writes non-ASCII as CSS
    /// escapes (`"\21AA"`).
    #[test]
    fn the_stylesheet_is_ascii() {
        assert!(include_str!("../assets/monk.css").is_ascii());
    }
}
