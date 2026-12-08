//! Open web links in the system browser. Note links never leave the app.

use std::io;
use std::process::Command;

/// Open `url` with the platform's opener. Only `http`, `https` and
/// `mailto` links are allowed out.
pub fn external(url: &str) -> io::Result<()> {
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

/// Whether a link target is a web or mail link rather than a note.
pub fn is_external(target: &str) -> bool {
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
}
