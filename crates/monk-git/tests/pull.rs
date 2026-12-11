//! Pulls between two clones of one bare remote, against the real `git`.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use monk_git::{Git, GitError, PullKind};
use monk_vault::Vault;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.org"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare remote and two vaults cloned from it, with `A.md` and `B.md`.
fn setup() -> Option<(tempfile::TempDir, Git, Git)> {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("skipping: git is not installed");
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let remote = tmp.path().join("remote.git");
    git(
        tmp.path(),
        &["init", "--quiet", "--bare", "-b", "main", "remote.git"],
    );
    let one = tmp.path().join("one");
    let two = tmp.path().join("two");
    git(
        tmp.path(),
        &["clone", "--quiet", remote.to_str().unwrap(), "one"],
    );
    git(&one, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    fs::write(one.join("A.md"), "alpha\nshared\n").unwrap();
    fs::write(one.join("B.md"), "beta\n").unwrap();
    let a = Git::new(&one, "git");
    assert!(!a.init().unwrap(), "already a repository");
    a.commit_all(Some("start")).unwrap().expect("committed");
    git(&one, &["push", "--quiet", "-u", "origin", "main"]);
    git(
        tmp.path(),
        &["clone", "--quiet", remote.to_str().unwrap(), "two"],
    );
    let b = Git::new(&two, "git");
    b.init().unwrap();
    Some((tmp, a, b))
}

#[test]
fn fast_forward_goes_through_reviewed_edits() {
    let Some((_tmp, a, b)) = setup() else { return };
    fs::write(a.root().join("A.md"), "alpha\nchanged\n").unwrap();
    fs::write(a.root().join("C.md"), "new\n").unwrap();
    fs::remove_file(a.root().join("B.md")).unwrap();
    a.commit_all(None).unwrap().expect("committed");
    a.push().unwrap();

    let vault = Vault::open(b.root()).unwrap();
    b.fetch().unwrap();
    let plan = b.plan_pull(&vault).unwrap();
    assert_eq!(plan.kind, PullKind::FastForward);
    let mut seen: Vec<_> = plan
        .incoming
        .iter()
        .map(|i| (i.status, i.path.as_str()))
        .collect();
    seen.sort();
    assert_eq!(seen, [('A', "C.md"), ('D', "B.md"), ('M', "A.md")]);
    assert_eq!(
        fs::read_to_string(b.root().join("A.md")).unwrap(),
        "alpha\nshared\n",
        "planning writes nothing"
    );

    let out = b.apply_pull(&vault, &plan).unwrap();
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
    assert_eq!(
        out.head.as_deref(),
        Some(plan.theirs.as_str()),
        "a true fast-forward"
    );
    assert_eq!(
        fs::read_to_string(b.root().join("A.md")).unwrap(),
        "alpha\nchanged\n"
    );
    assert_eq!(fs::read_to_string(b.root().join("C.md")).unwrap(), "new\n");
    assert!(!b.root().join("B.md").exists());
    assert!(
        b.root().join(".trash/B.md").exists(),
        "deletions go to the trash"
    );
    assert_eq!(vault.history().of("A.md").unwrap()[0].reason, "sync");
    assert!(
        b.status().unwrap().changes.is_empty(),
        "the trash is not tracked"
    );
    assert_eq!(b.plan_pull(&vault).unwrap().kind, PullKind::UpToDate);
}

#[test]
fn both_sides_changed_means_a_merge_and_a_conflict_copy() {
    let Some((_tmp, a, b)) = setup() else { return };
    fs::write(a.root().join("A.md"), "alpha\ntheirs\n").unwrap();
    fs::write(a.root().join("D.md"), "from one\n").unwrap();
    a.commit_all(None).unwrap();
    a.push().unwrap();

    fs::write(b.root().join("A.md"), "alpha\nours\n").unwrap();
    fs::write(b.root().join("B.md"), "beta\nmore\n").unwrap();
    let vault = Vault::open(b.root()).unwrap();
    b.fetch().unwrap();
    assert!(
        matches!(b.plan_pull(&vault), Err(GitError::Refused(_))),
        "a dirty tree is refused"
    );
    b.commit_all(None).unwrap();

    let plan = b.plan_pull(&vault).unwrap();
    assert_eq!(plan.kind, PullKind::Merge);
    assert_eq!(plan.incoming.len(), 1, "{:?}", plan.incoming);
    assert_eq!(plan.incoming[0].path, "D.md");
    assert_eq!(plan.conflicts.len(), 1);
    let copy = plan.conflicts[0].copy.clone().expect("a conflict copy");
    assert!(
        copy.starts_with("A (conflicted copy origin-main "),
        "{copy}"
    );

    let out = b.apply_pull(&vault, &plan).unwrap();
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
    let head = out.head.expect("recorded");
    assert_eq!(
        fs::read_to_string(b.root().join("A.md")).unwrap(),
        "alpha\nours\n"
    );
    assert_eq!(
        fs::read_to_string(b.root().join(&copy)).unwrap(),
        "alpha\ntheirs\n"
    );
    assert_eq!(
        fs::read_to_string(b.root().join("D.md")).unwrap(),
        "from one\n"
    );
    let parents = git(b.root(), &["rev-list", "--parents", "-n1", &head]);
    assert_eq!(parents.split(' ').count(), 3, "a merge commit: {parents}");
    assert!(b.status().unwrap().changes.is_empty());
    assert_eq!(vault.conflicts().unwrap()[0].original, "A.md");

    // Pushing the merge lets the other side fast-forward to it.
    b.push().unwrap();
    a.fetch().unwrap();
    let va = Vault::open(a.root()).unwrap();
    let plan = a.plan_pull(&va).unwrap();
    assert_eq!(plan.kind, PullKind::FastForward);
    a.apply_pull(&va, &plan).unwrap();
    assert!(a.root().join(&copy).exists());
}

#[test]
fn log_follows_a_note() {
    let Some((_tmp, a, _b)) = setup() else { return };
    fs::write(a.root().join("A.md"), "v2\n").unwrap();
    a.commit_all(Some("edit A")).unwrap();
    let log = a.log(Some("A.md"), 10).unwrap();
    assert_eq!(
        log.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(),
        ["edit A", "start"]
    );
    let first = a.resolve(&log[1].id[..8]).unwrap();
    assert_eq!(
        a.file_at(&first, "A.md").unwrap().unwrap(),
        b"alpha\nshared\n"
    );
    assert_eq!(a.file_at(&first, "Nope.md").unwrap(), None);
    assert!(a.commit_all(None).unwrap().is_none(), "nothing to commit");
}
