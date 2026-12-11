//! `monk://open?vault=NAME&note=PATH` links, as the OS hands them to the
//! app. `vault` is a folder name or path from the recent list (a link can
//! never open a folder the user has not opened before), and `note` a path
//! inside it (`.md` may be left out). `file` is accepted for `note`, as in
//! Obsidian's links.

use std::fs;
use std::path::{Component, Path, PathBuf};

use monk_vault::percent_decode;

use crate::recent::Recent;

/// What a `monk://open` link asks to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLink {
    /// The vault's folder, from the recent list.
    pub vault: PathBuf,
    /// A note inside it, vault-relative with `/`, when the link names one.
    pub note: Option<String>,
}

/// Why a link cannot be followed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The URL does not start with `monk://`.
    #[error("not a monk:// link")]
    NotMonk,
    /// The link asks for something other than `open`.
    #[error("monk://{0} is not something Monk can do (try monk://open)")]
    Action(String),
    /// The link has no `vault=`.
    #[error("the link names no vault (vault=...)")]
    NoVault,
    /// The vault is not in the recent list, or its folder is gone.
    #[error("{0:?} is not a vault you have opened in Monk; open it once first")]
    UnknownVault(String),
    /// The note is not a file inside the vault, or names a hidden folder.
    #[error("{0:?} is not a note in the vault")]
    BadNote(String),
}

/// Whether a command-line argument is a deep link.
pub fn is_link(arg: &str) -> bool {
    arg.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("monk://"))
}

/// Read `url` against the recent vaults.
pub fn parse(url: &str, recent: &Recent) -> Result<DeepLink, LinkError> {
    if !is_link(url) {
        return Err(LinkError::NotMonk);
    }
    let rest = &url[7..];
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let action = action.trim_end_matches('/');
    if !action.eq_ignore_ascii_case("open") {
        return Err(LinkError::Action(action.to_owned()));
    }
    let (mut vault, mut note) = (None, None);
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_decode(&v.replace('+', " "));
        match k {
            "vault" => vault = Some(v),
            "note" | "file" => note = Some(v),
            _ => {}
        }
    }
    let key = vault.filter(|v| !v.is_empty()).ok_or(LinkError::NoVault)?;
    let found = recent
        .find(&key)
        .filter(|v| v.kind == crate::recent::FolderKind::Vault && v.exists())
        .ok_or_else(|| LinkError::UnknownVault(key.clone()))?;
    let note = match note.filter(|n| !n.is_empty()) {
        None => None,
        Some(n) => Some(note_in(&found.path, &n).ok_or(LinkError::BadNote(n))?),
    };
    Ok(DeepLink {
        vault: found.path,
        note,
    })
}

/// What a window on the vault at `root` does with a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The link is for this window's vault: show the note, if it names one.
    Here(Option<String>),
    /// Another vault: it opens in a window of its own.
    Elsewhere(DeepLink),
}

