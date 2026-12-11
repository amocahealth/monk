//! The Vim machine's tests, driven through a real [`Editor`].

use super::*;
use crate::engine::Command;

#[test]
fn visual_selections() {
    let text = "one\ntwo\nthree";
    assert_eq!(selection(text, 5, 1, false), (1, 6));
    assert_eq!(selection(text, 1, 5, true), (0, 7));
    assert_eq!(selection("aé", 1, 1, false), (1, 3));
}

/// Run `keys` (Vim notation: `<Esc>`, `<CR>`) over `text` with the caret
/// at `caret`; returns the text, the caret and the machine.
fn run(text: &str, caret: usize, keys: &str) -> (String, usize, Vim) {
    let mut vim = Vim::new();
    let (t, c) = run_with(&mut vim, text, caret, keys);
    (t, c, vim)
}

fn run_with(vim: &mut Vim, text: &str, caret: usize, keys: &str) -> (String, usize) {
    let mut ed = Editor::new(text);
    ed.set_selections(vec![Selection::caret(caret)], 0);
    let mut rest = keys;
    let mut now = 0;
    while !rest.is_empty() {
        let (key, len) = if let Some(r) = rest.strip_prefix("<Esc>") {
            (Key::Esc, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<CR>") {
            (Key::Enter, rest.len() - r.len())
        } else {
            let c = rest.chars().next().unwrap();
            (Key::Char(c), c.len_utf8())
        };
        rest = &rest[len..];
        now += 10;
        if drive(vim, &mut ed, key, now).unwrap() == Driven::Pass {
            // The editor types the key.
            let cmd = match key {
                Key::Char(c) => Command::Insert(c.to_string()),
                Key::Enter => Command::Insert("\n".into()),
                Key::Backspace => Command::Backspace,
                Key::Esc => continue,
            };
            let _ = ed.run(cmd, now);
        }
    }
    (ed.text(), ed.selections().primary().head)
}

const T: &str = "one two three\nfour five\n\nsix\n";

#[test]
fn motions() {
    let at = |keys: &str| run(T, 0, keys).1;
    assert_eq!(at("w"), 4);
    assert_eq!(at("2w"), 8);
    assert_eq!(at("e"), 2);
    assert_eq!(at("$"), 12);
    assert_eq!(at("$0"), 0);
    assert_eq!(at("j"), 14);
    assert_eq!(at("wwj"), 22, "the column is kept, clamped to the line");
    assert_eq!(at("G"), 25, "the last line");
    assert_eq!(at("2G"), 14);
    assert_eq!(run(T, 25, "1G").1, 0);
    assert_eq!(at("Ggg"), 0);
    assert_eq!(at("lll"), 3);
    assert_eq!(at("100l"), 12, "never past the line");
    assert_eq!(at("wb"), 0);
    assert_eq!(run(T, 8, "b").1, 4);
    assert_eq!(at("3w"), 14, "words go on over lines");
    // Unicode stays on char boundaries.
    assert_eq!(run("héllo wörld", 0, "ll").1, 3);
    assert_eq!(run("héllo wörld", 0, "e").1, 5);
}

#[test]
fn operators_and_registers() {
    let (t, c, _) = run(T, 0, "dw");
    assert_eq!((t.as_str(), c), ("two three\nfour five\n\nsix\n", 0));
    assert_eq!(run(T, 0, "de").0, " two three\nfour five\n\nsix\n");
    assert_eq!(run(T, 4, "d$").0, "one \nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "dd").0, "four five\n\nsix\n");
    assert_eq!(run(T, 0, "2dd").0, "\nsix\n");
    assert_eq!(run(T, 0, "dj").0, "\nsix\n");
    assert_eq!(run(T, 0, "3x").0, " two three\nfour five\n\nsix\n");
    assert_eq!(run(T, 3, "X").0, "on two three\nfour five\n\nsix\n");
    // Yank and put, by characters and by lines.
    assert_eq!(run(T, 0, "ywP").0, "one one two three\nfour five\n\nsix\n");
    assert_eq!(
        run(T, 0, "yyjp").0,
        "one two three\nfour five\none two three\n\nsix\n"
    );
    assert_eq!(run(T, 0, "ddp").0, "four five\none two three\n\nsix\n");
    assert_eq!(run(T, 0, "xp").0, "noe two three\nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "rX").0, "Xne two three\nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "J").0, "one two three four five\n\nsix\n");
    // The last line takes the line break before it.
    assert_eq!(run("a\nb", 2, "dd").0, "a");
}

#[test]
fn insert_and_change() {
    let (t, c, v) = run(T, 0, "cwONE<Esc>");
    assert_eq!(t, "ONE two three\nfour five\n\nsix\n");
    assert_eq!((c, v.mode), (2, Mode::Normal));
    assert_eq!(
        run(T, 0, "Aend<Esc>").0,
        "one two threeend\nfour five\n\nsix\n"
    );
    assert_eq!(run(T, 4, "Ix<Esc>").0, "xone two three\nfour five\n\nsix\n");
    assert_eq!(
        run(T, 0, "onew<Esc>").0,
        "one two three\nnew\nfour five\n\nsix\n"
    );
    assert_eq!(
        run(T, 14, "Onew<Esc>").0,
        "one two three\nnew\nfour five\n\nsix\n"
    );
    assert_eq!(run(T, 0, "ccall<Esc>").0, "all\nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "c$x<Esc>").0, "x\nfour five\n\nsix\n");
    // In Insert mode every key but Esc belongs to the field.
    let mut vim = Vim::new();
    vim.key(T, 0, Key::Char('i'));
    assert_eq!(vim.key(T, 0, Key::Char('d')), Step::Pass);
    assert_eq!(vim.key(T, 0, Key::Enter), Step::Pass);
}

#[test]
fn visual_mode() {
    assert_eq!(run(T, 0, "vld").0, "e two three\nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "vey$p").0, "one two threeone\nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "Vjd").0, "\nsix\n");
    assert_eq!(run(T, 0, "vecX<Esc>").0, "X two three\nfour five\n\nsix\n");
    let (_, _, v) = run(T, 0, "vv");
    assert_eq!(v.mode, Mode::Normal);
}

#[test]
fn undo_and_repeat() {
    assert_eq!(run(T, 0, "dwu").0, T);
    assert_eq!(run(T, 0, "dwdwuu").0, T);
    assert_eq!(
        run(T, 0, "cwX<Esc>u").0,
        T,
        "a change and what it typed: one undo"
    );
    assert_eq!(run(T, 0, "dw.").0, "three\nfour five\n\nsix\n");
    assert_eq!(run(T, 0, "dw2.").0, "\nfour five\n\nsix\n");
    assert_eq!(
        run(T, 0, "cwX<Esc>w.").0,
        "X X three\nfour five\n\nsix\n",
        "the typed text is repeated"
    );
    assert_eq!(
        run(T, 0, "dw.u").0,
        "two three\nfour five\n\nsix\n",
        ". is one undo step"
    );
    assert_eq!(run(T, 0, "u").0, T, "nothing to undo");
    assert_eq!(run(T, 0, ".").0, T, "nothing to repeat");
}

#[test]
fn unknown_keys_and_esc_do_nothing() {
    let (t, c, v) = run(T, 4, "zqd<Esc>");
    assert_eq!((t.as_str(), c, v.mode), (T, 4, Mode::Normal));
    assert_eq!(run("", 0, "ddxpwbeJ$G").0, "");
}

#[test]
fn graphemes_move_as_one() {
    let text = "e\u{301}x 👍🏽!";
    assert_eq!(run(text, 0, "l").1, 3, "a letter with its accent");
    assert_eq!(run(text, 5, "l").1, 13, "an emoji with its skin tone");
    assert_eq!(run(text, 0, "x").0, "x 👍🏽!");
}

#[test]
fn drive_shows_visual_selections_and_undoes_in_the_editor() {
    let mut vim = Vim::new();
    let mut ed = Editor::new(T);
    for c in "vee".chars() {
        assert!(matches!(
            drive(&mut vim, &mut ed, Key::Char(c), 0),
            Ok(Driven::Done(_))
        ));
    }
    let s = ed.selections().primary();
    assert_eq!((s.anchor, s.head), (0, 6), "the head on Vim's caret");
    let Ok(Driven::Done(edits)) = drive(&mut vim, &mut ed, Key::Char('d'), 1) else {
        panic!("d is Vim's");
    };
    assert_eq!(crate::engine::apply_edits(T, &edits), ed.text());
    assert_eq!(ed.text(), " three\nfour five\n\nsix\n");
    let Ok(Driven::Done(edits)) = drive(&mut vim, &mut ed, Key::Char('u'), 2) else {
        panic!("u is Vim's");
    };
    assert!(!edits.is_empty());
    assert_eq!(ed.text(), T);
}
