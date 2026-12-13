//! `Gh` against a fake `gh` (a shell script) that records its arguments
//! and answers from fixtures: no network, no real sign-in.
#![cfg(unix)]
// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use monk_github::{Binding, Bindings, Gh, GhError, Source, env_for_folder};

const STATUS: &str = r#"{"hosts":{"github.com":[
 {"active":true,"gitProtocol":"https","host":"github.com","login":"me","scopes":"repo","state":"success","tokenSource":"keyring"},
 {"active":false,"gitProtocol":"https","host":"github.com","login":"work-me","scopes":"repo","state":"success","tokenSource":"keyring"}]}}"#;

/// A fake gh in `dir` that appends each call's arguments to `dir/calls`.
fn fake_gh(dir: &Path) -> PathBuf {
    fs::write(dir.join("status.json"), STATUS).unwrap();
    let script = format!(
        r#"#!/bin/sh
echo "$*" >> '{d}/calls'
case "$1 $2" in
  "--version ") echo "gh version 9.9.9 (fake)"; echo "https://example.invalid";;
  "auth status") cat '{d}/status.json';;
  "auth token")
    # --hostname H --user L
    echo "tok-for-$6";;
  "auth switch") exit 0;;
  "repo list") echo '[{{"nameWithOwner":"me/notes","description":null,"isPrivate":true,"updatedAt":"2026-12-01T00:00:00Z","url":"https://github.com/me/notes"}}]';;
  "repo create") echo "https://github.com/me/$3";;
  "pr list") echo '[{{"number":7,"title":"Fix","author":{{"login":"ada"}},"state":"OPEN","labels":[],"updatedAt":"2026-12-02T00:00:00Z","url":"u","isDraft":true,"statusCheckRollup":[{{"status":"COMPLETED","conclusion":"FAILURE"}}]}}]';;
  "issue list") echo '[{{"number":3,"title":"Bug","author":{{"login":"bob"}},"state":"OPEN","labels":[{{"name":"bug"}}],"updatedAt":"x","url":"u"}}]';;
  "issue view") echo '{{"number":3,"title":"Bug","body":"b","author":{{"login":"bob"}},"state":"OPEN","labels":[],"createdAt":"2026-12-01T00:00:00Z","url":"u","comments":[{{"author":{{"login":"me"}},"body":"ok","createdAt":"2026-12-02T00:00:00Z"}}]}}';;
  "pr checkout") pwd > '{d}/checkout'; echo "$GIT_CONFIG_COUNT" >> '{d}/checkout';;
  # Answers for whichever account's token it was given.
  "api user") printf '{{"login":"%s","id":7,"name":""}}' "${{GH_TOKEN#tok-for-}}";;
  *) echo "unknown: $*" >&2; exit 1;;
esac
"#,
        d = dir.display()
    );
    let bin = dir.join("gh");
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

fn calls(dir: &Path) -> String {
    fs::read_to_string(dir.join("calls")).unwrap_or_default()
}

#[test]
fn accounts_tokens_and_switching_go_through_gh() {
    let dir = tempfile::tempdir().unwrap();
    let gh = Gh::new(fake_gh(dir.path()));
    assert_eq!(gh.version().unwrap(), "gh version 9.9.9 (fake)");
    let accounts = gh.accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    let work = accounts.iter().find(|a| a.login == "work-me").unwrap();
    assert_eq!(gh.token(work).unwrap().expose(), "tok-for-work-me");
    gh.switch(work).unwrap();
    let env = monk_github::AccountEnv::new(work, gh.token(work).unwrap());
    let user = gh.api_user(&env).unwrap();
    assert_eq!(user.login, "work-me");
    assert_eq!(
        user.commit_identity("github.com"),
        (
            "work-me".to_owned(),
            "7+work-me@users.noreply.github.com".to_owned()
        )
    );
    let log = calls(dir.path());
    assert!(log.contains("auth status --json hosts"), "{log}");
    assert!(
        log.contains("auth token --hostname github.com --user work-me"),
        "{log}"
    );
    assert!(
        log.contains("auth switch --hostname github.com --user work-me"),
        "{log}"
    );
    // Monk never asks gh to print tokens in its status.
    assert!(!log.contains("--show-token"), "{log}");
}

#[test]
fn a_folder_uses_its_binding_else_the_active_account() {
    let dir = tempfile::tempdir().unwrap();
    let gh = Gh::new(fake_gh(dir.path()));
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    let bindings = Bindings::new(dir.path().join("data/github.toml"));

    let (choice, env) = env_for_folder(&gh, &bindings, &vault, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        (choice.account.login.as_str(), choice.source),
        ("me", Source::Active)
    );
    assert!(env.vars().contains(&("GH_TOKEN", "tok-for-me")));

    let binding = Binding {
        host: "github.com".into(),
        login: "work-me".into(),
    };
    bindings.set(&vault, Some(binding)).unwrap();
    let remote = Some("git@github.com:acme/notes.git");
    let (choice, env) = env_for_folder(&gh, &bindings, &vault, remote)
        .unwrap()
        .unwrap();
    assert_eq!(choice.account.login, "work-me");
    assert!(matches!(choice.source, Source::Bound(_)));
    assert!(env.vars().contains(&("MONK_GIT_TOKEN", "tok-for-work-me")));

    // Another host with no binding and no account: nothing to use.
    bindings.set(&vault, None).unwrap();
    let none = env_for_folder(&gh, &bindings, &vault, Some("https://gitlab.com/a/b")).unwrap();
    assert!(none.is_none());

    // The token was never an argument of any call.
    assert!(!calls(dir.path()).contains("tok-for"));
}