/// Read `url`, handed to the window on the vault at `root`, against the
/// recent vaults. The window checks it again whoever checked it before:
/// a link from another `monk-app` (see [`crate::handoff`]) or the system.
pub fn route(url: &str, recent: &Recent, root: &Path) -> Result<Route, LinkError> {
    let link = parse(url, recent)?;
    // Both resolved: the recent list keeps the path as it was when the
    // vault was opened, and a vault moved since may be reached through a
    // symlink left in its place.
    let here = match (fs::canonicalize(root), fs::canonicalize(&link.vault)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    Ok(if here {
        Route::Here(link.note)
    } else {
        Route::Elsewhere(link)
    })
}

/// `name` as a file of the vault at `root`: plain relative components only
/// (no `..`, no absolute path, no hidden folder such as `.monk`), and the
/// file must exist inside the vault once links are resolved.
fn note_in(root: &Path, name: &str) -> Option<String> {
    if name.contains(['\\', '\0']) {
        return None;
    }
    let mut rel = name.trim_start_matches("./").to_owned();
    if Path::new(&rel).extension().is_none() {
        rel.push_str(".md");
    }
    let path = Path::new(&rel);
    let plain = path.components().all(|c| match c {
        Component::Normal(s) => !s.to_string_lossy().starts_with('.'),
        _ => false,
    });
    if !plain {
        return None;
    }
    let real = fs::canonicalize(root.join(path)).ok()?;
    let root = fs::canonicalize(root).ok()?;
    (real.starts_with(&root) && real.is_file()).then_some(rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_core::MONK_DIR;

    fn setup() -> (tempfile::TempDir, Recent, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("My Notes");
        fs::create_dir_all(vault.join(MONK_DIR)).unwrap();
        fs::create_dir_all(vault.join("Books")).unwrap();
        fs::write(vault.join("Books/Dune.md"), "# Dune\n").unwrap();
        fs::write(vault.join(".monk/config.toml"), "").unwrap();
        fs::write(dir.path().join("secret.md"), "outside\n").unwrap();
        let recent = Recent::new(dir.path().join("cfg"));
        recent.touch(&vault).unwrap();
        (dir, recent, fs::canonicalize(vault).unwrap())
    }

    #[test]
    fn opens_known_vaults_and_their_notes() {
        let (_d, recent, vault) = setup();
        let l = parse("monk://open?vault=My%20Notes&note=Books/Dune", &recent).unwrap();
        assert_eq!(l.vault, vault);
        assert_eq!(l.note.as_deref(), Some("Books/Dune.md"));
        let l = parse("MONK://open/?vault=my+notes&file=Books%2FDune.md", &recent).unwrap();
        assert_eq!(l.note.as_deref(), Some("Books/Dune.md"));
        let l = parse("monk://open?vault=My%20Notes", &recent).unwrap();
        assert_eq!(l.note, None);
        let by_path = format!("monk://open?vault={}", vault.display());
        assert_eq!(parse(&by_path, &recent).unwrap().vault, vault);
    }

    #[test]
    fn refuses_unknown_vaults_and_paths_out_of_the_vault() {
        let (dir, recent, _) = setup();
        let p = |u: &str| parse(u, &recent);
        assert_eq!(p("https://example.org"), Err(LinkError::NotMonk));
        assert!(matches!(
            p("monk://delete?vault=My%20Notes"),
            Err(LinkError::Action(_))
        ));
        assert_eq!(p("monk://open?note=Books/Dune"), Err(LinkError::NoVault));
        assert!(matches!(
            p("monk://open?vault=Other"),
            Err(LinkError::UnknownVault(_))
        ));
        // A folder that was never opened, even one that is a vault.
        let stranger = dir.path().join("Stranger");
        fs::create_dir_all(stranger.join(MONK_DIR)).unwrap();
        let u = format!("monk://open?vault={}", stranger.display());
        assert!(matches!(p(&u), Err(LinkError::UnknownVault(_))));
        for note in [
            "../secret",
            "..%2Fsecret.md",
            "Books/../../secret",
            "/etc/passwd",
            "%2Fetc%2Fpasswd",
            "Books%5C..%5C..%5Csecret.md",
            ".monk/config.toml",
            "Books/Missing",
            "Books",
            "Books/Dune.md%00.txt",
        ] {
            let u = format!("monk://open?vault=My%20Notes&note={note}");
            assert!(matches!(p(&u), Err(LinkError::BadNote(_))), "{note}");
        }
    }

    #[test]
    fn a_window_routes_links_for_its_own_vault_and_others() {
        let (dir, recent, vault) = setup();
        let other = dir.path().join("Other");
        fs::create_dir_all(other.join(MONK_DIR)).unwrap();
        recent.touch(&other).unwrap();
        let r = |u: &str| route(u, &recent, &vault);
        assert_eq!(
            r("monk://open?vault=My%20Notes&note=Books/Dune"),
            Ok(Route::Here(Some("Books/Dune.md".into())))
        );
        assert_eq!(r("monk://open?vault=My%20Notes"), Ok(Route::Here(None)));
        assert!(matches!(
            r("monk://open?vault=Other"),
            Ok(Route::Elsewhere(DeepLink { note: None, .. }))
        ));
        // The receiving window refuses what a link may not open, whoever
        // handed it over.
        assert!(matches!(
            r("monk://open?vault=Stranger"),
            Err(LinkError::UnknownVault(_))
        ));
        assert!(matches!(
            r("monk://open?vault=My%20Notes&note=../secret"),
            Err(LinkError::BadNote(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_moved_vault_reached_through_a_symlink_is_here() {
        let (dir, recent, vault) = setup();
        let moved = dir.path().join("Moved");
        fs::rename(&vault, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &vault).unwrap();
        assert_eq!(
            route("monk://open?vault=My%20Notes", &recent, &moved),
            Ok(Route::Here(None))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_vault_cannot_lead_out_of_it() {
        let (dir, recent, vault) = setup();
        std::os::unix::fs::symlink(dir.path().join("secret.md"), vault.join("Leak.md")).unwrap();
        let r = parse("monk://open?vault=My%20Notes&note=Leak", &recent);
        assert!(matches!(r, Err(LinkError::BadNote(_))), "{r:?}");
    }
}
