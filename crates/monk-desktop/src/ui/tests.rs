//! The components rendered to HTML (no window) over a copy of the example
//! vault, and the pure helpers they use.

use std::fs;
use std::path::Path;

use super::*;
use crate::ui::editor::property_rows;
use monk_app::recent::Recent;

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
fn Harness(open: Option<String>, edit: bool, modal: Option<String>) -> Element {
    let s = use_context::<Session>();
    let ui = Ui::provide();
    use_hook(|| {
        let mut m = ui.modal;
        match modal.as_deref() {
            Some("vaults") => m.set(Modal::Vaults),
            Some("settings") => m.set(Modal::Settings),
            _ => {}
        }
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
    render_with(
        vault,
        open,
        edit,
        None,
        &Recent::new(vault.join(".monk/test-config")),
    )
}

fn render_with(
    vault: &Path,
    open: Option<&str>,
    edit: bool,
    modal: Option<&str>,
    recent: &Recent,
) -> String {
    let session = Session::open(vault).unwrap();
    let props = HarnessProps {
        open: open.map(str::to_owned),
        edit,
        modal: modal.map(str::to_owned),
    };
    let mut dom = VirtualDom::new_with_props(Harness, props)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(recent.clone()));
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

#[test]
fn the_welcome_screen_lists_recent_vaults_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let recent = Recent::new(dir.path().join("cfg"));
    let notes = dir.path().join("Notes");
    fs::create_dir_all(notes.join(".monk")).unwrap();
    recent.touch(&notes).unwrap();
    let gone = dir.path().join("Old <b>vault</b>");
    fs::create_dir_all(gone.join(".monk")).unwrap();
    recent.touch(&gone).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    let mut dom = VirtualDom::new(vaults::Welcome)
        .with_root_context(vaults::WelcomeNote(Some("Cannot open <script>".into())))
        .with_root_context(vaults::RecentStore(recent));
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("Notes") && html.contains(">Open<"));
    assert!(html.contains("moved or deleted"), "a vault that is gone");
    assert!(html.contains("Make it a vault"));
    // Names and reasons are text.
    assert!(!html.contains("<script>") && !html.contains("<b>vault"));
    assert!(html.contains("&#60;script&#62;"));
}

#[test]
fn the_vault_switcher_leaves_out_this_vault() {
    let vault = example_vault();
    let dir = tempfile::tempdir().unwrap();
    let recent = Recent::new(dir.path().join("cfg"));
    recent.touch(vault.path()).unwrap();
    let other = dir.path().join("Work");
    fs::create_dir_all(other.join(".monk")).unwrap();
    recent.touch(&other).unwrap();
    let html = render_with(vault.path(), None, false, Some("vaults"), &recent);
    assert!(html.contains("Vaults") && html.contains("Work"));
    assert!(html.contains("class=\"vault-title\">Work<"));
    let this = vault
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        !html.contains(&format!("class=\"vault-title\">{this}<")),
        "this vault is not offered"
    );
}

#[test]
fn settings_show_every_key_with_its_value() {
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = render_with(vault.path(), None, false, Some("settings"), &recent);
    for key in monk_app::settings::SETTINGS {
        assert!(html.contains(key.label), "{} shown", key.key);
    }
    assert!(html.contains("type=\"checkbox\""));
    assert!(html.contains("<select"));
    assert!(html.contains("Review changes"));
}
