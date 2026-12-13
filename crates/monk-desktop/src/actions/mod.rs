//! What the UI does: every call into the app core goes through here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::DropGuard;
use std::time::Duration;

use base64::Engine as _;
use dioxus::prelude::*;
use monk_app::Changes;
use monk_app::commands::Chord;
use monk_app::deeplink::{self, Route};
use monk_app::layout::{Direction, GRAPH_TAB, Layout};
use monk_app::recent::Recent;
use monk_app::settings::Section;
use monk_editor::Change;
use monk_editor::blocks::{BlockType, blocks_of, frontmatter_end};
use monk_editor::path::{ext_of, is_image};
use monk_editor::table::Table;
use monk_vault::canvas::Canvas;
use monk_vault::{Applied, FileKind, Saved};
use serde_json::Map;

use crate::bridge;
use crate::open;
use crate::session::Session;
use crate::state::{Edit, Modal, NoteDoc, Panel, Status, Ui, View};

mod chat;
pub(crate) mod code;
mod complete;
pub(crate) mod github;
mod hover;
pub(crate) mod look;
pub(crate) mod lsp;
pub(crate) mod research;
pub(crate) mod search;
mod source;
pub(crate) mod terminal;

pub(crate) use chat::{
    answer_insert, answer_save_base, answer_save_note, chat_ask, chat_decide, chat_new,
    chat_reload, chat_review, infographic, report_ask,
};
pub(crate) use complete::{accept_completion, complete_at};
pub(crate) use hover::{hover_link, keep_hover, unhover};
pub(crate) use source::{caret_report, source_input, source_key, source_mounted, toggle_source};

/// Quiet time after the last keystroke before a note is saved.
const SAVE_DELAY: Duration = Duration::from_millis(600);

/// Embedded images larger than this are not shown inline.
const MAX_IMAGE: usize = 16 * 1024 * 1024;

pub(crate) fn refresh_lists(s: &Session, mut ui: Ui) {
    match s.app.files() {
        Ok(files) => ui.files.set(files),
        Err(e) => ui.error(format!("cannot list files: {e}")),
    }
    ui.notes.set(s.app.note_index());
}

/// A project's window starts with every folder closed (a repository can
/// hold thousands) and the Search pane, its notes panes being hidden.
pub(crate) fn project_start(mut ui: Ui) {
    let folders = ui
        .files
        .peek()
        .iter()
        .filter(|f| f.kind == monk_vault::FileKind::Folder)
        .map(|f| f.path.clone())
        .collect();
    ui.collapsed.set(folders);
    ui.panel.set(Panel::Search);
}

/// Open a vault file in the active pane's shown tab, saving the current
/// note first.
pub(crate) fn open(s: &Session, ui: Ui, path: &str) {
    with_layout(s, ui, |l| l.open(path));
}

/// Open a vault file in a new tab of the active pane.
pub(crate) fn open_in_tab(s: &Session, ui: Ui, path: &str) {
    with_layout(s, ui, |l| l.open_in_tab(path));
}

/// Change the layout, show what its active pane now shows, and keep it
/// for the next start.
pub(crate) fn with_layout(s: &Session, mut ui: Ui, change: impl FnOnce(&mut Layout)) {
    let before = ui.layout.peek().clone();
    let mut layout = before.clone();
    change(&mut layout);
    layout.fix();
    let shown = ui.view.peek().tab().map(str::to_owned);
    let wanted = layout.current().map(str::to_owned);
    // Text that could not be saved stays on screen, and so does the layout.
    if wanted != shown && !settle(s, ui) {
        return;
    }
    if layout != before {
        ui.layout.set(layout.clone());
    }
    match wanted {
        Some(p) if shown.as_deref() != Some(p.as_str()) => {
            // Not shown after all: the tabs go back to what is on screen.
            if !show(s, ui, &p) {
                ui.layout.set(before);
                return;
            }
        }
        Some(_) => ui.modal.set(Modal::None),
        None => {
            ui.edit.set(None);
            ui.status.set(Status::Saved);
            ui.view.set(View::Empty);
        }
    }
    if layout != before {
        // Only a convenience: a vault that cannot be written still works.
        _ = s.app.save_layout(&layout);
    }
}

/// The layout as last left, at start. `start`, if given, then opens in
/// the shown tab (a deep link).
pub(crate) fn restore_layout(s: &Session, mut ui: Ui, start: Option<&str>) {
    reload_snippets(s, ui);
    ui.layout.set(s.app.layout());
    match start {
        Some(p) => open(s, ui, p),
        None => with_layout(s, ui, |_| {}),
    }
}

