use proptest::prelude::*;

use super::display::{self, Cache, CaretStyle, Mark, Options};
use super::*;

/// An editor over `text` where `|` marks carets and `[`..`]` selections
/// (anchor first).
fn ed(marked: &str) -> Editor {
    let (text, sels) = parse(marked);
    let mut e = Editor::new(&text);
    e.set_selections(sels, 0);
    e
}

fn parse(marked: &str) -> (String, Vec<Selection>) {
    let mut text = String::new();
    let mut sels = Vec::new();
    let mut open = None;
    for c in marked.chars() {
        match c {
            '|' => sels.push(Selection::caret(text.len())),
            '[' => open = Some(text.len()),
            ']' => sels.push(Selection::new(open.take().unwrap(), text.len())),
            c => text.push(c),
        }
    }
    (text, sels)
}

/// The text with the cursors marked as in [`ed`].
fn show(e: &Editor) -> String {
    let text = e.text();
    let mut marks: Vec<(usize, char)> = Vec::new();
    for s in e.selections().all() {
        if s.is_empty() {
            marks.push((s.head, '|'));
        } else {
            marks.push((s.from(), '['));
            marks.push((s.to(), ']'));
        }
    }
    marks.sort_by_key(|(at, c)| (*at, *c != ']'));
    let mut out = String::new();
    let mut at = 0;
    for (p, c) in marks {
        out.push_str(&text[at..p]);
        out.push(c);
        at = p;
    }
    out.push_str(&text[at..]);
    out
}

fn run(marked: &str, cmds: &[Command]) -> String {
    let mut e = ed(marked);
    for c in cmds {
        e.run(c.clone(), 0);
    }
    show(&e)
}

fn ins(t: &str) -> Command {
    Command::Insert(t.into())
}

#[test]
fn typing_at_several_cursors() {
    assert_eq!(run("a|b\nc|d", &[ins("X")]), "aX|b\ncX|d");
    assert_eq!(run("[ab] [cd]", &[ins("-")]), "-| -|");
    assert_eq!(run("|a\n|b", &[ins("1\n2")]), "1|a\n2|b", "one line each");
    assert_eq!(run("|a", &[ins("1\n2")]), "1\n2|a");
}

#[test]
fn deleting() {
    assert_eq!(run("ab|c", &[Command::Backspace]), "a|c");
    assert_eq!(run("|a|b|c", &[Command::Backspace]), "|c");
    assert_eq!(run("a|bc", &[Command::Delete]), "a|c");
    assert_eq!(run("one two|", &[Command::DeleteWordBack]), "one |");
    assert_eq!(run("|one two", &[Command::DeleteWordForward]), "| two");
    assert_eq!(run("a\nb|\nc", &[Command::DeleteLine]), "a\n|c");
    assert_eq!(run("a\nb|", &[Command::DeleteLine]), "a|");
    assert_eq!(run("👍🏽|", &[Command::Backspace]), "|", "a whole grapheme");
}

#[test]
fn enter_continues_lists_and_quotes() {
    let nl = [Command::Newline];
    assert_eq!(run("- one|", &nl), "- one\n- |");
    assert_eq!(run("  * one|", &nl), "  * one\n  * |");
    assert_eq!(run("9. one|", &nl), "9. one\n10. |");
    // (Brackets mark selections here, so a task list is built by hand.)
    let mut e = Editor::new("- [x] done");
    e.set_selections(vec![Selection::caret(10)], 0);
    e.run(Command::Newline, 0);
    assert_eq!(e.text(), "- [x] done\n- [ ] ");
    assert_eq!(run("> quote|", &nl), "> quote\n> |");
    assert_eq!(run("    code|", &nl), "    code\n    |");
    assert_eq!(
        run("- one\n- |", &nl),
        "- one\n|",
        "an empty item ends the list"
    );
    assert_eq!(run("plain|", &nl), "plain\n|");
}

