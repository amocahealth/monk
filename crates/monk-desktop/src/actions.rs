//! What the UI does: every call into the app core goes through here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::DropGuard;
use std::time::Duration;

use base64::Engine as _;
use chrono::Local;
use dioxus::prelude::*;
use monk_app::Changes;
use monk_app::commands::Chord;
use monk_app::deeplink::{self, Route};
use monk_app::layout::{Direction, GRAPH_TAB, Layout};
use monk_app::recent::Recent;
use monk_app::settings::Section;
use monk_editor::blocks::{BlockType, blocks_of, frontmatter_end};
use monk_editor::path::{base_name, ext_of, is_image};
use monk_editor::slash::{self, complete_link, insert_snippet};
use monk_editor::source::{Outcome, Source};
use monk_editor::table::Table;
use monk_editor::vim::{Key as VimKey, Mode as VimMode};
use monk_editor::{Change, byte_to_utf16, fuzzy::fuzzy_filter};
use monk_vault::canvas::Canvas;
use monk_vault::{Applied, FileKind, Saved};
use serde_json::Map;

use crate::bridge;
use crate::open;
use crate::session::Session;
use crate::state::{
    Completion, CompletionAction, CompletionItem, CompletionKind, Edit, Hover, Modal, NoteDoc,
    Panel, Status, Ui, View,
};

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
fn settle(s: &Session, ui: Ui) -> bool {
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
        _ => View::Other {
            path: path.to_owned(),
        },
    };
    ui.view.set(view);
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
    let mut show = |p: Panel| ui.panel.set(p);
    match id {
        "palette.open" => ui.modal.set(Modal::Palette),
        "switcher.open" => ui.modal.set(Modal::Switcher),
        "note.new" => ui.modal.set(Modal::NewNote),
        "daily.open" => daily(s, ui),
        "note.save" => save_now(s, ui),
        "source.toggle" => toggle_source(ui),
        "search.open" => show(Panel::Search),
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

/// How long the pointer rests on a link before its preview shows, and
/// how long the preview stays after the pointer leaves (to reach it).
const HOVER_SHOW: Duration = Duration::from_millis(450);
const HOVER_HIDE: Duration = Duration::from_millis(250);

/// The pointer is on link `target`: preview it if it stays.
pub(crate) fn hover_link(mut ui: Ui, target: &str, x: f64, y: f64) {
    let generation = *ui.hover_gen.peek() + 1;
    ui.hover_gen.set(generation);
    let hover = Hover {
        target: target.to_owned(),
        x,
        y,
    };
    ui.spawn(async move {
        tokio::time::sleep(HOVER_SHOW).await;
        if *ui.hover_gen.peek() == generation {
            ui.hover.set(Some(hover));
        }
    });
}

/// The pointer left the link or the preview: hide it unless it comes back.
pub(crate) fn unhover(mut ui: Ui) {
    let generation = *ui.hover_gen.peek() + 1;
    ui.hover_gen.set(generation);
    ui.spawn(async move {
        tokio::time::sleep(HOVER_HIDE).await;
        if *ui.hover_gen.peek() == generation && ui.hover.peek().is_some() {
            ui.hover.set(None);
        }
    });
}

/// The pointer reached the preview: keep it.
pub(crate) fn keep_hover(mut ui: Ui) {
    ui.hover_gen.with_mut(|g| *g += 1);
}

/// Turn whole-note source mode on or off. Vim starts over in Normal
/// mode at the top.
pub(crate) fn toggle_source(mut ui: Ui) {
    if ui.note().is_none() {
        return;
    }
    end_edit(ui);
    let on = !*ui.source.peek();
    ui.source.set(on);
    ui.source_gen.with_mut(|g| *g += 1);
    ui.source_doc.set(None);
}

/// Milliseconds since the app started: the clock undo groups typing by.
fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Run `f` on source mode's model of the open note, made first if there
/// is none or it holds another note or other text (the note was switched
/// or reloaded): it never drifts from what is shown.
fn with_source<R>(s: &Session, mut ui: Ui, f: impl FnOnce(&mut Source) -> R) -> Option<R> {
    let note = ui.note()?;
    let mut slot = ui.source_doc.write();
    let stale = slot
        .as_ref()
        .is_none_or(|(path, src)| *path != note.path || !src.holds(&note.text));
    if stale {
        let vim = s.app.config().app.vim;
        *slot = Some((note.path.clone(), Source::new(&note.text, vim)));
    }
    slot.as_mut().map(|(_, src)| f(src))
}

/// Apply source-mode edits to the open note's text and schedule a save.
fn apply_source_edits(s: &Session, mut ui: Ui, edits: &monk_editor::engine::Edits) -> bool {
    if edits.is_empty() {
        return false;
    }
    {
        let mut view = ui.view.write();
        let View::Note(note) = &mut *view else {
            return false;
        };
        note.text = monk_editor::engine::apply_edits(&note.text, edits);
    }
    schedule_save(s, ui);
    true
}

/// Show an outcome: the note's text follows, the textarea gets the
/// change written into it (its `input` event then finds the text already
/// up to date), and the caret or selection goes where it says.
fn show_outcome(s: &Session, ui: Ui, out: Outcome) {
    let Some(old) = ui.note().map(|n| n.text) else {
        return;
    };
    apply_source_edits(s, ui, &out.edits);
    let Some(new) = ui.note().map(|n| n.text) else {
        return;
    };
    let (from, to) = out.select;
    if let Some(c) = &out.write {
        bridge::replace_in_editor(
            byte_to_utf16(&old, c.from),
            byte_to_utf16(&old, c.to),
            &c.insert,
            byte_to_utf16(&new, to),
        );
    }
    bridge::select_in_editor(byte_to_utf16(&new, from), byte_to_utf16(&new, to));
}

/// The source textarea was put on the page: focus is there; select what
/// the model says (Vim's block caret).
pub(crate) fn source_mounted(s: &Session, ui: Ui) {
    bridge::watch_caret();
    let Some((from, to)) = with_source(s, ui, |src| src.selection()) else {
        return;
    };
    let Some(text) = ui.note().map(|n| n.text) else {
        return;
    };
    bridge::select_in_editor(byte_to_utf16(&text, from), byte_to_utf16(&text, to));
}

/// The source textarea changed (typing, a paste, or a change Rust wrote
/// into it): the model and the note's text follow.
pub(crate) fn source_input(s: &Session, ui: Ui, value: &str) {
    let now = now_ms();
    if let Some(edits) = with_source(s, ui, |src| src.typed(value, now)) {
        apply_source_edits(s, ui, &edits);
    }
}

/// A caret report from the page (`m:12` after a click, `k:12` after an
/// arrow key; UTF-16 units). In Normal and Visual mode Vim owns the caret,
/// so only clicks move it there.
pub(crate) fn caret_report(s: &Session, ui: Ui, report: &str) {
    let Some((how, at)) = report.split_once(':') else {
        return;
    };
    let Ok(units) = at.parse::<usize>() else {
        return;
    };
    with_source(s, ui, |src| {
        let at = monk_editor::utf16_to_byte(&src.text(), units);
        src.caret_moved(at, how == "m");
    });
}

/// A key in the source textarea. `Mod+Z` undoes and `Mod+Shift+Z` or
/// `Mod+Y` redoes, from the model's history (the webview's own would not
/// survive the textarea being drawn again). With Vim on, keys Vim takes
/// are kept from the textarea; in Insert mode everything but Esc passes.
pub(crate) fn source_key(s: &Session, ui: Ui, e: &KeyboardEvent) {
    let m = e.modifiers();
    if m.ctrl() || m.meta() {
        let Key::Character(c) = e.key() else { return };
        let out = match (c.to_lowercase().as_str(), m.shift()) {
            ("z", false) => with_source(s, ui, Source::undo),
            ("z", true) | ("y", false) => with_source(s, ui, Source::redo),
            _ => return,
        };
        e.prevent_default();
        if let Some(out) = out {
            show_outcome(s, ui, out);
        }
        return;
    }
    if m.alt() {
        return;
    }
    let Some(mode) = with_source(s, ui, |src| src.vim_mode()).flatten() else {
        return;
    };
    let normal = mode != VimMode::Insert;
    let key = match e.key() {
        Key::Character(c) if c.chars().count() == 1 => {
            VimKey::Char(c.chars().next().unwrap_or(' '))
        }
        Key::Escape => VimKey::Esc,
        Key::Enter => VimKey::Enter,
        Key::Backspace => VimKey::Backspace,
        Key::ArrowLeft if normal => VimKey::Char('h'),
        Key::ArrowRight if normal => VimKey::Char('l'),
        Key::ArrowUp if normal => VimKey::Char('k'),
        Key::ArrowDown if normal => VimKey::Char('j'),
        _ => return,
    };
    let now = now_ms();
    match with_source(s, ui, |src| src.key(key, now)) {
        Some(Ok(Some(out))) => {
            e.prevent_default();
            show_outcome(s, ui, out);
        }
        Some(Ok(None)) | None => {}
        Some(Err(err)) => {
            e.prevent_default();
            ui.error(format!("Vim could not make that change: {err}"));
        }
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
    refresh_lists(s, ui);
    ui.rev.with_mut(|r| *r += 1);
    drop_gone_tabs(s, ui, changes);
    let open_path = ui.view.peek().path().map(str::to_owned);
    let Some(path) = open_path.filter(|p| changes.paths.contains(p)) else {
        return;
    };
    match ext_of(&path).as_str() {
        "md" => {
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

/// The agent's worker, started on first use. Its events come back on a
/// channel read in the window's root scope, so they keep arriving while
/// the panel is hidden.
fn chat(s: &Session, mut ui: Ui) -> std::rc::Rc<monk_app::chat::ChatHandle> {
    if let Some(h) = ui.chat_handle.peek().clone() {
        return h;
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = std::rc::Rc::new(s.app.start_chat(Default::default(), move |e| {
        _ = tx.send(e);
    }));
    ui.chat_handle.set(Some(handle.clone()));
    ui.spawn(async move {
        while let Some(e) = rx.recv().await {
            if matches!(e, monk_app::chat::ChatEvent::Proposal(_))
                && *ui.panel.peek() != Panel::Agent
            {
                let mut p = ui.panel;
                p.set(Panel::Agent);
                ui.toast("The agent proposes a change", false);
            }
            let mut log = ui.chat;
            log.with_mut(|l| l.apply(e));
        }
    });
    handle
}

/// Ask the agent `question`.
pub(crate) fn chat_ask(s: &Session, mut ui: Ui, question: &str) {
    let h = chat(s, ui);
    ui.chat.with_mut(|l| l.asked(question));
    if !h.ask(question) {
        ui.chat.with_mut(|l| {
            l.apply(monk_app::chat::ChatEvent::Failed(
                "The agent stopped; reopen the vault.".into(),
            ))
        });
    }
}

/// Go through the writes `monk mcp` queued.
pub(crate) fn chat_review(s: &Session, mut ui: Ui) {
    let h = chat(s, ui);
    ui.chat.with_mut(monk_app::chat::ChatLog::reviewing);
    h.review_queue();
}

/// Forget the conversation.
pub(crate) fn chat_new(mut ui: Ui) {
    if ui.chat.peek().busy {
        return ui.error("Wait for the agent to finish first.");
    }
    if let Some(h) = ui.chat_handle.peek().as_ref() {
        h.new_session();
    }
    ui.chat.set(monk_app::chat::ChatLog::default());
}

/// The AI settings or a saved key changed: the agent is made anew before
/// the next question, in a new conversation.
/// (No worker yet: nothing to do, the first question reads the settings.)
pub(crate) fn chat_reload(ui: Ui) {
    if let Some(h) = ui.chat_handle.peek().as_ref() {
        h.reload();
    }
}

/// The user's answer to a proposal.
pub(crate) fn chat_decide(mut ui: Ui, id: u64, answer: monk_app::chat::Answer) {
    let Some(h) = ui.chat_handle.peek().clone() else {
        return;
    };
    ui.chat.with_mut(|l| l.decided(id, &answer));
    h.decide(id, answer);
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

/// Work out which menu (if any) belongs at `cursor` in the open note.
pub(crate) fn complete_at(s: &Session, mut ui: Ui, cursor: usize) {
    let Some(note) = ui.note() else { return };
    let text = &note.text;
    let completion = if let Some(trigger) = slash::slash_trigger(text, cursor) {
        let mut items: Vec<CompletionItem> =
            slash::match_slash(&trigger.query, trigger.at_line_start)
                .into_iter()
                .map(|i| CompletionItem {
                    label: i.label.to_owned(),
                    detail: i.detail.to_owned(),
                    action: CompletionAction::Slash(i),
                })
                .collect();
        let q = trigger.query.to_lowercase();
        items.extend(
            s.app
                .templates()
                .into_iter()
                .filter(|t| base_name(t).to_lowercase().contains(&q))
                .map(|t| CompletionItem {
                    label: format!("Template: {}", base_name(&t)),
                    detail: t.clone(),
                    action: CompletionAction::Template(t),
                }),
        );
        Some((CompletionKind::Slash(trigger), items))
    } else if let Some((open, query)) = slash::link_trigger(text, cursor) {
        let notes = ui.notes.peek();
        let items = fuzzy_filter(
            query,
            &notes,
            |n| {
                let mut keys = vec![n.title.as_str(), n.path.as_str()];
                keys.extend(n.aliases.iter().map(String::as_str));
                keys
            },
            20,
        )
        .into_iter()
        .map(|n| CompletionItem {
            label: n.title.clone(),
            detail: n.path.clone(),
            action: CompletionAction::Link(base_name(&n.path).to_owned()),
        })
        .collect();
        Some((CompletionKind::Link { open }, items))
    } else if let Some((start, query)) = slash::tag_trigger(text, cursor)
        && !query.is_empty()
    {
        let q = query.to_lowercase();
        let items = s
            .app
            .tags()
            .into_iter()
            .filter(|(t, _)| t.to_lowercase().starts_with(&q) && t.as_str() != query)
            .take(20)
            .map(|(t, n)| CompletionItem {
                label: format!("#{t}"),
                detail: format!("{n}"),
                action: CompletionAction::Tag(t),
            })
            .collect();
        Some((CompletionKind::Tag { start }, items))
    } else {
        None
    };
    ui.completion.set(completion.and_then(|(kind, items)| {
        (!items.is_empty()).then_some(Completion {
            kind,
            cursor,
            items,
            selected: 0,
        })
    }));
}

/// Apply the menu's item `index`.
pub(crate) fn accept_completion(s: &Session, mut ui: Ui, index: usize) {
    let Some(c) = ui.completion.peek().clone() else {
        return;
    };
    let Some(item) = c.items.get(index).cloned() else {
        return;
    };
    let Some(note) = ui.note() else { return };
    let now = Local::now();
    let (today, time) = (
        now.format("%Y-%m-%d").to_string(),
        now.format("%H:%M").to_string(),
    );
    // Replace the whole word typed after the trigger, even if letters came
    // in after the menu last looked at the caret.
    let limit = ui.edit.peek().as_ref().map_or(note.text.len(), |e| e.to);
    let part = match c.kind {
        CompletionKind::Slash(_) => slash::is_slash_char,
        CompletionKind::Link { .. } => slash::is_link_char,
        CompletionKind::Tag { .. } => slash::is_tag_char,
    };
    let end = slash::word_end(&note.text, c.cursor, limit, part);
    let (change, cursor) = match (&c.kind, &item.action) {
        (CompletionKind::Slash(t), CompletionAction::Slash(i)) => {
            slash::apply_slash(t, i, end, &today, &time)
        }
        (CompletionKind::Slash(t), CompletionAction::Template(path)) => {
            let title = base_name(&note.path).to_owned();
            let body = match s.app.read(path) {
                Ok(doc) => monk_app::render_template(&doc.text, &title, &now),
                Err(e) => return ui.error(format!("cannot read {path}: {e}")),
            };
            insert_snippet(t.slash, end, &body)
        }
        (CompletionKind::Link { open }, CompletionAction::Link(target)) => {
            complete_link(&note.text, *open, end, target)
        }
        (CompletionKind::Tag { start }, CompletionAction::Tag(tag)) => {
            (Change::new(*start, end, tag.clone()), start + tag.len())
        }
        _ => return,
    };
    ui.completion.set(None);
    // The textarea holds the truth while editing (it may already have
    // letters Rust has not seen), so the change is made there, and its
    // `input` event brings the result back through `edit_region`, which
    // opens the next menu if there is one (`/link` leaves `[[`).
    let Some(edit) = ui.edit.peek().clone() else {
        return;
    };
    if change.from < edit.from || change.to > edit.to {
        return;
    }
    let region = &note.text[edit.from..edit.to];
    let (from, to) = (change.from - edit.from, change.to - edit.from);
    let expected = Change::new(from, to, change.insert.as_str()).apply(region);
    let caret = cursor - edit.from;
    bridge::replace_in_editor(
        byte_to_utf16(region, from),
        byte_to_utf16(region, to),
        &change.insert,
        byte_to_utf16(&expected, caret),
    );
    if let Some(e) = &mut *ui.edit.write() {
        e.expect = Some((expected, caret));
    }
}
