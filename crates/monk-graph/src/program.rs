//! Which `relate` executable to run.
//!
//! `[graph] relate_bin` is a name looked up on `PATH` (the default,
//! `relate`) or a path. A bare name that is not on `PATH` falls back to the
//! copy a Monk package installs beside its own programs (docs/adr/0017):
//! `<bin dir>/../lib/monk/<name>`, so `/usr/bin/monk` finds
//! `/usr/lib/monk/relate` (the `.deb`), else `<bin dir>/<name>`, where the
//! macOS app bundle (`Contents/MacOS/`) and the Windows installer put it.
//! A `relate` on `PATH` always wins, and is returned as its full path:
//! Windows looks in the program's own folder before `PATH`, so the bare
//! name would start the bundled copy there. A path the user set is used as
//! written. On Windows the name gets `.exe` when it has no extension.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Where a package puts the programs Monk bundles, relative to the folder
/// holding Monk's own binaries.
pub const BUNDLED_DIR: &str = "../lib/monk";

/// The program to start for `bin`.
pub fn program(bin: &Path) -> PathBuf {
    let exe = std::env::current_exe().ok();
    // macOS reports the path the program was started by, which may be a
    // symlink (`/usr/local/bin/monk` to the one in `Monk.app`); the
    // bundled copy is beside the real file. (Not on Windows, where it would
    // turn the path into a `\\?\` one.)
    #[cfg(not(windows))]
    let exe = exe.map(|e| std::fs::canonicalize(&e).unwrap_or(e));
    resolve(bin, std::env::var_os("PATH").as_deref(), exe.as_deref())
}

fn resolve(bin: &Path, path_var: Option<&OsStr>, exe: Option<&Path>) -> PathBuf {
    resolve_with(bin, path_var, exe, std::env::consts::EXE_SUFFIX)
}

fn resolve_with(bin: &Path, path_var: Option<&OsStr>, exe: Option<&Path>, suffix: &str) -> PathBuf {
    let bare = bin.components().count() == 1 && !bin.is_absolute();
    if !bare {
        return bin.to_path_buf();
    }
    let file = file_name(bin, suffix);
    if let Some(found) = on_path(&file, path_var) {
        return found;
    }
    let Some(dir) = exe.and_then(Path::parent) else {
        return bin.to_path_buf();
    };
    [dir.join(BUNDLED_DIR).join(&file), dir.join(&file)]
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| normalize(&p))
        .unwrap_or_else(|| bin.to_path_buf())
}

/// `name` as a file: with the platform's executable suffix (`.exe`) when
/// it has no extension of its own.
fn file_name(name: &Path, suffix: &str) -> PathBuf {
    if suffix.is_empty() || name.extension().is_some() {
        name.to_path_buf()
    } else {
        let mut file = name.as_os_str().to_owned();
        file.push(suffix);
        PathBuf::from(file)
    }
}

/// The first `PATH` entry holding `file`.
fn on_path(file: &Path, path_var: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path_var?)
        .map(|dir| dir.join(file))
        .find(|p| p.is_file())
}

/// `a/b/../c` as `a/c`, for readable messages (`monk doctor`).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// `<root>/usr/bin/monk` and, if `bundled`, `<root>/usr/lib/monk/relate`.
    fn layout(bundled: bool) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("usr/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("monk"), "").unwrap();
        if bundled {
            let lib = root.path().join("usr/lib/monk");
            fs::create_dir_all(&lib).unwrap();
            fs::write(lib.join("relate"), "").unwrap();
        }
        let exe = bin.join("monk");
        (root, exe)
    }

    #[test]
    fn falls_back_to_the_bundled_copy() {
        let (root, exe) = layout(true);
        let empty = tempfile::tempdir().unwrap();
        let got = resolve(
            Path::new("relate"),
            Some(empty.path().as_os_str()),
            Some(&exe),
        );
        assert_eq!(got, root.path().join("usr/lib/monk/relate"));
    }

    #[test]
    fn a_relate_on_path_wins() {
        let (_root, exe) = layout(true);
        let path_dir = tempfile::tempdir().unwrap();
        fs::write(path_dir.path().join("relate"), "").unwrap();
        let got = resolve(
            Path::new("relate"),
            Some(path_dir.path().as_os_str()),
            Some(&exe),
        );
        assert_eq!(got, path_dir.path().join("relate"));
    }

    #[test]
    fn a_set_path_is_used_as_written() {
        let (_root, exe) = layout(true);
        let set = Path::new("/opt/relate/bin/relate");
        assert_eq!(resolve(set, None, Some(&exe)), set);
        let relative = Path::new("tools/relate");
        assert_eq!(resolve(relative, None, Some(&exe)), relative);
    }

    #[test]
    fn falls_back_to_a_copy_beside_the_program() {
        // Monk.app/Contents/MacOS/{monk-app,relate}; the Windows installer
        // puts monk-app.exe and relate.exe in one folder the same way.
        let root = tempfile::tempdir().unwrap();
        let macos = root.path().join("Monk.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        fs::write(macos.join("relate"), "").unwrap();
        let exe = macos.join("monk-app");
        let got = resolve_with(Path::new("relate"), None, Some(&exe), "");
        assert_eq!(got, macos.join("relate"));

        let win = root.path().join("Monk");
        fs::create_dir_all(&win).unwrap();
        fs::write(win.join("relate.exe"), "").unwrap();
        let exe = win.join("monk-app.exe");
        let got = resolve_with(Path::new("relate"), None, Some(&exe), ".exe");
        assert_eq!(got, win.join("relate.exe"));
        // A name with an extension is taken as it is.
        let got = resolve_with(Path::new("relate.exe"), None, Some(&exe), ".exe");
        assert_eq!(got, win.join("relate.exe"));
    }

    #[test]
    fn a_relate_exe_on_path_wins_on_windows() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("relate.exe"), "").unwrap();
        let exe = root.path().join("monk-app.exe");
        let path_dir = tempfile::tempdir().unwrap();
        fs::write(path_dir.path().join("relate.exe"), "").unwrap();
        let got = resolve_with(
            Path::new("relate"),
            Some(path_dir.path().as_os_str()),
            Some(&exe),
            ".exe",
        );
        // The full path: `Command` on Windows would find the bundled
        // relate.exe beside the program before searching PATH.
        assert_eq!(got, path_dir.path().join("relate.exe"));
    }

    #[test]
    fn without_a_bundled_copy_the_name_stays() {
        let (_root, exe) = layout(false);
        assert_eq!(
            resolve(Path::new("relate"), None, Some(&exe)),
            PathBuf::from("relate")
        );
        assert_eq!(
            resolve(Path::new("relate"), None, None),
            PathBuf::from("relate")
        );
    }
}