#[test]
fn tab_indents_lists_and_selections_and_shift_tab_outdents() {
    assert_eq!(run("- a|", &[Command::Tab]), "\t- a|");
    assert_eq!(run("x|", &[Command::Tab]), "x\t|");
    assert_eq!(run("[a\nb]", &[Command::Tab]), "\t[a\n\tb]");
    assert_eq!(run("\t- a|", &[Command::Outdent]), "- a|");
    assert_eq!(run("      x|", &[Command::Outdent]), "  x|");
}

#[test]
fn moving_and_duplicating_lines() {
    assert_eq!(
        run("a\nb|\nc", &[Command::MoveLines { up: true }]),
        "b|\na\nc"
    );
    assert_eq!(
        run("a|\nb\nc", &[Command::MoveLines { up: false }]),
        "b\na|\nc"
    );
    assert_eq!(
        run("a|\nb", &[Command::MoveLines { up: true }]),
        "a|\nb",
        "already first"
    );
    assert_eq!(
        run("a\r\nb|", &[Command::MoveLines { up: true }]),
        "b|\r\na",
        "CRLF kept"
    );
    assert_eq!(run("a|b\nc", &[Command::DuplicateLines]), "ab\na|b\nc");
}

#[test]
fn adding_cursors() {
    assert_eq!(
        run("abc\nab|c\nabc", &[Command::AddCursor { above: true }]),
        "ab|c\nab|c\nabc"
    );
    assert_eq!(
        run(
            "ab|c\nx\nabc",
            &[
                Command::AddCursor { above: false },
                Command::AddCursor { above: false }
            ]
        ),
        "ab|c\nx|\nab|c",
        "the goal column survives a short line"
    );
    assert_eq!(
        run(
            "a|b",
            &[Command::Click {
                at: 0,
                how: Click::Add,
                count: 1
            }]
        ),
        "|a|b"
    );
    assert_eq!(
        run(
            "|a|b",
            &[Command::Click {
                at: 0,
                how: Click::Add,
                count: 1
            }]
        ),
        "a|b",
        "alt-click on a cursor removes it"
    );
}

#[test]
fn select_next_and_all_matches() {
    let next = Command::SelectNext;
    assert_eq!(
        run("foo| bar foo foo", std::slice::from_ref(&next)),
        "[foo] bar foo foo"
    );
    assert_eq!(
        run("foo| bar foo foo", &[next.clone(), next.clone()]),
        "[foo] bar [foo] foo"
    );
    assert_eq!(
        run(
            "foo| foo foo",
            &[next.clone(), next.clone(), next.clone(), next.clone()]
        ),
        "[foo] [foo] [foo]",
        "wraps, and stops when all are taken"
    );
    assert_eq!(
        run("a fo|o b foo", &[Command::SelectAllMatches]),
        "a [foo] b [foo]"
    );
    assert_eq!(run("[ab\ncd]", &[Command::SplitIntoLines]), "[ab]\n[cd]");
}

#[test]
fn clicks_select_words_and_lines() {
    let click = |count| Command::Click {
        at: 5,
        how: Click::Set,
        count,
    };
    assert_eq!(run("|one two\nx", &[click(1)]), "one t|wo\nx");
    assert_eq!(run("|one two\nx", &[click(2)]), "one [two]\nx");
    assert_eq!(run("|one two\nx", &[click(3)]), "[one two\n]x");
    assert_eq!(
        run(
            "o|ne two",
            &[Command::Click {
                at: 5,
                how: Click::Extend,
                count: 1
            }]
        ),
        "o[ne t]wo"
    );
    assert_eq!(run("o|ne", &[Command::Drag { at: 3 }]), "o[ne]");
    assert_eq!(run("[a] [b]", &[Command::Collapse]), "[a] b");
    assert_eq!(run("[ab]", &[Command::Collapse]), "ab|");
}

