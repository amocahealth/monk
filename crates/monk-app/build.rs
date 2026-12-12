//! Build the example vaults into the binary (`src/examples.rs`): an
//! installed app has no checkout to copy them from. Writes
//! `$OUT_DIR/examples.rs`, one `&[(path, bytes)]` per example, with the
//! paths relative to the example and `/`-separated.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// `examples/<folder>` and the name of the constant that holds it.
const EXAMPLES: &[(&str, &str)] = &[("research-vault", "RESEARCH_VAULT")];

fn main() {
    let env =
        |k: &str| PathBuf::from(std::env::var_os(k).expect("cargo sets it for build scripts"));
    let examples = env("CARGO_MANIFEST_DIR").join("../../examples");
    let mut out = String::new();
    for (folder, name) in EXAMPLES {
        let root = examples.join(folder);
        println!("cargo::rerun-if-changed={}", root.display());
        let mut files = Vec::new();
        walk(&root, &root, &mut files);
        files.sort();
        assert!(!files.is_empty(), "no files in {}", root.display());
        _ = writeln!(out, "pub(crate) static {name}: &[(&str, &[u8])] = &[");
        for (rel, abs) in files {
            let abs = abs.canonicalize().expect("a file just listed exists");
            _ = writeln!(out, "    ({rel:?}, include_bytes!({:?})),", abs.display());
        }
        _ = writeln!(out, "];");
    }
    let dest = env("OUT_DIR").join("examples.rs");
    std::fs::write(&dest, out).expect("OUT_DIR is writable");
}

/// Every file under `dir`, but the local state a run may have left in
/// `.monk/` (graph, history, caches): of `.monk/`, only `types/` is kept.
fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        let path = entry.path();
        let rel: Vec<String> = path
            .strip_prefix(root)
            .expect("walked from root")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if rel.first().is_some_and(|c| c == ".monk") && rel.get(1).is_some_and(|c| c != "types") {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, files);
        } else {
            files.push((rel.join("/"), path));
        }
    }
}
