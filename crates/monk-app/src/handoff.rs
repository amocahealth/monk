//! A `monk://` link for a vault that a window already has open. One window
//! holds a vault at a time (`.monk/app.lock`), so a second `monk-app`
//! started with a link for it leaves the link here and exits. The window
//! takes it within a moment ([`Handoff::take`]), reads it again against the
//! recent list ([`crate::deeplink::route`]), and shows the note.
//!
//! Links wait in the user's config folder, `<config>/app-links/<vault key>/`
//! (see [`crate::recent::config_dir`]), not in the vault: a file-sync tool
//! must not carry one to another machine where the vault is open too.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::AppError;
use crate::deeplink::is_link;
use crate::recent::config_dir;

/// Links older than this are dropped unread: their window was not there
/// to take them, and opening a note long after the click would surprise.
pub const MAX_AGE: Duration = Duration::from_secs(30);

/// The longest link accepted, in bytes.
const MAX_LEN: usize = 8 * 1024;

/// The hand-off folders under `dir` (normally [`config_dir`]).
#[derive(Debug, Clone)]
pub struct Handoff {
    dir: PathBuf,
}

impl Handoff {
    /// Hand-off folders under `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Handoff {
        Handoff { dir: dir.into() }
    }

    /// The folders in the user's config folder.
    pub fn user() -> Handoff {
        Handoff::new(config_dir())
    }

    /// Where links for the vault at `root` wait.
    fn inbox(&self, root: &Path) -> PathBuf {
        self.dir.join("app-links").join(vault_key(root))
    }

    /// Leave `url` for the window that has the vault at `root` open.
    pub fn send(&self, root: &Path, url: &str) -> Result<(), AppError> {
        if !is_link(url) || url.len() > MAX_LEN {
            return Err(AppError::Invalid(format!("not a monk:// link: {url}")));
        }
        let inbox = self.inbox(root);
        fs::create_dir_all(&inbox).map_err(io)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let name = format!("{nanos:024}-{}.link", std::process::id());
        // Written aside and renamed, so the window never reads half a link.
        let tmp = inbox.join(format!(".{name}.tmp"));
        fs::write(&tmp, url).map_err(io)?;
        fs::rename(&tmp, inbox.join(name)).map_err(io)
    }

    /// The links left for the vault at `root`, oldest first, each removed
    /// as it is read. Links past [`MAX_AGE`] are removed unread.
    pub fn take(&self, root: &Path) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.inbox(root)) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "link"))
            .collect();
        files.sort();
        let now = SystemTime::now();
        let mut links = Vec::new();
        for file in files {
            let fresh = fs::metadata(&file)
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).unwrap_or_default() <= MAX_AGE);
            let text = fresh.then(|| read_link(&file)).flatten();
            _ = fs::remove_file(&file);
            links.extend(text);
        }
        links
    }
}

/// The text of a link file, if it is a link of a sane length.
fn read_link(file: &Path) -> Option<String> {
    let mut text = String::new();
    fs::File::open(file)
        .ok()?
        .take(MAX_LEN as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    let text = text.trim().to_owned();
    (text.len() <= MAX_LEN && is_link(&text)).then_some(text)
}

/// A folder name for the vault at `root`: FNV-1a over its resolved path,
/// stable across builds (unlike std's hasher), so an upgraded `monk-app`
/// still reaches a window started before the upgrade.
fn vault_key(root: &Path) -> String {
    let path = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn io(e: std::io::Error) -> AppError {
    AppError::Invalid(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Handoff, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("A"), dir.path().join("B"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let h = Handoff::new(dir.path().join("cfg"));
        (dir, h, a, b)
    }

    #[test]
    fn links_reach_their_vault_once_in_order() {
        let (_d, h, a, b) = setup();
        h.send(&a, "monk://open?vault=A&note=One").unwrap();
        h.send(&a, "monk://open?vault=A&note=Two").unwrap();
        h.send(&b, "monk://open?vault=B").unwrap();
        assert_eq!(
            h.take(&a),
            [
                "monk://open?vault=A&note=One",
                "monk://open?vault=A&note=Two"
            ]
        );
        assert!(h.take(&a).is_empty(), "taken links are gone");
        assert_eq!(h.take(&b), ["monk://open?vault=B"]);
        // Nothing waits in the vault itself.
        assert_eq!(fs::read_dir(&a).unwrap().count(), 0);
    }

    #[test]
    fn only_links_are_sent_or_taken() {
        let (_d, h, a, _) = setup();
        assert!(h.send(&a, "https://example.org").is_err());
        assert!(
            h.send(&a, &format!("monk://open?vault={}", "x".repeat(MAX_LEN)))
                .is_err()
        );
        // Files that are not links, or are half written, are not taken.
        let inbox = h.inbox(&a);
        fs::create_dir_all(&inbox).unwrap();
        fs::write(inbox.join("1.link"), "file:///etc/passwd").unwrap();
        fs::write(inbox.join(".2.link.tmp"), "monk://open?vault=A").unwrap();
        assert!(h.take(&a).is_empty());
        assert!(inbox.join(".2.link.tmp").exists());
    }

    #[test]
    fn stale_links_are_dropped() {
        let (_d, h, a, _) = setup();
        h.send(&a, "monk://open?vault=A").unwrap();
        let file = fs::read_dir(h.inbox(&a)).unwrap().next().unwrap().unwrap();
        let old = SystemTime::now() - MAX_AGE - Duration::from_secs(5);
        fs::File::options()
            .write(true)
            .open(file.path())
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(h.take(&a).is_empty());
        assert!(!file.path().exists());
    }

    #[test]
    fn a_vault_has_one_key_however_it_is_named() {
        let (_d, _h, a, b) = setup();
        assert_eq!(vault_key(&a), vault_key(&a.join("../A")));
        assert_ne!(vault_key(&a), vault_key(&b));
    }
}
