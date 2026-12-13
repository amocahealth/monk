//! Real programs on a real PTY. Unix only (they run `sh`); skipped
//! without it.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::sync::mpsc;
use std::time::{Duration, Instant};

use monk_term::{Key, Palette, Spawn, Terminal};

fn has_sh() -> bool {
    let ok = std::process::Command::new("sh")
        .arg("-c")
        .arg("true")
        .status()
        .is_ok();
    if !ok {
        eprintln!("skipping: no sh");
    }
    ok
}

/// `sh -c script` in a terminal, with a channel that hears each change.
fn sh(script: &str, cols: u16, rows: u16) -> (Terminal, mpsc::Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    let t = Terminal::spawn(
        Spawn {
            program: Some("sh".into()),
            args: vec!["-c".into(), script.into()],
            cwd: Some(std::env::temp_dir()),
            env: vec![("MONK_TEST_VAR".into(), "from-monk".into())],
            cols,
            rows,
        },
        move || {
            let _ = tx.send(());
        },
    )
    .unwrap();
    (t, rx)
}

/// Wait (up to 10 s) until `done` holds for the terminal.
fn wait_for(t: &Terminal, rx: &mpsc::Receiver<()>, done: impl Fn(&Terminal) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done(t) {
        let left = until.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out; screen:\n{}", text(t));
        let _ = rx.recv_timeout(left.min(Duration::from_millis(100)));
    }
}

fn text(t: &Terminal) -> String {
    let s = t.snapshot();
    s.lines
        .iter()
        .map(|r| r.text())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn output_environment_and_exit_code() {
    if !has_sh() {
        return;
    }
    let (t, rx) = sh(
        r#"printf 'hi %s %s\n' "$TERM" "$MONK_TEST_VAR"; exit 3"#,
        40,
        5,
    );
    wait_for(&t, &rx, |t| t.exit().is_some());
    assert!(
        text(&t).contains("hi xterm-256color from-monk"),
        "{}",
        text(&t)
    );
    assert_eq!(t.exit().unwrap().code, Some(3));
    assert!(t.last_output().is_some());
}

#[test]
fn typing_reaches_the_program_and_resizing_tells_it() {
    if !has_sh() {
        return;
    }
    let (t, rx) = sh(
        "read line; echo \"got:$line\"; read go; stty size; read end",
        40,
        5,
    );
    for k in ["o", "k"] {
        assert!(t.key(&Key {
            key: k,
            ..Key::default()
        }));
    }
    assert!(t.key(&Key {
        key: "Enter",
        ..Key::default()
    }));
    wait_for(&t, &rx, |t| text(t).contains("got:ok"));
    t.resize(30, 7, 8, 16);
    assert_eq!(t.size(), (30, 7));
    t.type_text("\n");
    wait_for(&t, &rx, |t| text(t).contains("7 30"));
    assert!(
        !t.key(&Key {
            key: "c",
            meta: true,
            ..Key::default()
        }),
        "Cmd+C is the window's"
    );
    t.shutdown();
}

#[test]
fn colour_queries_are_answered_with_the_palette() {
    if !has_sh() {
        return;
    }
    // Ask for the background (OSC 11) with the terminal raw, and print
    // what came back with its escape bytes made visible.
    let script = r#"stty raw -echo; printf '\033]11;?\033\\'; r=$(dd bs=1 count=24 2>/dev/null | tr -d '\033\\\007'); stty sane; echo "got $r""#;
    let (t, rx) = sh(script, 80, 6);
    t.set_palette(Palette {
        bg: (0x12, 0x34, 0x56),
        ..Palette::default()
    });
    wait_for(&t, &rx, |t| t.exit().is_some());
    assert!(
        text(&t).contains("got ]11;rgb:1212/3434/5656"),
        "{}",
        text(&t)
    );
}

#[test]
fn a_flood_of_output_does_not_hold_up_snapshots() {
    if !has_sh() {
        return;
    }
    // About 20 MB through the PTY. The shell stays a moment after the last
    // line: after the program exits, the emulator reads what is left only
    // once (at most 64 KB), so a flood cut short by the exit can lose its
    // end (docs/terminal.md, "Not there yet").
    let (t, rx) = sh(
        "i=0; while [ $i -lt 40 ]; do yes 0123456789abcdef | head -c 500000; i=$((i+1)); done; echo DONE; sleep 0.3",
        120,
        40,
    );
    let mut slowest = Duration::ZERO;
    let until = Instant::now() + Duration::from_secs(60);
    while t.exit().is_none() {
        assert!(Instant::now() < until, "the flood did not finish");
        let start = Instant::now();
        let snap = t.snapshot();
        slowest = slowest.max(start.elapsed());
        assert_eq!(snap.lines.len(), 40);
        let _ = rx.recv_timeout(Duration::from_millis(16));
    }
    assert!(
        text(&t).contains("DONE"),
        "{}",
        text(&t)
            .lines()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .join(" / ")
    );
    assert!(
        slowest < Duration::from_millis(250),
        "a snapshot took {slowest:?}"
    );
    eprintln!("slowest snapshot during the flood: {slowest:?}");
}