#[test]
fn undo_groups_typing_and_restores_cursors() {
    let mut e = ed("x|");
    for (t, c) in [(0, "a"), (10, "b"), (20, "c")] {
        e.run(ins(c), t);
    }
    e.run(Command::Backspace, 30);
    assert_eq!(show(&e), "xab|");
    e.undo();
    assert_eq!(show(&e), "xabc|", "deleting is its own step");
    e.undo();
    assert_eq!(show(&e), "x|", "typing in a row is one step");
    e.redo();
    assert_eq!(show(&e), "xabc|");
    // A pause, or a cursor move, starts a new step.
    let mut e = ed("|");
    e.run(ins("a"), 0);
    e.run(ins("b"), 5_000);
    e.undo();
    assert_eq!(show(&e), "a|");
    let mut e = ed("|");
    e.run(ins("a"), 0);
    e.run(
        Command::Move {
            motion: Motion::Left,
            extend: false,
        },
        1,
    );
    e.run(ins("b"), 2);
    e.undo();
    assert_eq!(show(&e), "|a");
}

#[test]
fn explicit_groups_are_one_step() {
    let mut e = ed("|");
    e.begin_group();
    e.run(ins("a"), 0);
    e.run(Command::Newline, 0);
    e.run(ins("b"), 9_000);
    e.end_group();
    e.undo();
    assert_eq!(show(&e), "|");
}

#[test]
fn outside_changes_move_cursors_and_undo() {
    let mut e = ed("ab|c");
    e.apply_external(Change::new(0, 0, "---\n---\n"), 0);
    assert_eq!(show(&e), "---\n---\nab|c");
    e.reload("ab\n", 0);
    assert_eq!(e.text(), "ab\n");
    e.undo();
    assert_eq!(e.text(), "---\n---\nabc");
}

#[test]
fn edits_report_what_they_changed() {
    let mut e = ed("a|b\nc|d");
    let before = e.text();
    let edits = e.run(ins("X"), 0);
    assert_eq!(apply_edits(&before, &edits), e.text());
    let undo = e.undo();
    assert_eq!(apply_edits("aXb\ncXd", &undo), before);
}

#[test]
fn display_marks_carets_selections_and_markdown() {
    let mut e = ed("# T|i\n\n[para] *em*\n");
    let mut cache = Cache::default();
    let (chunks, layout) = display::chunks(&e, &Options::default(), &mut cache);
    assert_eq!(display::line_texts(&chunks), ["# Ti", "", "para *em*", ""]);
    let segs: Vec<&display::Seg> = chunks
        .iter()
        .flat_map(|c| c.lines.iter())
        .flat_map(|l| &l.segs)
        .collect();
    assert!(segs.iter().any(|s| s.mark == Mark::Caret { primary: true }));
    assert!(segs.iter().any(|s| s.text == "para" && s.selected));
    assert!(
        segs.iter()
            .any(|s| s.text == "em" && s.class == Some(crate::highlight::Class::Emphasis))
    );
    // Positions the page reports come back as offsets.
    let first = chunks[0].id;
    assert_eq!(layout.offset(e.buffer(), first, 0, 2, 1), Some(3));
    // Typing in the heading leaves the paragraph's chunk as it was.
    let para_before = chunks
        .iter()
        .find(|c| {
            c.lines
                .iter()
                .any(|l| l.segs.iter().any(|s| s.text == "para"))
        })
        .unwrap()
        .clone();
    e.set_selections(vec![Selection::caret(3)], 0);
    e.run(ins("x"), 0);
    let (after, _) = display::chunks(&e, &Options::default(), &mut cache);
    let para_after = after
        .iter()
        .find(|c| c.id == para_before.id)
        .expect("same id");
    assert!(std::sync::Arc::ptr_eq(
        &para_after.lines,
        &cache_lines(&mut cache, para_after.id)
    ));
}

/// A chunk without a cursor is the cached plain lines themselves.
fn cache_lines(cache: &mut Cache, id: u64) -> std::sync::Arc<Vec<display::Line>> {
    display::cached(cache, id).expect("cached")
}