#[test]
fn a_missing_gh_is_named_and_harmless_unless_a_folder_is_bound() {
    let dir = tempfile::tempdir().unwrap();
    let gh = Gh::new(dir.path().join("no-such-gh"));
    let e = gh.accounts().unwrap_err();
    assert!(matches!(e, GhError::NotInstalled { .. }));
    assert!(e.to_string().contains("cli.github.com"), "{e}");

    let bindings = Bindings::new(dir.path().join("github.toml"));
    assert!(
        env_for_folder(&gh, &bindings, dir.path(), None)
            .unwrap()
            .is_none()
    );
    let binding = Binding {
        host: "github.com".into(),
        login: "me".into(),
    };
    bindings.set(dir.path(), Some(binding)).unwrap();
    assert!(env_for_folder(&gh, &bindings, dir.path(), None).is_err());
}

#[test]
fn repositories_pull_requests_and_issues_go_through_gh_as_the_account() {
    use monk_github::{Checks, Kind};
    let dir = tempfile::tempdir().unwrap();
    let gh =
        Gh::new(fake_gh(dir.path())).with_env([("GIT_CONFIG_COUNT".to_owned(), "2".to_owned())]);
    let me = gh.accounts().unwrap().remove(0);
    let env = monk_github::AccountEnv::new(&me, gh.token(&me).unwrap());
    let repos = gh.repos(&env, None, 50).unwrap();
    assert_eq!(repos[0].name_with_owner, "me/notes");
    assert!(repos[0].is_private);
    let prs = gh.items(&env, "me/notes", Kind::Pr, 30).unwrap();
    assert_eq!(prs[0].number, 7);
    assert!(prs[0].is_draft);
    assert_eq!(prs[0].checks, Some(Checks::Failing));
    let issues = gh.items(&env, "me/notes", Kind::Issue, 30).unwrap();
    assert_eq!(issues[0].labels[0].name, "bug");
    assert_eq!(issues[0].checks, None);
    let thread = gh.thread(&env, "me/notes", Kind::Issue, 3).unwrap();
    assert_eq!(thread.comments[0].body, "ok");
    let url = gh.create_repo(&env, "fresh", true, dir.path()).unwrap();
    assert_eq!(url, "https://github.com/me/fresh");
    let work = tempfile::tempdir().unwrap();
    gh.checkout_pr(&env, work.path(), 7).unwrap();
    let checkout = fs::read_to_string(dir.path().join("checkout")).unwrap();
    assert!(
        checkout.starts_with(&*work.path().canonicalize().unwrap().to_string_lossy()),
        "{checkout}"
    );
    assert!(
        checkout.ends_with("2\n"),
        "gh's git gets the helper: {checkout}"
    );
    // Names that are not repositories never reach gh.
    assert!(gh.items(&env, "me/notes; rm", Kind::Pr, 1).is_err());
    assert!(gh.items(&env, "--repo=x/y", Kind::Pr, 1).is_err());
    assert!(gh.create_repo(&env, "-x", true, dir.path()).is_err());
    let log = calls(dir.path());
    assert!(log.contains("pr list --repo me/notes --json number,title,author,state,labels,updatedAt,url,isDraft,statusCheckRollup --limit 30"), "{log}");
    assert!(
        log.contains("repo create fresh --private --source"),
        "{log}"
    );
    assert!(!log.contains("--push"), "Monk pushes, not gh: {log}");
    assert!(
        !log.contains("tok-for"),
        "tokens are never arguments: {log}"
    );
}

#[test]
fn checks_sum_up_a_rollup() {
    use monk_github::{Checks, checks_of};
    use serde_json::json;
    assert_eq!(checks_of(&[]), None);
    let pass = json!({"status": "COMPLETED", "conclusion": "SUCCESS"});
    let skip = json!({"status": "COMPLETED", "conclusion": "SKIPPED"});
    let running = json!({"status": "IN_PROGRESS", "conclusion": ""});
    let status_ok = json!({"state": "SUCCESS"});
    let status_bad = json!({"state": "ERROR"});
    assert_eq!(
        checks_of(&[pass.clone(), skip, status_ok]),
        Some(Checks::Passing)
    );
    assert_eq!(
        checks_of(&[pass.clone(), running.clone()]),
        Some(Checks::Pending)
    );
    assert_eq!(checks_of(&[running, status_bad]), Some(Checks::Failing));
}
