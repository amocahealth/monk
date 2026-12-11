//! The language servers Monk knows how to find on `PATH`, and the folder a
//! server serves for a file. A server installed from an extension, or one
//! the user names in `code.toml`, comes first (`monk-app` decides).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A server Monk can start when its program is on `PATH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    /// Its name.
    pub name: &'static str,
    /// The languages it serves (the editor's language ids, which are the
    /// protocol's `languageId`s).
    pub languages: &'static [&'static str],
    /// The program.
    pub program: &'static str,
    /// Its arguments.
    pub args: &'static [&'static str],
    /// Its settings section (sent as `initializationOptions` too).
    pub section: Option<&'static str>,
    /// Files that mark the root of a project in its language, nearest
    /// first: `Cargo.toml`, `go.mod`.
    pub roots: &'static [&'static str],
}

/// The servers Monk knows, in order of preference for a language.
pub const KNOWN: &[Known] = &[
    Known {
        name: "rust-analyzer",
        languages: &["rust"],
        program: "rust-analyzer",
        args: &[],
        section: Some("rust-analyzer"),
        roots: &["Cargo.toml"],
    },
    Known {
        name: "gopls",
        languages: &["go"],
        program: "gopls",
        args: &[],
        section: Some("gopls"),
        roots: &["go.work", "go.mod"],
    },
    Known {
        name: "clangd",
        languages: &["c", "cpp"],
        program: "clangd",
        args: &[],
        section: None,
        roots: &[
            "compile_commands.json",
            "compile_flags.txt",
            ".clangd",
            "CMakeLists.txt",
        ],
    },
    Known {
        name: "pyright",
        languages: &["python"],
        program: "pyright-langserver",
        args: &["--stdio"],
        section: Some("python"),
        roots: &[
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "requirements.txt",
        ],
    },
    Known {
        name: "basedpyright",
        languages: &["python"],
        program: "basedpyright-langserver",
        args: &["--stdio"],
        section: Some("basedpyright"),
        roots: &[
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "requirements.txt",
        ],
    },
    Known {
        name: "typescript-language-server",
        languages: &[
            "javascript",
            "javascriptreact",
            "typescript",
            "typescriptreact",
        ],
        program: "typescript-language-server",
        args: &["--stdio"],
        section: None,
        roots: &["tsconfig.json", "jsconfig.json", "package.json"],
    },
    Known {
        name: "taplo",
        languages: &["toml"],
        program: "taplo",
        args: &["lsp", "stdio"],
        section: None,
        roots: &[],
    },
    Known {
        name: "bash-language-server",
        languages: &["shellscript"],
        program: "bash-language-server",
        args: &["start"],
        section: None,
        roots: &[],
    },
    Known {
        name: "json-language-server",
        languages: &["json"],
        program: "vscode-json-language-server",
        args: &["--stdio"],
        section: None,
        roots: &[],
    },
    Known {
        name: "yaml-language-server",
        languages: &["yaml"],
        program: "yaml-language-server",
        args: &["--stdio"],
        section: Some("yaml"),
        roots: &[],
    },
    Known {
        name: "css-language-server",
        languages: &["css"],
        program: "vscode-css-language-server",
        args: &["--stdio"],
        section: None,
        roots: &[],
    },
    Known {
        name: "html-language-server",
        languages: &["html"],
        program: "vscode-html-language-server",
        args: &["--stdio"],
        section: None,
        roots: &[],
    },
];

/// The known server named `name`.
pub fn known(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.name == name)
}

/// The known servers for `language`, in order of preference.
pub fn for_language(language: &str) -> impl Iterator<Item = &'static Known> + '_ {
    KNOWN
        .iter()
        .filter(move |k| k.languages.contains(&language))
}

/// `program` in one of the folders of `path` (a `PATH` value), or as it is
/// if it names a file itself.
pub fn find_program(program: &str, path: Option<&OsString>) -> Option<PathBuf> {
    let p = Path::new(program);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(str::to_ascii_lowercase)
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(path?).find_map(|dir| {
        exts.iter().find_map(|ext| {
            let candidate = dir.join(format!("{program}{ext}"));
            is_program(&candidate).then_some(candidate)
        })
    })
}

#[cfg(unix)]
fn is_program(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(p: &Path) -> bool {
    p.is_file()
}

/// The folder a server serves `file` from: the nearest folder holding one
/// of `markers` between the file and `top` (the project), else `top`. For
/// Rust, the outermost `Cargo.toml` wins, so a workspace is one root.
pub fn root_for(file: &Path, top: &Path, markers: &[&str]) -> PathBuf {
    let mut found: Option<PathBuf> = None;
    let mut dir = file.parent();
    while let Some(d) = dir {
        if !d.starts_with(top) {
            break;
        }
        if markers.iter().any(|m| d.join(m).exists()) {
            found = Some(d.to_path_buf());
            // Cargo workspaces: keep going up for the outer manifest.
            if markers != ["Cargo.toml"] {
                break;
            }
        }
        if d == top {
            break;
        }
        dir = d.parent();
    }
    found.unwrap_or_else(|| top.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_is_the_nearest_marker_or_the_workspace() {
        let t = tempfile::tempdir().unwrap();
        let top = t.path();
        std::fs::create_dir_all(top.join("crates/a/src")).unwrap();
        std::fs::create_dir_all(top.join("web/src")).unwrap();
        std::fs::write(top.join("Cargo.toml"), "[workspace]").unwrap();
        std::fs::write(top.join("crates/a/Cargo.toml"), "[package]").unwrap();
        std::fs::write(top.join("web/package.json"), "{}").unwrap();
        let rs = top.join("crates/a/src/lib.rs");
        assert_eq!(root_for(&rs, top, &["Cargo.toml"]), top, "the workspace");
        let ts = top.join("web/src/a.ts");
        assert_eq!(root_for(&ts, top, &["package.json"]), top.join("web"));
        assert_eq!(
            root_for(&ts, top, &["go.mod"]),
            top,
            "no marker: the project"
        );
    }

    #[cfg(unix)]
    #[test]
    fn programs_are_found_on_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let bin = t.path().join("fake-ls");
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        let path = OsString::from(format!("/nonexistent:{}", t.path().display()));
        assert_eq!(find_program("fake-ls", Some(&path)), None, "not executable");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program("fake-ls", Some(&path)), Some(bin.clone()));
        assert_eq!(find_program(bin.to_str().unwrap(), None), Some(bin));
        assert_eq!(
            for_language("rust").next().map(|k| k.name),
            Some("rust-analyzer")
        );
        assert_eq!(for_language("python").count(), 2);
    }
}
