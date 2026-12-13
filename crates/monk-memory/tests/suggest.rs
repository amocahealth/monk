//! Promotion suggestions on a copy of `examples/vault`: the ranking is a
//! pure function of the notes, so it is pinned here.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::Path;

use monk_core::SuggestConfig;
use monk_memory::suggest::suggest;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

#[test]
fn the_example_vault_ranks_the_same_every_time() {
    let dir = tempfile::tempdir().unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/vault"),
        dir.path(),
    );
    let notes = monk_vault::Vault::open(dir.path())
        .unwrap()
        .scan()
        .unwrap()
        .notes;
    // Time 0: no note counts as unchanged for long, whatever its copy time.
    let ranked = suggest(&notes, &SuggestConfig::default(), &BTreeSet::new(), 0);
    let top: Vec<&str> = ranked.iter().take(6).map(|c| c.id.as_str()).collect();
    assert_eq!(
        top,
        [
            "Projects/Monk",
            "Books/Dune",
            "Books/Piranesi",
            "Concepts/Knowledge Graph",
            "Concepts/Second Brain",
            "Books/The Left Hand of Darkness",
        ]
    );
    let skip = BTreeSet::from(["Projects/Monk".to_owned(), "Books/Dune".to_owned()]);
    let again = suggest(&notes, &SuggestConfig::default(), &skip, 0);
    assert_eq!(again.len(), ranked.len() - 2);
    assert!(again.iter().all(|c| !skip.contains(&c.id)));
}
