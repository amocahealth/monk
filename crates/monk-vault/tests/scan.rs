//! Scanning a vault and resolving its links.

use std::fs;

use monk_vault::{Resolver, Target, Vault};

#[test]
fn scans_markdown_and_skips_state_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("Projects")).unwrap();
    fs::create_dir_all(root.join(".monk/graph")).unwrap();
    fs::create_dir_all(root.join(".obsidian")).unwrap();
    fs::write(root.join("Index.md"), "# Home\n[[Monk]] and [[Ghost]]").unwrap();
    fs::write(
        root.join("Projects/Monk.md"),
        "---\ntags: [project]\n---\nBack to [[Index]]",
    )
    .unwrap();
    fs::write(root.join(".monk/graph/Note.md"), "never scanned").unwrap();
    fs::write(root.join(".obsidian/x.md"), "never scanned").unwrap();
    fs::write(root.join("image.png"), [0u8, 1, 2]).unwrap();
    fs::write(root.join("Bad.md"), [0xffu8, 0xfe]).unwrap();

    let scan = Vault::open(root).unwrap().scan().unwrap();
    let ids: Vec<_> = scan.notes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["Index", "Projects/Monk"]);
    assert_eq!(
        scan.issues.len(),
        1,
        "non-UTF-8 file is reported, not fatal"
    );

    let resolver = Resolver::new(&scan.notes);
    let targets: Vec<_> = resolver
        .resolve_all(&scan.notes)
        .into_iter()
        .map(|l| l.target)
        .collect();
    assert_eq!(
        targets,
        [
            Target::Note("Projects/Monk".into()),
            Target::Missing("Ghost".into()),
            Target::Note("Index".into()),
        ]
    );
}

#[test]
fn example_vault_parses() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/vault");
    let scan = Vault::open(root).unwrap().scan().unwrap();
    assert!(scan.issues.is_empty());
    assert!(
        scan.notes.len() >= 3,
        "example vault should hold a few notes"
    );
}