#[test]
fn block_carets_and_preedit() {
    let e = ed("a|bc");
    let mut cache = Cache::default();
    let opts = Options {
        caret: CaretStyle::Block,
        preedit: Some("你"),
    };
    let (chunks, _) = display::chunks(&e, &opts, &mut cache);
    let segs = &chunks[0].lines[0].segs;
    assert!(segs.iter().any(|s| s.text == "b" && s.block), "{segs:?}");
    assert!(
        segs.iter()
            .any(|s| s.text == "你" && s.mark == Mark::Preedit)
    );
    assert_eq!(display::line_texts(&chunks), ["abc"], "preedit is not text");
}

// ------------------------------------------------------------ properties

#[derive(Debug, Clone)]
enum Op {
    Cmd(Command),
    Undo,
    Redo,
}

fn op() -> impl Strategy<Value = Op> {
    let motion = prop_oneof![
        Just(Motion::Left),
        Just(Motion::Right),
        Just(Motion::Up),
        Just(Motion::Down),
        Just(Motion::WordLeft),
        Just(Motion::WordRight),
        Just(Motion::LineStart),
        Just(Motion::LineEnd),
    ];
    prop_oneof![
        4 => "[a-c é\n#*\\-`]{1,3}".prop_map(|t| Op::Cmd(Command::Insert(t))),
        1 => Just(Op::Cmd(Command::Newline)),
        2 => Just(Op::Cmd(Command::Backspace)),
        1 => Just(Op::Cmd(Command::Delete)),
        1 => Just(Op::Cmd(Command::DeleteWordBack)),
        1 => Just(Op::Cmd(Command::Tab)),
        1 => Just(Op::Cmd(Command::Outdent)),
        1 => Just(Op::Cmd(Command::MoveLines { up: true })),
        1 => Just(Op::Cmd(Command::MoveLines { up: false })),
        1 => Just(Op::Cmd(Command::DuplicateLines)),
        1 => Just(Op::Cmd(Command::DeleteLine)),
        1 => any::<bool>().prop_map(|above| Op::Cmd(Command::AddCursor { above })),
        1 => Just(Op::Cmd(Command::SelectNext)),
        3 => (motion, any::<bool>()).prop_map(|(motion, extend)| Op::Cmd(Command::Move { motion, extend })),
        1 => (0usize..40, any::<bool>()).prop_map(|(at, add)| Op::Cmd(Command::Click {
            at,
            how: if add { Click::Add } else { Click::Set },
            count: 1,
        })),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

fn check_selections(e: &Editor) -> Result<(), TestCaseError> {
    let text = e.text();
    let all = e.selections().all();
    prop_assert!(!all.is_empty());
    for s in all {
        prop_assert!(text.is_char_boundary(s.anchor) && text.is_char_boundary(s.head));
        prop_assert!(s.to() <= text.len());
    }
    for w in all.windows(2) {
        prop_assert!(w[0].to() <= w[1].from(), "sorted and apart: {:?}", all);
        prop_assert!(w[0].to() < w[1].from() || !(w[0].is_empty() || w[1].is_empty()));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// The app's copy (a `String` changed by the reported edits) always
    /// equals the editor's text; cursors stay valid; the syntax tree after
    /// incremental parses equals a fresh parse; display rebuilds the text.
    #[test]
    fn edits_cursors_syntax_and_display_stay_consistent(
        start in "[a-c \n-]{0,20}",
        ops in proptest::collection::vec(op(), 1..40),
    ) {
        let mut e = Editor::new(&start);
        let mut copy = start.clone();
        let mut cache = Cache::default();
        for (i, op) in ops.into_iter().enumerate() {
            let edits = match op {
                Op::Cmd(c) => e.run(c, i as u64 * 10),
                Op::Undo => e.undo(),
                Op::Redo => e.redo(),
            };
            copy = apply_edits(&copy, &edits);
            prop_assert_eq!(&copy, &e.text());
            check_selections(&e)?;
        }
        prop_assert_eq!(e.syntax().sexp(), Syntax::new(e.buffer()).sexp());
        let (chunks, _) = display::chunks(&e, &Options::default(), &mut cache);
        let text = e.text();
        let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
        prop_assert_eq!(display::line_texts(&chunks), lines);
    }

    /// Undoing everything gets the starting text back, and redoing it
    /// all gets the end text back.
    #[test]
    fn undo_all_then_redo_all(
        start in "[a-c \n]{0,12}",
        cmds in proptest::collection::vec(op(), 1..25),
    ) {
        let mut e = Editor::new(&start);
        let mut end_sels = None;
        for (i, op) in cmds.into_iter().enumerate() {
            if let Op::Cmd(c) = op {
                // A long pause: one undo step each.
                if !e.run(c, i as u64 * 10_000).is_empty() {
                    end_sels = Some(e.selections().clone());
                }
            }
        }
        let end = e.text();
        while e.can_undo() {
            e.undo();
        }
        prop_assert_eq!(e.text(), start);
        while e.can_redo() {
            e.redo();
        }
        prop_assert_eq!(e.text(), end);
        // Where the last edit left the cursors (later moves are not edits).
        if let Some(sels) = end_sels {
            prop_assert_eq!(e.selections(), &sels);
        }
    }
}

/// A 1 MB, 20,000-line note: opening it and a keystroke (edit, parse,
/// lines to draw) must stay fast. `cargo test --release -p monk-editor
/// -- --ignored large_note`.
#[test]
#[ignore = "timing: run in release"]
fn large_note_speed() {
    use std::time::Instant;
    let mut text = String::new();
    let mut i = 0;
    while text.len() < 1_000_000 {
        text.push_str(&match i % 6 {
            0 => format!("## Section {i}\n"),
            1 => format!("Some **bold** text with a [[Link {i}]] and #tag{i} and `code` here, then more words to fill the line.\n"),
            2 => format!("- item {i} with *emphasis*\n"),
            3 => "- [ ] a task\n".to_owned(),
            4 => "```rust\nfn main() { let x = 1; }\n```\n".to_owned(),
            _ => "\n".to_owned(),
        });
        i += 1;
    }
    let lines = text.lines().count();
    let t = Instant::now();
    let mut e = Editor::new(&text);
    let mut cache = Cache::default();
    let _ = display::chunks(&e, &Options::default(), &mut cache);
    let open = t.elapsed();
    e.set_selections(vec![Selection::caret(text.len() / 2)], 0);
    let mut worst = std::time::Duration::ZERO;
    let (mut edit, mut draw) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for k in 0..20 {
        let t = Instant::now();
        e.run(Command::Insert("x".into()), k);
        let t2 = Instant::now();
        let _ = display::chunks(&e, &Options::default(), &mut cache);
        edit = edit.max(t2 - t);
        draw = draw.max(t2.elapsed());
        worst = worst.max(t.elapsed());
    }
    eprintln!("worst edit {edit:?}, worst draw {draw:?}");
    eprintln!(
        "{lines} lines, {} bytes: open {open:?}, worst keystroke {worst:?}",
        text.len()
    );
    assert!(open.as_millis() < 1_000, "open took {open:?}");
    assert!(worst.as_millis() < 40, "a keystroke took {worst:?}");
    // A long real note (50 KB): a keystroke well inside one frame.
    let small = &text[..text[..50_000].rfind('\n').unwrap() + 1];
    let mut e = Editor::new(small);
    let mut cache = Cache::default();
    let _ = display::chunks(&e, &Options::default(), &mut cache);
    e.set_selections(vec![Selection::caret(small.len() / 2)], 0);
    let mut worst = std::time::Duration::ZERO;
    for k in 0..20 {
        let t = Instant::now();
        e.run(Command::Insert("x".into()), k);
        let _ = display::chunks(&e, &Options::default(), &mut cache);
        worst = worst.max(t.elapsed());
    }
    eprintln!("50 KB note: worst keystroke {worst:?}");
    assert!(worst.as_millis() < 4, "a keystroke took {worst:?}");
}
