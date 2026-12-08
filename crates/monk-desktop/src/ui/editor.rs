//! The note editor: blocks rendered in place (live preview), the block you
//! click turns into its Markdown source. Handles beside every block drag it
//! elsewhere or open its menu (turn into, duplicate, move, delete).

use dioxus::prelude::*;
use monk_editor::Block;
use monk_editor::blocks::{BlockType, blocks_of, frontmatter_end, move_block};
use monk_editor::path::base_name;
use monk_editor::render::render_block;

use crate::actions;
use crate::session::Session;
use crate::state::{Modal, Ui, View};
use crate::ui::markdown::{self, Cx};

/// A drag in progress, started on a block's handle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    block: Block,
    start: (f64, f64),
    moved: bool,
    /// Drop before this block; `None` drops at the end.
    target: Option<Block>,
}

#[component]
pub fn NoteEditor() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut drag = use_signal(|| None::<Drag>);

    let (path, text) = match &*ui.view.read() {
        View::Note(n) => (n.path.clone(), n.text.clone()),
        _ => return rsx! {},
    };
    let edit = ui.edit.read().clone();
    let cx = Cx::new(s.clone(), ui);
    let fm_end = frontmatter_end(&text);
    let show_fm = fm_end > 0 && edit.as_ref().is_none_or(|e| e.from >= fm_end);
    let (before, after) = match &edit {
        Some(e) => (e.before.clone(), e.after()),
        None => (blocks_of(&text), Vec::new()),
    };
    let dragging = drag().filter(|d| d.moved);
    let title = base_name(&path).to_owned();

    let s_up = s.clone();
    let s_add = s.clone();
    rsx! {
        div {
            class: if dragging.is_some() { "editor dragging" } else { "editor" },
            onmousemove: move |e| {
                let Some(mut d) = drag() else { return };
                let p = e.client_coordinates();
                if !d.moved && (p.x - d.start.0).hypot(p.y - d.start.1) >= 4.0 {
                    d.moved = true;
                    drag.set(Some(d));
                }
            },
            onmouseup: move |e| {
                let Some(d) = drag.take() else { return };
                if d.moved {
                    drop_block(&s_up, ui, d);
                } else {
                    let p = e.client_coordinates();
                    let mut modal = ui.modal;
                    modal.set(Modal::Menu { x: p.x, y: p.y, block: d.block });
                }
            },
            onmouseleave: move |_| drag.set(None),
            h1 { class: "note-title", "{title}" }
            if show_fm {
                FrontmatterBox { source: text[..fm_end].trim_end().to_owned(), end: fm_end }
            }
            for b in before {
                BlockRow { key: "{b.from}", block: b, text: text.clone(), drag, cx: cx.clone() }
            }
            if let Some(e) = &edit {
                // A list of one, so the key counts (see `Edit::version`).
                for version in [e.version] {
                    EditArea { key: "{version}", text: text[e.from..e.to].to_owned() }
                }
            }
            for b in after {
                BlockRow { key: "{b.from}", block: b, text: text.clone(), drag, cx: cx.clone() }
            }
            div {
                class: if dragging.is_some_and(|d| d.target.is_none()) { "add-block drop-target" } else { "add-block" },
                onmouseenter: move |_| {
                    if let Some(mut d) = drag().filter(|d| d.moved) {
                        d.target = None;
                        drag.set(Some(d));
                    }
                },
                onclick: move |_| actions::append_block(&s_add, ui),
                "Click to add a block, or type / for commands"
            }
        }
    }
}

fn drop_block(s: &Session, ui: Ui, d: Drag) {
    let Some(note) = ui.note() else { return };
    let dest = d.target.map_or(note.text.len(), |t| t.from);
    if let Some(moved) = move_block(&note.text, &d.block, dest, d.target.map(|t| t.kind)) {
        actions::end_edit(ui);
        actions::apply_change(s, ui, &moved.change);
    }
}

#[component]
fn FrontmatterBox(source: String, end: usize) -> Element {
    let ui = use_context::<Ui>();
    let lines = property_rows(&source);
    rsx! {
        div {
            class: "properties",
            title: "Click to edit the properties",
            onclick: move |_| actions::begin_edit(ui, 0, end.saturating_sub(1)),
            for (k, v) in lines {
                div { class: "property",
                    span { class: "property-key", "{k}" }
                    span { class: "property-value", "{v}" }
                }
            }
        }
    }
}

