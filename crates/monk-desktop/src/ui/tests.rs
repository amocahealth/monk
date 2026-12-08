//! The components rendered to HTML (no window) over a copy of the example
//! vault, and the pure helpers they use.

use std::fs;
use std::path::Path;

use super::*;
use crate::ui::editor::property_rows;

/// Copy `examples/vault` into a fresh folder and make it a Monk vault.
fn example_vault() -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/vault"),
        dir.path(),
    );
    fs::create_dir_all(dir.path().join(".monk")).unwrap();
    dir
}

/// The window's panes without the background tasks of [`App`]: the file
/// list, the main pane and the dialogs, with `open` opened and its first
/// block in the editor if `edit`.
#[component]
fn Harness(open: Option<String>, edit: bool) -> Element {
    let s = use_context::<Session>();
    let ui = Ui::provide();
    use_hook(|| {
        actions::refresh_lists(&s, ui);
        if let Some(path) = &open {
            actions::open(&s, ui, path);
        }
        if edit && let Some(note) = ui.note() {
            let first = blocks_of(&note.text)[0];
            actions::begin_edit(ui, first.from, first.to);
        }
    });
    rsx! {
        panels::Sidebar {}
        MainPane {}
        Modals {}
    }
}

fn render(vault: &Path, open: Option<&str>, edit: bool) -> String {
    let session = Session::open(vault).unwrap();
    let props = HarnessProps {
        open: open.map(str::to_owned),
        edit,
    };
    let mut dom = VirtualDom::new_with_props(Harness, props).with_root_context(session);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn with_nothing_open_the_files_and_the_keys_show() {
    let vault = example_vault();
    let html = render(vault.path(), None, false);
    for name in ["Dune.md", "Knowledge Graph.md", "Reading.base", "Books"] {
        assert!(html.contains(name), "{name} in the file list");
    }
    assert!(html.contains("notes. Pick one on the left"));
    assert!(!html.contains("<textarea class=\"edit\""));
}

#[test]
fn a_note_shows_as_live_preview() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Projects/Monk.md"), false);
    // Properties, resolved wikilinks and tags, as rendered elements.
    assert!(html.contains("aliases"));
    assert!(html.contains("class=\"wikilink\""));
    assert!(html.contains("Second Brain"));
    assert!(html.contains("#principle"));
    // Markdown syntax is drawn, not shown.
    assert!(!html.contains("[[Second Brain]]"));
    assert!(!html.contains("<textarea class=\"edit\""));
}

#[test]
fn the_edited_block_is_markdown_source() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Projects/Monk.md"), true);
    assert!(html.contains("<textarea class=\"edit\""));
    assert!(html.contains("# Monk"), "the first block's source");
    // The other blocks stay rendered.
    assert!(html.contains("class=\"wikilink\""));
}

#[test]
fn note_text_is_never_html() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Evil.md"),
        "<img src=x onerror=alert(1)> and <b>bold</b>\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Evil.md"), false);
    assert!(!html.contains("<img src=x"));
    assert!(!html.contains("<b>bold</b>"));
    // Shown as text: escaped, never parsed.
    assert!(html.contains("&#60;b&#62;bold&#60;/b&#62;"));
}

#[test]
fn a_base_shows_its_table() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Reading.base"), false);
    for text in ["All books", "Dune.md", "Hyperion.md", "<table"] {
        assert!(html.contains(text), "{text} in the base view");
    }
}

#[test]
fn block_menu_changes() {
    let text = "# Title\n\nFirst para.\n\n- item\n";
    let blocks = blocks_of(text);
    let (title, para, item) = (&blocks[0], &blocks[1], &blocks[2]);

    let turned = menu_change(text, para, MenuAction::Turn(BlockKind::H2)).unwrap();
    assert_eq!(turned.apply(text), "# Title\n\n## First para.\n\n- item\n");
    // Turning a block into what it already is changes nothing.
    assert_eq!(
        menu_change(text, title, MenuAction::Turn(BlockKind::H1)),
        None
    );

    let down = menu_change(text, para, MenuAction::Down).unwrap();
    assert_eq!(down.apply(text), "# Title\n\n- item\n\nFirst para.\n");
    assert_eq!(menu_change(text, title, MenuAction::Up), None);

    let deleted = menu_change(text, item, MenuAction::Delete)
        .unwrap()
        .apply(text);
    assert!(!deleted.contains("item"));
    let twice = menu_change(text, para, MenuAction::Duplicate)
        .unwrap()
        .apply(text);
    assert_eq!(twice.matches("First para.").count(), 2);
}

#[test]
fn property_rows_join_lists() {
    let source = "---\ntitle: \"Dune\"\ntags:\n  - book\n  - classic\nrating: 5\n---";
    assert_eq!(
        property_rows(source),
        [
            ("title".to_owned(), "Dune".to_owned()),
            ("tags".to_owned(), "book, classic".to_owned()),
            ("rating".to_owned(), "5".to_owned()),
        ]
    );
}
