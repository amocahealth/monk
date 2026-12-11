use proptest::prelude::*;

use super::display::{self, Cache, CaretStyle, Options, SegKind};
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
    for s in e.selections().as_slice() {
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
        let _ = e.run(c.clone(), 0);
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
    let _ = e.run(Command::Newline, 0);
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
        let _ = e.run(ins(c), t);
    }
    let _ = e.run(Command::Backspace, 30);
    assert_eq!(show(&e), "xab|");
    let _ = e.undo();
    assert_eq!(show(&e), "xabc|", "deleting is its own step");
    let _ = e.undo();
    assert_eq!(show(&e), "x|", "typing in a row is one step");
    let _ = e.redo();
    assert_eq!(show(&e), "xabc|");
    // A pause, or a cursor move, starts a new step.
    let mut e = ed("|");
    let _ = e.run(ins("a"), 0);
    let _ = e.run(ins("b"), 5_000);
    let _ = e.undo();
    assert_eq!(show(&e), "a|");
    let mut e = ed("|");
    let _ = e.run(ins("a"), 0);
    let _ = e.run(
        Command::Move {
            motion: Motion::Left,
            extend: false,
        },
        1,
    );
    let _ = e.run(ins("b"), 2);
    let _ = e.undo();
    assert_eq!(show(&e), "|a");
}

#[test]
fn explicit_groups_are_one_step() {
    let mut e = ed("|");
    e.begin_group();
    let _ = e.run(ins("a"), 0);
    let _ = e.run(Command::Newline, 0);
    let _ = e.run(ins("b"), 9_000);
    e.end_group();
    let _ = e.undo();
    assert_eq!(show(&e), "|");
}

#[test]
fn outside_changes_move_cursors_and_undo() {
    let mut e = ed("ab|c");
    e.apply_external(Change::new(0, 0, "---\n---\n"), 0)
        .unwrap();
    assert_eq!(show(&e), "---\n---\nab|c");
    let _ = e.reload("ab\n", 0);
    assert_eq!(e.text(), "ab\n");
    let _ = e.undo();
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
    assert!(
        segs.iter()
            .any(|s| s.kind == SegKind::Caret { primary: true })
    );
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
    let _ = e.run(ins("x"), 0);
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
        ..Options::default()
    };
    let (chunks, _) = display::chunks(&e, &opts, &mut cache);
    let segs = &chunks[0].lines[0].segs;
    assert!(segs.iter().any(|s| s.text == "b" && s.block), "{segs:?}");
    assert!(
        segs.iter()
            .any(|s| s.text == "你" && s.kind == SegKind::Preedit)
    );
    assert_eq!(display::line_texts(&chunks), ["abc"], "preedit is not text");
}

// ------------------------------------------------------------ properties

#[test]
fn undo_closes_the_step_below_and_typing_never_merges_forever() {
    // Type, delete, undo the delete, type again at once: the new typing
    // is its own step, not part of the first.
    let mut e = ed("|");
    let _ = e.run(ins("a"), 0);
    let _ = e.run(Command::Backspace, 10);
    let _ = e.undo();
    let _ = e.run(ins("b"), 20);
    assert_eq!(show(&e), "ab|");
    let _ = e.undo();
    assert_eq!(show(&e), "a|");
    // Typing without a pause is cut into steps of at most MAX_GROUP_MS.
    let mut e = ed("|");
    for i in 0..20u64 {
        let _ = e.run(ins("x"), i * 500);
    }
    let _ = e.undo();
    assert!(
        !e.text().is_empty(),
        "ten seconds of typing is not one step"
    );
    // An emoji with a skin tone is typing, like a letter.
    let mut e = ed("|");
    let _ = e.run(ins("a"), 0);
    let _ = e.run(ins("👍🏽"), 10);
    let _ = e.undo();
    assert_eq!(e.text(), "");
}

#[test]
fn history_keeps_the_last_thousand_steps() {
    let mut e = ed("|");
    for i in 0..1_005u64 {
        let _ = e.run(Command::Newline, i);
    }
    let mut steps = 0;
    while e.can_undo() {
        let _ = e.undo();
        steps += 1;
    }
    assert_eq!(steps, 1_000);
    assert_eq!(e.text(), "\n".repeat(5), "the oldest steps are gone");
}

