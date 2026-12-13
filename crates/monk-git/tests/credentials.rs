//! Signing in with a token from the environment (docs/adr/0036), against
//! the real `git`: the helper answers for its host only, the token is never
//! an argument, and a `Git` with an account still works with a local remote.

#![allow(clippy::unwrap_used)]

use std::ffi::OsString;
use std::io::Write;
use std::process::{Command, Stdio};

use monk_git::{Git, TOKEN_HOST_VAR, TOKEN_VAR, credential_args, credential_env};

fn has_git() -> bool {
    let ok = Command::new("git").arg("--version").output().is_ok();
    if !ok {
        eprintln!("skipping: git is not installed");
    }
    ok
}

fn env(host: &str, token: &str) -> Vec<(OsString, OsString)> {
    vec![
        (TOKEN_HOST_VAR.into(), host.into()),
        (TOKEN_VAR.into(), token.into()),
    ]
}

/// What `git credential fill` answers for `host`, with Monk's `-c` options
/// (or, `as_env`, the same as environment variables) and environment, and
/// every other helper of the user's config ignored.
fn fill_with(env: &[(OsString, OsString)], host: &str, as_env: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::new("git");
    if as_env {
        cmd.envs(credential_env(env));
    } else {
        cmd.args(credential_args(env));
    }
    let mut child = cmd
        .args(["credential", "fill"])
        .envs(env.iter().map(|(k, v)| (k, v)))
        // No user or system config, and never a prompt.
        .env("GIT_CONFIG_GLOBAL", dir.path().join("none"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    write!(
        child.stdin.take().unwrap(),
        "protocol=https\nhost={host}\n\n"
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn fill(env: &[(OsString, OsString)], host: &str) -> String {
    fill_with(env, host, false)
}

#[test]
fn the_helper_works_from_the_environment_for_other_programs() {
    if !has_git() {
        return;
    }
    let e = env("github.com", "tok-456");
    let vars = credential_env(&e);
    assert!(vars.iter().all(|(_, v)| !v.contains("tok-456")), "{vars:?}");
    assert_eq!(vars[0], ("GIT_CONFIG_COUNT".into(), "2".into()));
    let answer = fill_with(&e, "github.com", true);
    assert!(answer.contains("password=tok-456"), "{answer}");
    assert!(!fill_with(&e, "gitlab.com", true).contains("tok-456"));
    assert!(credential_env(&[]).is_empty());
}

#[test]
fn the_helper_gives_the_token_for_its_host_only() {
    if !has_git() {
        return;
    }
    let e = env("github.com", "tok-123");
    let args = credential_args(&e).join(" ");
    assert!(
        !args.contains("tok-123"),
        "the token is not an argument: {args}"
    );
    let answer = fill(&e, "github.com");
    assert!(answer.contains("username=x-access-token"), "{answer}");
    assert!(answer.contains("password=tok-123"), "{answer}");
    // Another host gets nothing from it.
    assert!(!fill(&e, "gitlab.com").contains("tok-123"));
    // No host, no helper; a host with odd characters is refused.
    assert!(credential_args(&[]).is_empty());
    assert!(credential_args(&env("x.com; rm -rf /", "t")).is_empty());
}

#[test]
fn a_git_with_an_account_still_pushes_to_a_local_remote() {
    if !has_git() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let run = |dir: &std::path::Path, args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    run(
        tmp.path(),
        &["init", "--quiet", "--bare", "-b", "main", "remote.git"],
    );
    run(tmp.path(), &["clone", "--quiet", "remote.git", "vault"]);
    let vault = tmp.path().join("vault");
    run(&vault, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    std::fs::write(vault.join("A.md"), "a\n").unwrap();
    let git = Git::new(&vault, "git").with_env(env("github.com", "tok-unused"));
    git.commit_all(Some("start")).unwrap().unwrap();
    run(&vault, &["push", "--quiet", "-u", "origin", "main"]);
    std::fs::write(vault.join("A.md"), "b\n").unwrap();
    git.commit_all(None).unwrap().unwrap();
    git.push().unwrap();
    assert!(git.remote_url().unwrap().ends_with("remote.git"));
    // A clone into a new folder, and never into one that exists.
    let parent = Git::new(tmp.path(), "git").with_env(env("github.com", "tok-unused"));
    let url = tmp.path().join("remote.git");
    parent
        .clone_into(url.to_str().unwrap(), &tmp.path().join("copy"))
        .unwrap();
    assert!(tmp.path().join("copy/A.md").exists());
    assert!(parent.clone_into(url.to_str().unwrap(), &vault).is_err());
    assert!(!format!("{git:?}").contains("tok-unused"));
}