/// Save the open note before something takes its place. `false` when it
/// could not be saved (a conflict, a failed write): the caller must then
/// leave the view alone, or the unsaved text would be dropped.
pub(crate) fn settle(s: &Session, ui: Ui) -> bool {
    if *ui.status.peek() == Status::Dirty {
        save_now(s, ui);
    }
    match *ui.status.peek() {
        Status::Saved => true,
        Status::Conflict { .. } => {
            ui.error("This note changed on disk: load the disk version or keep yours first");
            false
        }
        // The save failed and said why; the text stays.
        Status::Dirty | Status::Saving => false,
    }
}

/// Show a vault file in the main pane (not touching the layout), saving
/// the current note first. `false` when it is not shown: the note could
/// not be saved, or the file not read.
fn show(s: &Session, mut ui: Ui, path: &str) -> bool {
    if !settle(s, ui) {
        return false;
    }
    ui.edit.set(None);
    ui.completion.set(None);
    ui.modal.set(Modal::None);
    ui.status.set(Status::Saved);
    if path == GRAPH_TAB {
        ui.view.set(View::Graph);
        return true;
    }
    if let Some(tab) = crate::state::ResearchTab::of(path) {
        ui.view.set(View::Research(tab));
        return true;
    }
    if monk_app::terminal::id_of_tab(path).is_some() {
        ui.view.set(View::Terminal(path.to_owned()));
        return true;
    }
    let view = match ext_of(path).as_str() {
        "md" => match s.app.read(path) {
            Ok(doc) => View::Note(NoteDoc {
                path: doc.path,
                text: doc.text,
                hash: doc.hash,
            }),
            Err(e) => {
                ui.error(format!("cannot open {path}: {e}"));
                return false;
            }
        },
        "base" => View::Base {
            path: path.to_owned(),
            view: None,
            result: s.app.base(path, None).map_err(|e| e.to_string()),
        },
        "pdf" => View::Pdf {
            path: path.to_owned(),
        },
        "canvas" => match s.app.canvas(path) {
            Ok(doc) => View::Canvas(doc),
            Err(e) => {
                ui.error(e.to_string());
                View::Other {
                    path: path.to_owned(),
                }
            }
        },
        _ if is_image(path) => View::Image {
            path: path.to_owned(),
            url: data_url(s, path),
        },
        _ if monk_vault::is_text_name(std::path::Path::new(path)) => match s.app.read(path) {
            // A code file: the code editor, saved like a note.
            Ok(doc) => View::Note(NoteDoc {
                path: doc.path,
                text: doc.text,
                hash: doc.hash,
            }),
            Err(e) => {
                ui.error(format!("cannot open {path}: {e}"));
                View::Other {
                    path: path.to_owned(),
                }
            }
        },
        _ => View::Other {
            path: path.to_owned(),
        },
    };
    let code = matches!(&view, View::Note(n) if n.is_code());
    ui.view.set(view);
    if code {
        code::opened(s, ui);
    }
    // Only a convenience: a vault that cannot be written still opens.
    _ = s.app.touch_recent(path);
    true
}

/// Run another view of the open `.base` file.
pub(crate) fn base_view(s: &Session, mut ui: Ui, view: String) {
    let path = match &*ui.view.peek() {
        View::Base { path, .. } => path.clone(),
        _ => return,
    };
    let result = s.app.base(&path, Some(&view)).map_err(|e| e.to_string());
    ui.view.set(View::Base {
        path,
        view: Some(view),
        result,
    });
}

/// Save the open note now if it has unsaved changes.
pub(crate) fn save_now(s: &Session, mut ui: Ui) {
    let Some(note) = ui.note() else { return };
    if *ui.status.peek() != Status::Dirty {
        return;
    }
    ui.status.set(Status::Saving);
    // Whatever happens below, never leave the status stuck at "Saving".
    let _unstick = DropGuard::new(ui, |mut ui| {
        if *ui.status.peek() == Status::Saving {
            ui.status.set(Status::Dirty);
        }
    });
    match s.app.save(&note.path, Some(&note.hash), &note.text) {
        Ok(Saved::Written { hash }) => {
            if let View::Note(n) = &mut *ui.view.write()
                && n.path == note.path
            {
                n.hash = hash;
            }
            // Typing since the save started keeps the note dirty.
            let unchanged = ui.note().is_some_and(|n| n.text == note.text);
            ui.status.set(if unchanged {
                Status::Saved
            } else {
                Status::Dirty
            });
        }
        Ok(Saved::Conflict { current }) => ui.status.set(Status::Conflict { current }),
        Err(e) => ui.error(format!("cannot save {}: {e}", note.path)),
    }
}

