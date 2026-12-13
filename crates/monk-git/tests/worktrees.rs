//! Working trees for agents (docs/terminal.md), against the real `git`.

#![allow(clippy::unwrap_used)]

use std::process::Command;

use monk_git::Git;

#[test]
fn a_worktree_is_added_listed_and_removed_only_when_clean() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("skipping: git is not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = Git::new(&repo, "git");
    git.init().unwrap();
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git.commit_all(Some("start")).unwrap().unwrap();

    let tree = tmp.path().join("trees/fix-bug");
    git.worktree_add(&tree, "monk/fix-bug").unwrap();
    assert!(tree.join("a.txt").is_file());
    let trees = git.worktrees().unwrap();
    assert_eq!(trees.len(), 2);
    assert_eq!(trees[1].1.as_deref(), Some("monk/fix-bug"));
    assert_eq!(
        trees[1].0.canonicalize().unwrap(),
        tree.canonicalize().unwrap()
    );

    // An agent's uncommitted work is not thrown away.
    std::fs::write(tree.join("a.txt"), "changed\n").unwrap();
    assert!(git.worktree_remove(&tree).is_err());
    assert!(tree.is_dir());
    Git::new(&tree, "git")
        .commit_all(Some("agent work"))
        .unwrap()
        .unwrap();
    git.worktree_remove(&tree).unwrap();
    assert!(!tree.exists());
    assert_eq!(git.worktrees().unwrap().len(), 1);
    // The repository's own files were never touched.
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "a\n");
}