/// `key: value` rows of a frontmatter block, for show. A YAML list on the
/// following lines (`- a`) joins its key's value: `a, b`.
pub fn property_rows(source: &str) -> Vec<(String, String)> {
    let unquote = |v: &str| v.trim().trim_matches(['"', '\'']).to_owned();
    let mut rows: Vec<(String, String)> = Vec::new();
    for line in source
        .lines()
        .filter(|l| !matches!(l.trim(), "---" | "..."))
    {
        let item = line.trim_start().strip_prefix("- ");
        match (item, rows.last_mut()) {
            (Some(item), Some((_, value))) if line.starts_with([' ', '-']) => {
                if !value.is_empty() {
                    value.push_str(", ");
                }
                value.push_str(&unquote(item));
            }
            _ => match line.split_once(':') {
                Some((k, v)) if !line.starts_with([' ', '-']) => {
                    rows.push((k.trim().to_owned(), unquote(v)));
                }
                _ => rows.push((String::new(), line.trim().to_owned())),
            },
        }
    }
    rows
}

#[component]
fn BlockRow(block: Block, text: String, drag: Signal<Option<Drag>>, cx: Cx) -> Element {
    let ui = cx.ui;
    let nodes = render_block(&text, &block);
    let is_target = drag().is_some_and(|d| d.moved && d.target == Some(block));
    let class = match (is_target, block.kind) {
        (true, _) => "block drop-target",
        (false, BlockType::ListItem) => "block list-item",
        (false, _) => "block",
    };
    rsx! {
        div {
            class,
            onmouseenter: move |_| {
                if let Some(mut d) = drag().filter(|d| d.moved) {
                    d.target = Some(block);
                    drag.set(Some(d));
                }
            },
            span {
                class: "handle",
                title: "Drag to move, click for options",
                "aria-label": "Block handle",
                onmousedown: move |e| {
                    e.prevent_default();
                    e.stop_propagation();
                    let p = e.client_coordinates();
                    drag.set(Some(Drag { block, start: (p.x, p.y), moved: false, target: None }));
                },
                "⠿"
            }
            div {
                class: "block-body",
                onclick: move |_| actions::begin_edit(ui, block.from, block.to),
                {markdown::nodes(&nodes, &cx)}
            }
        }
    }
}

/// The block being edited, as Markdown source, with the `/`, `[[` and `#`
/// menus under it.
#[component]
fn EditArea(text: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let rows = text.lines().count().max(1) + usize::from(text.ends_with('\n'));
    let completion = ui.completion.read().clone();

    let (s_in, s_key) = (s.clone(), s.clone());
    rsx! {
        div { class: "edit-wrap",
            textarea {
                class: "edit",
                // Uncontrolled: what the user types stays in the page, and
                // Rust's own rewrites create a new textarea (see `Edit::version`).
                initial_value: "{text}",
                rows: "{rows}",
                spellcheck: "true",
                onmounted: move |e| async move {
                    _ = e.set_focus(true).await;
                },
                oninput: move |e| {
                    actions::edit_region(&s_in, ui, &e.value());
                },
                onkeydown: move |e| on_key(&s_key, ui, e),
                onclick: move |_| {
                    let mut menu = ui.completion;
                    if menu.peek().is_some() {
                        menu.set(None);
                    }
                },
            }
            if let Some(c) = completion {
                div { class: "completion", role: "listbox",
                    for (i, item) in c.items.iter().enumerate() {
                        div {
                            key: "{i}",
                            class: if i == c.selected { "completion-item selected" } else { "completion-item" },
                            role: "option",
                            onmousedown: {
                                let s = s.clone();
                                move |e: MouseEvent| {
                                    // Keep the textarea focused.
                                    e.prevent_default();
                                    actions::accept_completion(&s, ui, i);
                                }
                            },
                            span { class: "completion-label", "{item.label}" }
                            span { class: "completion-detail", "{item.detail}" }
                        }
                    }
                }
            }
        }
    }
}

fn on_key(s: &Session, mut ui: Ui, e: KeyboardEvent) {
    let open = ui
        .completion
        .peek()
        .as_ref()
        .map(|c| (c.items.len(), c.selected));
    match (e.key(), open) {
        (Key::ArrowDown, Some((n, sel))) => {
            e.prevent_default();
            ui.completion
                .with_mut(|c| c.as_mut().map(|c| c.selected = (sel + 1) % n));
        }
        (Key::ArrowUp, Some((n, sel))) => {
            e.prevent_default();
            ui.completion
                .with_mut(|c| c.as_mut().map(|c| c.selected = (sel + n - 1) % n));
        }
        (Key::Enter | Key::Tab, Some((_, sel))) => {
            e.prevent_default();
            actions::accept_completion(s, ui, sel);
        }
        (Key::Escape, Some(_)) => {
            e.prevent_default();
            e.stop_propagation();
            ui.completion.set(None);
        }
        (Key::Escape, None) => {
            e.stop_propagation();
            actions::end_edit(ui);
        }
        // The caret moves without an input: the menu's word is no longer
        // known (see `actions::edit_region`), so the menu closes.
        (
            Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End | Key::PageUp | Key::PageDown,
            Some(_),
        ) => {
            ui.completion.set(None);
        }
        (Key::Enter, None) if e.modifiers().ctrl() || e.modifiers().meta() => {
            e.prevent_default();
            actions::end_edit(ui);
        }
        _ => {}
    }
}