#[test]
fn whole_lines_move_with_their_selection_and_the_last_break_stays() {
    let down = Command::MoveLines { up: false };
    let up = Command::MoveLines { up: true };
    assert_eq!(run("[a\n]b\n", std::slice::from_ref(&down)), "b\n[a\n]");
    assert_eq!(run("a\n[b\n]", std::slice::from_ref(&up)), "[b\n]a\n");
    assert_eq!(
        run("a\n|b\n", std::slice::from_ref(&down)),
        "a\n|b\n",
        "the empty line after the last break stays last"
    );
}

#[test]
fn crlf_notes_stay_crlf() {
    assert_eq!(run("a|\r\nb", &[Command::Newline]), "a\r\n|\r\nb");
    assert_eq!(run("- a|\r\n", &[Command::Newline]), "- a\r\n- |\r\n");
    assert_eq!(run("x|\r\n", &[ins("1\n2\r\n3")]), "x1\r\n2\r\n3|\r\n");
    assert_eq!(run("x|\n", &[ins("1\r\n2")]), "x1\n2|\n", "and LF notes LF");
    assert_eq!(run("a|\r\n", &[Command::DuplicateLines]), "a\r\na|\r\n");
}

#[test]
fn carets_never_split_a_grapheme() {
    // `e` + a combining accent, then `x`.
    let mut e = ed("|e\u{301}x\nabc");
    let _ = e.run(
        Command::Click {
            at: 1,
            how: Click::Set,
            count: 1,
        },
        0,
    );
    assert_eq!(
        e.selections().primary().head,
        0,
        "a click inside goes before it"
    );
    // Up and Down count columns in graphemes.
    let mut e = ed("e\u{301}|x\nabc");
    let _ = e.run(
        Command::Move {
            motion: Motion::Down,
            extend: false,
        },
        0,
    );
    assert_eq!(show(&e), "e\u{301}x\na|bc");
}

#[test]
fn bad_edits_are_refused_and_change_nothing() {
    let mut e = ed("hé|");
    let to_end = |_: &ChangeSet, _: &Buffer| Selections::single(Selection::caret(0));
    assert_eq!(
        e.edit(vec![Change::new(0, 9, "")], EditKind::Other, 0, to_end),
        Err(EditError::OutOfRange {
            from: 0,
            to: 9,
            len: 3
        })
    );
    assert_eq!(
        e.edit(vec![Change::new(2, 1, "x")], EditKind::Other, 0, to_end),
        Err(EditError::Reversed { from: 2, to: 1 })
    );
    assert_eq!(
        e.apply_external(Change::new(2, 2, "x"), 0),
        Err(EditError::NotCharBoundary { at: 2 })
    );
    assert_eq!(show(&e), "hé|");
    assert!(!e.can_undo());
}

#[test]
fn replace_before_rewrites_recent_typing() {
    let cmd = Command::ReplaceBefore {
        delete: 3,
        insert: "the".into(),
    };
    assert_eq!(run("say teh|", std::slice::from_ref(&cmd)), "say the|");
    assert_eq!(run("teh| teh|", std::slice::from_ref(&cmd)), "the| the|");
    assert_eq!(
        run("é|", std::slice::from_ref(&cmd)),
        "the|",
        "never past the start"
    );
}

#[test]
fn layout_offsets_stay_on_their_line() {
    let e = ed("ab\ncd\n");
    let (chunks, layout) = display::chunks(&e, &Options::default(), &mut Cache::default());
    let id = chunks[0].id;
    // A stale position far past the line's end stays on the line.
    assert_eq!(layout.offset(e.buffer(), id, 0, 99, 0), Some(2));
    assert_eq!(layout.offset(e.buffer(), id, 0, 1, 99), Some(2));
}

