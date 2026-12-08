//! Print an exported page to PDF with a local headless Chromium (Chrome,
//! Edge, Brave and Chromium all take the same flags). Nothing is installed
//! or downloaded: without such a browser, open the HTML and print it.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::PublishError;

/// Browsers tried, in order, after `MONK_BROWSER`.
const NAMES: &[&str] = &[
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
    "microsoft-edge",
    "brave-browser",
    "chrome",
    "msedge",
];
const MAC_APPS: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

/// A Chromium-family browser: `MONK_BROWSER` if set, else the first of the
/// usual names on `PATH` (and the usual app paths on macOS).
pub fn find_browser() -> Option<PathBuf> {
    if let Some(b) = env::var_os("MONK_BROWSER").filter(|b| !b.is_empty()) {
        return Some(PathBuf::from(b));
    }
    let path = env::var_os("PATH")?;
    for name in NAMES {
        for dir in env::split_paths(&path) {
            let candidate = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    MAC_APPS
        .iter()
        .map(PathBuf::from)
        .find(|p| cfg!(target_os = "macos") && p.is_file())
}

/// Print `html` (a file) to `pdf`. Returns the browser used.
pub fn print_pdf(html: &Path, pdf: &Path) -> Result<PathBuf, PublishError> {
    let browser = find_browser().ok_or_else(|| {
        PublishError::Refused(
            "no Chromium-family browser found (set MONK_BROWSER); open the HTML export and print it to PDF instead".into(),
        )
    })?;
    let html = html.canonicalize().map_err(|e| crate::io_err(html, e))?;
    let pdf_abs = std::path::absolute(pdf).map_err(|e| crate::io_err(pdf, e))?;
    let mut print_to = std::ffi::OsString::from("--print-to-pdf=");
    print_to.push(&pdf_abs);
    let status = Command::new(&browser)
        .args(["--headless", "--disable-gpu", "--no-pdf-header-footer"])
        .arg(print_to)
        .arg(file_url(&html))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| PublishError::Refused(format!("cannot run {}: {e}", browser.display())))?;
    if !status.success() || !pdf_abs.is_file() {
        return Err(PublishError::Refused(format!(
            "{} did not print the PDF ({status})",
            browser.display()
        )));
    }
    Ok(browser)
}

/// `file://` URL of an absolute path, percent-encoded.
fn file_url(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/'); // C:/...
    }
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(b as char);
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_are_encoded() {
        assert_eq!(
            file_url(Path::new("/tmp/My Note é.html")),
            "file:///tmp/My%20Note%20%C3%A9.html"
        );
    }
}