/// Save after a quiet moment; every edit pushes the save back.
pub(crate) fn schedule_save(s: &Session, mut ui: Ui) {
    if matches!(*ui.status.peek(), Status::Conflict { .. }) {
        return;
    }
    ui.status.set(Status::Dirty);
    let generation = *ui.save_gen.peek() + 1;
    ui.save_gen.set(generation);
    let s = s.clone();
    // Not tied to the component that typed: closing the editor must not
    // cancel the save.
    ui.spawn(async move {
        tokio::time::sleep(SAVE_DELAY).await;
        if *ui.save_gen.peek() == generation {
            save_now(&s, ui);
        }
    });
}

/// Apply an edit to the open note, keep the editing region in step and
/// schedule a save.
pub(crate) fn apply_change(s: &Session, ui: Ui, change: &Change) {
    change_text(s, ui, change, false);
}

/// `typed`: the change is what the textarea already shows, so it must not
/// be drawn again (that would race the next keystroke).
fn change_text(s: &Session, mut ui: Ui, change: &Change, typed: bool) {
    {
        let mut view = ui.view.write();
        let View::Note(note) = &mut *view else { return };
        note.text = change.apply(&note.text);
    }
    // Decide against the region as it was before this change.
    let inside = ui
        .edit
        .peek()
        .as_ref()
        .map(|e| change.from >= e.from && change.to <= e.to);
    match inside {
        Some(true) => {
            if let Some(edit) = &mut *ui.edit.write() {
                edit.to = edit.to + change.insert.len() - (change.to - change.from);
                if !typed {
                    edit.version += 1;
                }
            }
        }
        // The change reached outside the region (a block menu action, a
        // task box): the kept blocks are stale.
        Some(false) => ui.edit.set(None),
        None => {}
    }
    schedule_save(s, ui);
}

/// Replace the editing region with what the textarea holds, then update
/// the `/`, `[[` and `#` menu for the caret. The caret is worked out from
/// the change itself: asking the webview for it is a round trip that
/// typing overtakes.
pub(crate) fn edit_region(s: &Session, mut ui: Ui, value: &str) {
    let (Some(edit), Some(note)) = (ui.edit.peek().clone(), ui.note()) else {
        return;
    };
    let caret = match &edit.expect {
        Some((text, caret)) if text == value => *caret,
        _ => monk_editor::caret_after(&note.text[edit.from..edit.to], value),
    };
    if edit.expect.is_some()
        && let Some(e) = &mut *ui.edit.write()
    {
        e.expect = None;
    }
    let caret = edit.from + caret;
    change_text(s, ui, &Change::new(edit.from, edit.to, value), true);
    complete_at(s, ui, caret);
}

pub(crate) fn begin_edit(mut ui: Ui, from: usize, to: usize) {
    let Some(note) = ui.note() else { return };
    ui.completion.set(None);
    ui.edit.set(Some(Edit::new(&note.text, from, to)));
}