#[test]
fn chunk_ids_do_not_depend_on_how_the_text_was_built() {
    let text = "# A\n\npara one\n\n- x\n- y\n".repeat(40);
    let fresh = Editor::new(&text);
    let mut typed = Editor::new("");
    for (i, piece) in text.as_bytes().chunks(7).enumerate() {
        let piece = std::str::from_utf8(piece).unwrap();
        let _ = typed.run(ins(piece), i as u64 * 10_000);
    }
    assert_eq!(typed.text(), text);
    let ids = |e: &Editor| {
        display::chunks(e, &Options::default(), &mut Cache::default())
            .0
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&fresh), ids(&typed));
}

#[derive(Debug, Clone)]
enum Op {
    Cmd(Command),
    Undo,
    Redo,
    /// A change from outside at a valid spot near `at`.
    External(usize, usize, String),
    Reload(String),
    Begin,
    End,
}

/// Text with what makes editors trip: CRLF, tabs, accents, CJK, emoji
/// with a skin tone, Markdown marks.
const ALPHABET: &str = "(a|b|c| |\\t|\\n|\\r\\n|é|e\u{301}|中|👍🏽|#|\\*|-|`|>|\\[){1,3}";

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
        Just(Motion::DocStart),
        Just(Motion::DocEnd),
        Just(Motion::ParagraphUp),
        Just(Motion::ParagraphDown),
    ];
    let cmd = prop_oneof![
        Just(Command::Newline),
        Just(Command::Backspace),
        Just(Command::Delete),
        Just(Command::DeleteWordBack),
        Just(Command::DeleteWordForward),
        Just(Command::Tab),
        Just(Command::Outdent),
        Just(Command::MoveLines { up: true }),
        Just(Command::MoveLines { up: false }),
        Just(Command::DuplicateLines),
        Just(Command::DeleteLine),
        Just(Command::SelectNext),
        Just(Command::SelectAllMatches),
        Just(Command::SplitIntoLines),
        Just(Command::SelectAll),
        Just(Command::SelectLine),
        Just(Command::Collapse),
        any::<bool>().prop_map(|above| Command::AddCursor { above }),
        (0usize..40).prop_map(|at| Command::Drag { at }),
        (0usize..4, ALPHABET)
            .prop_map(|(delete, insert)| Command::ReplaceBefore { delete, insert }),
    ];
    let click = (0usize..40, 0u8..3, 1u8..4).prop_map(|(at, how, count)| Command::Click {
        at,
        how: [Click::Set, Click::Extend, Click::Add][how as usize],
        count,
    });
    prop_oneof![
        5 => ALPHABET.prop_map(|t| Op::Cmd(Command::Insert(t))),
        6 => cmd.prop_map(Op::Cmd),
        3 => (motion, any::<bool>()).prop_map(|(motion, extend)| Op::Cmd(Command::Move { motion, extend })),
        1 => click.prop_map(Op::Cmd),
        1 => (0usize..40, 0usize..4, "(x|中|\\n){0,2}").prop_map(|(at, len, t)| Op::External(at, len, t)),
        1 => "(a|b|\\n|\\r\\n){0,12}".prop_map(Op::Reload),
        1 => Just(Op::Begin),
        1 => Just(Op::End),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

/// Run `op` on `e` at `now`, returning what it changed.
fn apply(e: &mut Editor, op: Op, now: u64) -> Edits {
    match op {
        Op::Cmd(c) => e.run(c, now),
        Op::Undo => e.undo(),
        Op::Redo => e.redo(),
        Op::External(at, len, text) => {
            let t = e.text();
            let from = t.floor_char_boundary(at.min(t.len()));
            let to = t.floor_char_boundary((from + len).min(t.len()));
            e.apply_external(Change::new(from, to, text), now)
                .expect("a valid change")
        }
        Op::Reload(text) => e.reload(&text, now),
        Op::Begin => {
            e.begin_group();
            Vec::new()
        }
        Op::End => {
            e.end_group();
            Vec::new()
        }
    }
}

fn check_selections(e: &Editor) -> Result<(), TestCaseError> {
    let text = e.text();
    let all = e.selections().as_slice();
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
        start in "(a|b|c| |\\n|\\r\\n|-|中|👍🏽|e\u{301}){0,20}",
        ops in proptest::collection::vec(op(), 1..40),
    ) {
        let mut e = Editor::new(&start);
        let mut copy = start.clone();
        let mut cache = Cache::default();
        for (i, op) in ops.into_iter().enumerate() {
            let edits = apply(&mut e, op, i as u64 * 10);
            copy = apply_edits(&copy, &edits);
            prop_assert_eq!(&copy, &e.text());
            check_selections(&e)?;
        }
        prop_assert_eq!(e.syntax().sexp(), Syntax::new(e.buffer()).sexp());
        let (chunks, _) = display::chunks(&e, &Options::default(), &mut cache);
        let text = e.text();
        // `\r` belongs to the line break only before `\n`: a lone one at
        // the end is text.
        let parts: Vec<&str> = text.split('\n').collect();
        let last = parts.len() - 1;
        let lines: Vec<&str> = parts
            .iter()
            .enumerate()
            .map(|(i, l)| if i < last { l.strip_suffix('\r').unwrap_or(l) } else { l })
            .collect();
        prop_assert_eq!(display::line_texts(&chunks), lines);
    }

    /// Undoing everything gets the starting text back, and redoing it
    /// all gets the end text back.
    #[test]
    fn undo_all_then_redo_all(
        start in "(a|b|c| |\\n|\\r\\n|中|👍🏽){0,12}",
        cmds in proptest::collection::vec(op(), 1..25),
    ) {
        let mut e = Editor::new(&start);
        let mut end_sels = None;
        for (i, op) in cmds.into_iter().enumerate() {
            if matches!(op, Op::Undo | Op::Redo | Op::Begin | Op::End) {
                continue;
            }
            // A long pause: one undo step each.
            if !apply(&mut e, op, i as u64 * 10_000).is_empty() {
                end_sels = Some(e.selections().clone());
            }
        }
        let end = e.text();
        while e.can_undo() {
            let _ = e.undo();
        }
        prop_assert_eq!(e.text(), start);
        while e.can_redo() {
            let _ = e.redo();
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
        let _ = e.run(Command::Insert("x".into()), k);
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
        let _ = e.run(Command::Insert("x".into()), k);
        let _ = display::chunks(&e, &Options::default(), &mut cache);
        worst = worst.max(t.elapsed());
    }
    eprintln!("50 KB note: worst keystroke {worst:?}");
    assert!(worst.as_millis() < 4, "a keystroke took {worst:?}");
}

#[test]
fn a_window_draws_only_the_lines_in_view() {
    let text: String = (0..200).map(|i| format!("let v{i} = {i};\n")).collect();
    let e = Editor::with_lang(&text, crate::lang::for_path("x.rs"));
    let opts = Options {
        window: Some(40..50),
        ..Options::default()
    };
    let (chunks, _) = display::chunks(&e, &opts, &mut Cache::default());
    assert_eq!(
        chunks.iter().map(|c| c.len).sum::<usize>(),
        e.buffer().line_count()
    );
    let shown: Vec<_> = chunks.iter().filter(|c| !c.is_placeholder()).collect();
    assert_eq!(shown.len(), 1, "one chunk of 32 lines covers 40..50");
    assert!(shown[0].first <= 40 && shown[0].first + shown[0].len >= 50);
    assert!(
        shown[0].lines[10]
            .segs
            .iter()
            .any(|s| s.class == Some(crate::highlight::Class::Keyword)),
        "code is coloured"
    );
}

#[test]
fn a_code_chunk_changes_when_its_colours_do() {
    let text: String = (0..40).map(|i| format!("let v{i} = {i};\n")).collect();
    let mut e = Editor::with_lang(&text, crate::lang::for_path("x.rs"));
    let mut cache = Cache::default();
    let (before, _) = display::chunks(&e, &Options::default(), &mut cache);
    // A comment opened in the first chunk makes the second all comment.
    let _ = e.apply_external(crate::Change::new(0, 0, "/*"), 0);
    let (after, _) = display::chunks(&e, &Options::default(), &mut cache);
    assert_eq!(before[1].len, after[1].len);
    assert_ne!(before[1].id, after[1].id, "same text, new colours");
}
