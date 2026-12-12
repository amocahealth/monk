//! Open web links in the system browser, and other vaults in windows of
//! their own. Note links never leave the app.

use std::io;
use std::path::Path;
use std::process::Command;

/// Open the vault or project at `root` in a new window: another
/// `monk-app`, as one window holds one folder (and its graph) at a time.
pub(crate) fn vault_window(root: &Path) -> io::Result<()> {
    if !root.is_dir() {
        return Err(io::Error::other(format!(
            "There is no folder {}",
            root.display()
        )));
    }
    Command::new(std::env::current_exe()?)
        .arg(root)
        .spawn()
        .map(drop)
}

/// Follow a `monk://` link in a new `monk-app`: it opens the link's vault in
/// a window of its own, or hands the link to the window that has it open.
pub(crate) fn link_window(url: &str) -> io::Result<()> {
    if !monk_app::deeplink::is_link(url) {
        return Err(io::Error::other(format!("not a monk:// link: {url}")));
    }
    Command::new(std::env::current_exe()?)
        .arg(url)
        .spawn()
        .map(drop)
}

/// Open `url` with the platform's opener. Only `http`, `https` and
/// `mailto` links are allowed out.
pub(crate) fn external(url: &str) -> io::Result<()> {
    is_external(url).ok_or_else(|| {
        io::Error::other(format!(
            "not opening {url}: only web and mail links open outside Monk"
        ))
    })?;
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    // Not `cmd /C start`: cmd would run whatever follows a `&` in the URL.
    #[cfg(windows)]
    let mut command = Command::new("explorer");
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut command = Command::new("xdg-open");
    command.arg(url).spawn().map(drop)
}

/// Open a page Monk exported (`.html` or `.pdf` under the vault's
/// `.monk/exports/`) in the system's viewer; nothing else.
pub(crate) fn export(root: &Path, file: &Path) -> io::Result<()> {
    let exports = root
        .join(monk_core::MONK_DIR)
        .join("exports")
        .canonicalize()?;
    let file = file.canonicalize()?;
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !file.starts_with(&exports) || !matches!(ext, "html" | "pdf") {
        return Err(io::Error::other(format!(
            "not opening {}: only Monk's exports open from here",
            file.display()
        )));
    }
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(windows)]
    let mut command = Command::new("explorer");
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut command = Command::new("xdg-open");
    command.arg(&file).spawn().map(drop)
}

/// Open the folder holding the memory store `store` in the file manager;
/// only that folder, and only if it is one.
pub(crate) fn memory_folder(store: &Path) -> io::Result<()> {
    let dir = store
        .parent()
        .ok_or_else(|| io::Error::other("the memory store has no folder"))?
        .canonicalize()?;
    if !dir.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a folder",
            dir.display()
        )));
    }
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(windows)]
    let mut command = Command::new("explorer");
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut command = Command::new("xdg-open");
    command.arg(&dir).spawn().map(drop)
}

/// Whether a link target is a web or mail link rather than a note.
pub(crate) fn is_external(target: &str) -> bool {
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|p| target.len() > p.len() && target[..p.len()].eq_ignore_ascii_case(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links_leave() {
        assert!(is_external("https://example.org") && is_external("MAILTO:a@b.c"));
        assert!(
            !is_external("file:///etc/passwd")
                && !is_external("javascript:alert(1)")
                && !is_external("Note")
        );
        assert!(external("file:///etc/passwd").is_err());
    }

    #[test]
    fn only_exports_open_as_files() {
        let dir = tempfile::tempdir().unwrap();
        let exports = dir.path().join(".monk/exports");
        std::fs::create_dir_all(&exports).unwrap();
        std::fs::write(exports.join("x.sh"), "echo").unwrap();
        std::fs::write(dir.path().join("note.html"), "").unwrap();
        assert!(export(dir.path(), &exports.join("x.sh")).is_err());
        assert!(export(dir.path(), &dir.path().join("note.html")).is_err());
        assert!(export(dir.path(), &exports.join("../../note.html")).is_err());
    }
}