/// Start editing a new, empty block at the end of the note.
pub(crate) fn append_block(s: &Session, ui: Ui) {
    let Some(note) = ui.note() else { return };
    let text = &note.text;
    let body_empty = text[frontmatter_end(text)..].trim().is_empty();
    let sep = match () {
        _ if body_empty => "",
        _ if text.ends_with("\n\n") => "",
        _ if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let at = if body_empty {
        text.len()
    } else {
        text.len() + sep.len()
    };
    if !sep.is_empty() {
        apply_change(s, ui, &Change::new(text.len(), text.len(), sep));
    }
    begin_edit(ui, at, at);
}

pub(crate) fn end_edit(mut ui: Ui) {
    ui.completion.set(None);
    ui.edit.set(None);
}

/// Open a link target: a web link outside, a note (or file) inside, and a
/// note that does not exist yet is created, as in Obsidian.
pub(crate) fn open_link(s: &Session, ui: Ui, target: &str) {
    if open::is_external(target) {
        if let Err(e) = open::external(target) {
            ui.error(e.to_string());
        }
        return;
    }
    let target = target.trim();
    if target.is_empty() {
        return;
    }
    if let Some(path) = s.app.resolve(target).or_else(|| find_file(ui, target)) {
        return open(s, ui, &path);
    }
    match s.app.create_note("", target, None, &Map::new()) {
        Ok(doc) => {
            refresh_lists(s, ui);
            open(s, ui, &doc.path);
            ui.toast(format!("Created {}", doc.path), false);
        }
        Err(e) => ui.error(format!("cannot create {target}: {e}")),
    }
}

/// A `monk://` link handed to this window, by another `monk-app` or by the
/// system: the note when the link is for this vault (the window comes
/// forward), else, if `elsewhere` allows, a window of its own for the
/// link's vault. Checked again here against the recent list, whoever sent
/// it. Links from this vault's hand-off folder pass `elsewhere: false`:
/// they were sent here because this window holds the vault, and sending
/// one back out would start a `monk-app` that hands it straight back.
pub(crate) fn follow_link(s: &Session, ui: Ui, recent: &Recent, url: &str, elsewhere: bool) {
    match deeplink::route(url, recent, s.app.root()) {
        Ok(Route::Here(note)) => {
            if let Some(note) = note {
                open(s, ui, &note);
            }
            crate::ui::system::raise();
        }
        Ok(Route::Elsewhere(_)) if !elsewhere => {
            ui.error(format!("Cannot open {url}: it names another vault"));
        }
        Ok(Route::Elsewhere(_)) => {
            if let Err(e) = open::link_window(url) {
                ui.error(format!("Cannot open {url}: {e}"));
            }
        }
        Err(e) => ui.error(format!("Cannot open {url}: {e}")),
    }
}

/// A vault file by path or by file name (attachments are linked by name).
pub(crate) fn find_file(ui: Ui, target: &str) -> Option<String> {
    let files = ui.files.peek();
    let suffix = format!("/{target}");
    files
        .iter()
        .filter(|f| f.kind != FileKind::Folder)
        .find(|f| f.path == target || f.path.ends_with(&suffix))
        .map(|f| f.path.clone())
}

thread_local! {
    /// Data URLs of embedded images, by path. Cleared when the vault changes.
    static IMAGES: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
}

/// An image embed as a `data:` URL, so the page never loads a file or a
/// network URL itself.
pub(crate) fn image_url(s: &Session, ui: Ui, target: &str) -> Option<String> {
    let path = find_file(ui, target)?;
    IMAGES.with_borrow_mut(|cache| {
        cache
            .entry(path.clone())
            .or_insert_with(|| data_url(s, &path))
            .clone()
    })
}

fn data_url(s: &Session, path: &str) -> Option<String> {
    let bytes = s
        .app
        .read_bytes(path)
        .ok()
        .filter(|b| b.len() <= MAX_IMAGE)?;
    let mime = match ext_of(path).as_str() {
        "jpg" | "jpeg" => "jpeg".to_owned(),
        // In an <img>, an SVG's scripts never run.
        "svg" => "svg+xml".to_owned(),
        ext @ ("png" | "gif" | "webp" | "bmp" | "avif") => ext.to_owned(),
        _ => return None,
    };
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:image/{mime};base64,{data}"))
}

/// After a view edit: the open base runs again, and embedded base blocks
/// draw again.
fn after_view_edit(s: &Session, mut ui: Ui) {
    refresh_lists(s, ui);
    ui.rev.with_mut(|r| *r += 1);
    let shown = match &*ui.view.peek() {
        View::Base { view, .. } => Some(view.clone()),
        _ => None,
    };
    if let Some(view) = shown {
        let path = ui.view.peek().path().map(str::to_owned).unwrap_or_default();
        let result = s
            .app
            .base(&path, view.as_deref())
            .map_err(|e| e.to_string());
        ui.view.set(View::Base { path, view, result });
    }
}

/// A base cell edited: `text` written to property `column` of `path`.
pub(crate) fn base_cell(s: &Session, ui: Ui, path: &str, column: &str, text: &str) {
    match s.app.set_cell(path, column, text) {
        Ok(Saved::Written { .. }) => after_view_edit(s, ui),
        Ok(_) => ui.error(format!("{path} changed meanwhile; try again")),
        Err(e) => ui.error(e.to_string()),
    }
}

/// A board card dropped on the column for `value`.
pub(crate) fn move_card(
    s: &Session,
    ui: Ui,
    path: &str,
    group_by: &str,
    value: &serde_json::Value,
) {
    match s.app.move_card(path, group_by, value) {
        Ok(Saved::Written { .. }) => after_view_edit(s, ui),
        Ok(_) => ui.error(format!("{path} changed meanwhile; try again")),
        Err(e) => ui.error(e.to_string()),
    }
}

/// The chord a key event is, for `monk_app::commands`.
pub(crate) fn chord_of(e: &KeyboardEvent) -> Option<Chord> {
    let m = e.modifiers();
    let key = match e.key() {
        Key::Character(c) => c.to_lowercase(),
        Key::Tab => "tab".into(),
        Key::Enter => "enter".into(),
        Key::Escape => "escape".into(),
        Key::ArrowUp => "arrowup".into(),
        Key::ArrowDown => "arrowdown".into(),
        Key::ArrowLeft => "arrowleft".into(),
        Key::ArrowRight => "arrowright".into(),
        Key::Backspace => "backspace".into(),
        Key::Delete => "delete".into(),
        other => {
            let name = other.to_string().to_lowercase();
            // F1..F24, Home, End, PageUp, PageDown.
            if name.starts_with('f')
                || matches!(name.as_str(), "home" | "end" | "pageup" | "pagedown")
            {
                name
            } else {
                return None;
            }
        }
    };
    Some(Chord {
        primary: m.ctrl() || m.meta(),
        shift: m.shift(),
        alt: m.alt(),
        key,
    })
}

/// Run command `id` (see `monk_app::commands::COMMANDS`).
pub(crate) fn run_command(s: &Session, mut ui: Ui, id: &str) {
    ui.modal.set(Modal::None);
    if s.app.is_project() && !monk_app::commands::in_project(id) {
        return ui.error("That needs a vault: this folder is open as a project.");
    }
    // Showing a pane of the right panel opens the panel if it is hidden.
    let mut show = |p: Panel| {
        ui.panel.set(p);
        if !ui.appearance.peek().panel.open {
            look::toggle_side(ui, monk_app::appearance::Which::Panel);
        }
    };
    match id {
        "palette.open" => ui.modal.set(Modal::Palette),
        "switcher.open" => ui.modal.set(Modal::Switcher),
        "note.new" => ui.modal.set(Modal::NewNote),
        "note.rename" => match ui.note() {
            Some(n) => ui
                .modal
                .set(Modal::Rename(crate::state::Renaming::Note(n.path.clone()))),
            None => ui.toast("Open a note to rename it.".to_owned(), false),
        },
        "memory.promote" => match ui.note() {
            Some(n) => match s.app.plan_promote(&n.path) {
                Ok(p) => ui.modal.set(Modal::Promote(p)),
                Err(e) => ui.error(e.to_string()),
            },
            None => ui.toast("Open a note to promote it.".to_owned(), false),
        },
        "memory.settings" => ui
            .modal
            .set(Modal::Settings(monk_app::settings::Section::Memory)),
        "links.fix" => match s.app.plan_link_fixes() {
            Ok(plan) => research::review(ui, plan),
            Err(e) => ui.error(e.to_string()),
        },
        "daily.open" => daily(s, ui),
        "note.save" => save_now(s, ui),
        "source.toggle" => toggle_source(ui),
        "search.open" => {
            show(Panel::Search);
            bridge::focus_search();
        }
        "vault.switch" => ui.modal.set(Modal::Vaults),
        "settings.open" => ui.modal.set(Modal::Settings(Section::General)),
        "settings.ai" => ui.modal.set(Modal::Settings(Section::Ai)),
        "bookmark.toggle" => toggle_bookmark(s, ui),
        "pane.backlinks" => show(Panel::Backlinks),
        "pane.outgoing" => show(Panel::Outgoing),
        "pane.mentions" => show(Panel::Mentions),
        "pane.outline" => show(Panel::Outline),
        "pane.tags" => show(Panel::Tags),
        "pane.bookmarks" => show(Panel::Bookmarks),
        "pane.history" => show(Panel::History),
        "pane.research" => show(Panel::Research),
        "research.library" => research::open_tab(s, ui, crate::state::ResearchTab::Library),
        "research.claims" => research::open_tab(s, ui, crate::state::ResearchTab::Claims),
        "research.bridges" => research::open_tab(s, ui, crate::state::ResearchTab::Bridges),
        "research.import" => ui.modal.set(Modal::Import(crate::state::ImportTab::File)),
        "report.new" => ui.modal.set(Modal::NewReport),
        "dataview.convert" => match s.app.plan_dataview(false) {
            Ok(plan) => research::review(ui, plan),
            Err(e) => ui.toast(format!("Dataview: {e}"), true),
        },
        "research.lookup" => ui.modal.set(Modal::Import(crate::state::ImportTab::Lookup)),
        "research.types" => research::add_types(s, ui),
        "tab.close" => with_layout(s, ui, Layout::close_current),
        "tab.next" => with_layout(s, ui, |l| l.cycle(false)),
        "tab.prev" => with_layout(s, ui, |l| l.cycle(true)),
        "split.right" => with_layout(s, ui, |l| l.split(Direction::Right)),
        "split.down" => with_layout(s, ui, |l| l.split(Direction::Down)),
        "pane.next" => with_layout(s, ui, Layout::focus_next),
        "pane.close" => with_layout(s, ui, Layout::close_pane),
        "tabs.stack" => with_layout(s, ui, Layout::toggle_stacked),
        "workspace.manage" => ui.modal.set(Modal::Workspaces),
        "graph.open" => open_in_tab(s, ui, GRAPH_TAB),
        "agent.open" => show(Panel::Agent),
        "view.zoom_in" => look::step_zoom(ui, true),
        "view.zoom_out" => look::step_zoom(ui, false),
        "view.zoom_reset" => look::set_zoom(ui, 1.0),
        "sidebar.toggle" => look::toggle_side(ui, monk_app::appearance::Which::Sidebar),
        "panel.toggle" => look::toggle_side(ui, monk_app::appearance::Which::Panel),
        "theme.mode" => look::cycle_mode(ui),
        "theme.browse" => ui.modal.set(Modal::Themes),
        "github.accounts" => {
            github::refresh(s, ui);
            ui.modal.set(Modal::Github);
        }
        "terminal.toggle" => terminal::toggle_panel(s, ui),
        "terminal.new" => terminal::new_terminal(s, ui, None),
        "terminal.agent" => terminal::new_agent(s, ui),
        "terminal.worktree" => {
            if s.app.is_project() {
                let mut p = ui.term_panel;
                p.write().open = true;
                ui.toast(
                    "Name the worktree with the branch button in the terminal panel.",
                    false,
                );
            } else {
                ui.error("Worktrees are for projects; in a vault, the reviewed agent asks before each change.");
            }
        }
        "terminal.kill" => match terminal::current(ui) {
            Some(id) => terminal::kill(s, ui, id),
            None => ui.toast("No terminal is shown.", false),
        },
        "terminal.to_editor" => match terminal::current(ui) {
            Some(id) => terminal::to_editor(s, ui, id),
            None => ui.toast("No terminal is shown.", false),
        },
        "terminal.attention" => terminal::next_attention(s, ui),
        "settings.appearance" => ui.modal.set(Modal::Settings(Section::Appearance)),
        "snippets.reload" => {
            reload_snippets(s, ui);
            ui.toast("CSS snippets reloaded", false);
        }
        "note.random" => {
            let here = ui.view.peek().path().map(str::to_owned);
            match s.app.random_note(here.as_deref()) {
                Some(p) => open(s, ui, &p),
                None => ui.error("The vault has no notes."),
            }
        }
        other => ui.error(format!("unknown command {other}")),
    }
}

/// Show line `line` (from 1) of the open note: its block opens for
/// editing (which scrolls it into view), or the caret goes there in
/// source mode.
pub(crate) fn goto_line(mut ui: Ui, line: usize) {
    let Some(note) = ui.note() else { return };
    let at = note
        .text
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>()
        .min(note.text.len());
    if *ui.source.peek() {
        if let Some((_, src)) = &mut *ui.source_doc.write()
            && src.holds(&note.text)
        {
            src.caret_moved(at, true);
        }
        let u = monk_editor::byte_to_utf16(&note.text, at);
        bridge::select_in_editor(u, u);
        return;
    }
    if let Some(b) = blocks_of(&note.text)
        .into_iter()
        .find(|b| at >= b.from && at <= b.to)
    {
        begin_edit(ui, b.from, b.to);
    }
}

/// Bookmark the open file, or remove its bookmark.
pub(crate) fn toggle_bookmark(s: &Session, mut ui: Ui) {
    let Some(path) = ui.view.peek().path().map(str::to_owned) else {
        return ui.error("Open a note to bookmark it.");
    };
    match s.app.toggle_bookmark(&path) {
        Ok(on) => {
            ui.rev.with_mut(|r| *r += 1);
            ui.toast(
                if on {
                    format!("Bookmarked {path}")
                } else {
                    format!("Removed the bookmark of {path}")
                },
                false,
            );
        }
        Err(e) => ui.error(e.to_string()),
    }
}

/// Put back a saved version of `path` (a reviewed, hash-checked patch).
/// Unsaved edits are saved first, so they go to the history too.
pub(crate) fn restore_version(s: &Session, ui: Ui, path: &str, hash: &str) {
    if !settle(s, ui) {
        return;
    }
    match s.app.restore_version(path, hash) {
        Ok(Applied::Written) => {
            ui.toast(format!("Restored {path}"), false);
            show(s, ui, path);
        }
        Ok(Applied::Skipped(why)) => ui.error(format!("Not restored: {why}")),
        Err(e) => ui.error(e.to_string()),
    }
}

/// Change the table block that starts at `from` in the open note with
/// `edit`, and write it back if anything changed.
pub(crate) fn edit_table(s: &Session, ui: Ui, from: usize, edit: impl FnOnce(&mut Table)) {
    let Some(note) = ui.note() else { return };
    let Some(block) = blocks_of(&note.text)
        .into_iter()
        .find(|b| b.from == from && b.kind == BlockType::Table)
    else {
        return;
    };
    let Some(mut table) = Table::parse(block.text(&note.text)) else {
        return;
    };
    edit(&mut table);
    if let Some(change) = table.change(&block) {
        apply_change(s, ui, &change);
    }
}

/// Set property `key` of the open note: written into its text like any
/// edit, so the save stays hash-checked and undo sees it.
pub(crate) fn set_property(s: &Session, ui: Ui, key: &str, value: &serde_json::Value) {
    let Some(note) = ui.note() else { return };
    let new = monk_app::props::with_property(&note.text, key, value);
    if new != note.text {
        end_edit(ui);
        apply_change(s, ui, &monk_editor::minimal_change(&note.text, &new));
    }
}

/// Vault files shared with the page for `<audio>`, `<video>` and
/// `<object>`, served by the `monkfile` protocol (see `main.rs`).
pub(crate) static ASSETS: std::sync::LazyLock<monk_app::assets::Assets> =
    std::sync::LazyLock::new(monk_app::assets::Assets::new);

/// Where the webview sends `monkfile` requests: a custom scheme, except on
/// Windows and Android, where custom protocols are served on a special
/// http(s) host.
#[cfg(target_os = "windows")]
pub const ASSET_ORIGIN: &str = "http://monkfile.localhost";
#[cfg(target_os = "android")]
pub const ASSET_ORIGIN: &str = "https://monkfile.localhost";

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub(crate) const ASSET_ORIGIN: &str = "monkfile://localhost";

/// [`ASSET_ORIGIN`] as a CSP source.
#[cfg(any(target_os = "windows", target_os = "android"))]
pub const ASSET_SOURCE: &str = ASSET_ORIGIN;

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub(crate) const ASSET_SOURCE: &str = "monkfile:";

/// A URL the page can play a vault file from.
pub(crate) fn asset_url(s: &Session, path: &str) -> Option<String> {
    let file = s.app.asset_path(path).ok()?;
    Some(format!("{ASSET_ORIGIN}{}", ASSETS.share(file)))
}

/// `title` may name a folder: `Ideas/Rust UI` creates `Rust UI.md` in
/// `Ideas/`.
pub(crate) fn new_note(s: &Session, ui: Ui, title: &str) {
    let (folder, name) = title.rsplit_once('/').unwrap_or(("", title));
    match s.app.create_note(folder.trim(), name, None, &Map::new()) {
        Ok(doc) => {
            refresh_lists(s, ui);
            open(s, ui, &doc.path);
            append_block(s, ui);
        }
        Err(e) => ui.error(format!("cannot create {title}: {e}")),
    }
}

pub(crate) fn daily(s: &Session, ui: Ui) {
    match s.app.daily(None) {
        Ok(doc) => {
            refresh_lists(s, ui);
            open(s, ui, &doc.path);
        }
        Err(e) => ui.error(format!("cannot open today's note: {e}")),
    }
}

pub(crate) fn capture(s: &Session, ui: Ui, text: &str) -> bool {
    match s.app.capture(text) {
        Ok(out) => {
            refresh_lists(s, ui);
            let verb = if out.created {
                "Captured to"
            } else {
                "Added to"
            };
            ui.toast(format!("{verb} {}", out.path), false);
            true
        }
        Err(e) => {
            ui.error(e.to_string());
            false
        }
    }
}

/// The vault changed on disk (our own saves included).
pub(crate) fn on_changes(s: &Session, mut ui: Ui, changes: &Changes) {
    IMAGES.with_borrow_mut(HashMap::clear);
    lsp::on_disk(s, ui, &changes.paths);
    refresh_lists(s, ui);
    ui.rev.with_mut(|r| *r += 1);
    drop_gone_tabs(s, ui, changes);
    let open_path = ui.view.peek().path().map(str::to_owned);
    let Some(path) = open_path.filter(|p| changes.paths.contains(p)) else {
        return;
    };
    let code = monk_vault::is_text_name(std::path::Path::new(&path));
    match ext_of(&path).as_str() {
        ext if ext == "md" || (code && ext != "base" && ext != "canvas") => {
            let Some(note) = ui.note() else { return };
            let current = s.app.read(&path).ok();
            if current.as_ref().is_some_and(|d| d.hash == note.hash) {
                return; // our own save
            }
            let status = ui.status.peek().clone();
            match (&status, current) {
                (Status::Saved, Some(doc)) => {
                    ui.edit.set(None);
                    // A new source textarea for the new text.
                    ui.source_gen.with_mut(|g| *g += 1);
                    ui.view.set(View::Note(NoteDoc {
                        path: doc.path,
                        text: doc.text,
                        hash: doc.hash,
                    }));
                    if code {
                        code::opened(s, ui);
                    }
                }
                (Status::Saved, None) => ui.status.set(Status::Conflict { current: None }),
                (_, doc) => ui.status.set(Status::Conflict {
                    current: doc.map(|d| d.hash),
                }),
            }
        }
        "canvas" => {
            let ours = match &*ui.view.peek() {
                View::Canvas(doc) => Some(doc.hash.clone()),
                _ => None,
            };
            if let Some(ours) = ours
                && let Ok(doc) = s.app.canvas(&path)
                && doc.hash != ours
            {
                ui.view.set(View::Canvas(doc));
            }
        }
        "base" => {
            let shown = match &*ui.view.peek() {
                View::Base { view, .. } => Some(view.clone()),
                _ => None,
            };
            if let Some(view) = shown {
                let result = s
                    .app
                    .base(&path, view.as_deref())
                    .map_err(|e| e.to_string());
                ui.view.set(View::Base { path, view, result });
            }
        }
        _ => {}
    }
}

/// Change the open canvas with `edit` (which says whether it changed
/// anything) and save it, hash-checked. If the file changed on disk in
/// the meantime, the disk version is loaded instead and nothing is lost
/// but this edit.
pub(crate) fn canvas_edit(s: &Session, mut ui: Ui, edit: impl FnOnce(&mut Canvas) -> bool) {
    let View::Canvas(mut doc) = ui.view.peek().clone() else {
        return;
    };
    if !edit(&mut doc.canvas) {
        return;
    }
    match s.app.save_canvas(&doc) {
        Ok(Saved::Written { hash }) => {
            doc.hash = hash;
            ui.view.set(View::Canvas(doc));
        }
        Ok(Saved::Conflict { .. }) => {
            ui.error(format!(
                "{} changed on disk; reloaded it, try again",
                doc.path
            ));
            show(s, ui, &doc.path);
        }
        Err(e) => ui.error(format!("cannot save {}: {e}", doc.path)),
    }
}

/// Read the snippets that are on again, after a toggle or an edit.
pub(crate) fn reload_snippets(s: &Session, mut ui: Ui) {
    ui.css.set(s.app.snippet_css());
}

/// A seed for new canvas ids: the clock, so two edits never share one.
pub(crate) fn id_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Tabs of files deleted or moved away close, except the shown one: a
/// note deleted under its editor stays, to be saved again or let go.
fn drop_gone_tabs(s: &Session, mut ui: Ui, changes: &Changes) {
    let gone: Vec<&String> = {
        let files = ui.files.peek();
        let layout = ui.layout.peek();
        changes
            .paths
            .iter()
            .filter(|p| layout.panes.iter().any(|pane| pane.tabs.contains(p)))
            .filter(|p| !files.iter().any(|f| &f.path == *p))
            .collect()
    };
    if gone.is_empty() {
        return;
    }
    let shown = ui.view.peek().tab().map(str::to_owned);
    let mut layout = ui.layout.peek().clone();
    layout.retain(|p| shown.as_deref() == Some(p) || !gone.iter().any(|g| g.as_str() == p));
    _ = s.app.save_layout(&layout);
    ui.layout.set(layout);
}

/// Conflict: drop our changes and load what is on disk.
pub(crate) fn reload(s: &Session, mut ui: Ui) {
    let Some(path) = ui.view.peek().path().map(str::to_owned) else {
        return;
    };
    ui.status.set(Status::Saved);
    show(s, ui, &path);
}

/// Conflict: write our text over what is on disk.
pub(crate) fn overwrite(s: &Session, mut ui: Ui) {
    let Some(note) = ui.note() else { return };
    let Status::Conflict { current } = ui.status.peek().clone() else {
        return;
    };
    match s.app.save(&note.path, current.as_deref(), &note.text) {
        Ok(Saved::Written { hash }) => {
            if let View::Note(n) = &mut *ui.view.write() {
                n.hash = hash;
            }
            ui.status.set(Status::Saved);
        }
        Ok(Saved::Conflict { current }) => ui.status.set(Status::Conflict { current }),
        Err(e) => ui.error(format!("cannot save {}: {e}", note.path)),
    }
}

// ---------------------------------------------------------------- completion
