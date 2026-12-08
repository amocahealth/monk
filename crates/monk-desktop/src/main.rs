//! `monk-app`: the Monk desktop app. One window on one vault: a file tree,
//! a live-preview block editor, backlinks and search, `.base` views and
//! quick capture, drawn with Dioxus in the system webview.
//!
//! All logic is Rust: `monk_app` reads and writes the vault, `monk_editor`
//! decides what the editor shows and how edits change the text, and the
//! `ui` components only draw. The page loads nothing from the network
//! (see [`desktop_config`]).

mod actions;
mod bridge;
mod open;
mod session;
mod state;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use dioxus::desktop::{Config, LogicalSize, WindowBuilder};
use dioxus::prelude::*;
use monk_core::find_vault_root;

use crate::session::Session;

const USAGE: &str = "usage: monk-app [VAULT]\n\
    Opens the Monk vault at VAULT, else $MONK_VAULT, else the vault around the current folder.";

fn main() -> ExitCode {
    let root = match vault_arg(std::env::args().skip(1).collect()) {
        Ok(root) => root,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    let session = match Session::open(&root) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("monk-app: {e}");
            return ExitCode::FAILURE;
        }
    };
    let name = session.name.clone();
    dioxus::LaunchBuilder::desktop()
        .with_cfg(desktop_config(&name))
        .with_context(session)
        .launch(ui::App);
    ExitCode::SUCCESS
}

/// The vault to open: the argument, `$MONK_VAULT`, or the nearest folder
/// with a `.monk/` above the current one.
fn vault_arg(args: Vec<String>) -> Result<PathBuf, String> {
    match args.as_slice() {
        [flag] if flag == "-h" || flag == "--help" => Err(USAGE.to_owned()),
        [path] => Ok(PathBuf::from(path)),
        [] => std::env::var_os("MONK_VAULT")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|d| find_vault_root(&d))
            })
            .ok_or_else(|| format!("monk-app: no vault here\n{USAGE}")),
        _ => Err(USAGE.to_owned()),
    }
}

/// Content Security Policy of the page. Scripts are Dioxus's own
/// interpreter (inline, plus `eval` for the caret bridge), which receives
/// its DOM updates over a websocket on loopback (a random port and a
/// secret key per window); images are `data:` URLs made by Rust from vault
/// files. Nothing else loads: no network, no `file:`, no remote fonts.
pub const CSP: &str = "default-src 'none'; \
    script-src 'self' 'unsafe-inline' 'unsafe-eval' dioxus:; \
    style-src 'self' 'unsafe-inline'; \
    img-src data:; \
    connect-src 'self' dioxus: ipc: ws://127.0.0.1:*; \
    base-uri 'none'; form-action 'none'";

/// The window and page: CSP, the stylesheet (compiled in), and a
/// navigation handler that refuses every page change, so a link can never
/// replace the app. Web links open in the system browser instead (see
/// `open::external`).
fn desktop_config(vault: &str) -> Config {
    let head = format!(
        "<meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}\">\
         <meta name=\"color-scheme\" content=\"light dark\">\
         <style>{}</style>",
        include_str!("../assets/monk.css")
    );
    Config::new()
        .with_window(
            WindowBuilder::new()
                .with_title(format!("{vault} — Monk"))
                .with_inner_size(LogicalSize::new(1280.0, 820.0))
                .with_min_inner_size(LogicalSize::new(720.0, 480.0)),
        )
        .with_custom_head(head)
        .with_disable_context_menu(true)
        .with_navigation_handler(|_| false)
        .with_menu(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_argument() {
        assert_eq!(vault_arg(vec!["/v".into()]), Ok(PathBuf::from("/v")));
        assert!(vault_arg(vec!["--help".into()]).is_err());
        assert!(vault_arg(vec!["a".into(), "b".into()]).is_err());
    }

    #[test]
    fn the_page_loads_nothing_remote() {
        let css = include_str!("../assets/monk.css");
        for page in [css, CSP] {
            assert!(!page.contains("http://") && !page.contains("https://"));
            assert!(!page.contains("@import") && !page.contains("url("));
        }
        assert!(CSP.contains("default-src 'none'"));
    }

    /// The webview may read the page as Latin-1 (the charset meta can come
    /// too late to count), so the stylesheet writes non-ASCII as CSS
    /// escapes (`"\21AA"`).
    #[test]
    fn the_stylesheet_is_ascii() {
        assert!(include_str!("../assets/monk.css").is_ascii());
    }
}
