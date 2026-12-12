//! The note editor: blocks rendered in place (live preview), the block you
//! click turns into its Markdown source. Handles beside every block drag it
//! elsewhere or open its menu (turn into, duplicate, move, delete).

use dioxus::prelude::*;
use monk_editor::Block;
use monk_editor::blocks::{BlockType, blocks_of, frontmatter_end, move_block};
use monk_editor::path::base_name;
use monk_editor::render::{render_at, render_block};
use monk_editor::table::{Cell, Table};

use monk_app::props::{Field, parse_input};
use monk_core::PropType;

use crate::actions;
use crate::session::Session;
use crate::state::{Modal, Ui, View};
use crate::ui::markdown::{self, Cx};
use monk_editor::vim::Mode as VimMode;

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

    if ui.infographic.read().as_deref() == Some(path.as_str()) {
        return rsx! {
            div { class: "editor",
                div { class: "note-head",
                    h1 { class: "note-title", "{title}" }
                }
                crate::ui::reports::ReportBanner { path: path.clone() }
                crate::ui::reports::InfographicView { path: path.clone() }
            }
        };
    }
    if *ui.source.read() {
        return rsx! {
            div { class: "editor",
                div { class: "note-head",
                    h1 { class: "note-title", "{title}" }
                    button { class: "link-button", title: "Ctrl+E", onclick: move |_| actions::toggle_source(ui), "Live preview" }
                }
                SourceEditor { key: "{path}:{ui.source_gen}", text }
            }
        };
    }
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
            div { class: "note-head",
                h1 { class: "note-title", "{title}" }
                button { class: "link-button", title: "Ctrl+E", onclick: move |_| actions::toggle_source(ui), "Source" }
            }
            crate::ui::reports::ReportBanner { path: path.clone() }
            if show_fm {
                FrontmatterBox { end: fm_end }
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

/// The note's properties, each with a field for its type. A change is
/// written into the note's text (and saved like any edit); "Edit YAML"
/// opens the frontmatter as source.
#[component]
fn FrontmatterBox(end: usize) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let Some(note) = ui.note() else {
        return rsx! {};
    };
    let fields = s.app.property_fields(&note.path, &note.text);
    let mut new_key = use_signal(String::new);
    let s_add = s.clone();
    rsx! {
        div { class: "properties",
            for f in fields {
                PropertyField { key: "{f.key}:{f.text}:{f.checked}", field: f }
            }
            div { class: "property property-add",
                input {
                    class: "property-key-input",
                    placeholder: "Add a property",
                    "aria-label": "New property name",
                    initial_value: "",
                    oninput: move |e| new_key.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            let key = new_key.peek().trim().to_owned();
                            if !key.is_empty() {
                                actions::set_property(&s_add, ui, &key, &serde_json::Value::Null);
                            }
                        }
                    },
                }
                button {
                    class: "link-button",
                    onclick: move |_| actions::begin_edit(ui, 0, end.saturating_sub(1)),
                    "Edit YAML"
                }
            }
        }
    }
}

/// One property: its name, type and a field for the type. Fields are
/// uncontrolled; a change is parsed for the type and written on commit
/// (change event), a value that does not fit is refused with a message.
#[component]
fn PropertyField(field: Field) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut typed = use_signal(|| field.text.clone());
    let key = field.key.clone();
    let ty = field.ty;
    let list_id = format!(
        "prop-{}",
        field.key.replace(|c: char| !c.is_alphanumeric(), "-")
    );
    let suggestions = match ty {
        PropType::Text
        | PropType::Multitext
        | PropType::Tags
        | PropType::Aliases
        | PropType::Link => s.app.property_suggestions(&key, ty, &typed.read(), 30),
        _ => Vec::new(),
    };
    let commit = {
        let (s, key) = (s.clone(), key.clone());
        move |text: String| match parse_input(ty, &text) {
            Ok(value) => actions::set_property(&s, ui, &key, &value),
            Err(e) => ui.error(format!("{key}: {e}")),
        }
    };
    let input_type = match ty {
        PropType::Number => "number",
        PropType::Date => "date",
        PropType::Datetime => "datetime-local",
        _ => "text",
    };
    let class = if field.valid {
        "property"
    } else {
        "property invalid"
    };
    let title = if field.valid {
        String::new()
    } else {
        format!("Not a valid {ty}")
    };
    rsx! {
        div { class, title: "{title}",
            span { class: "property-key", "{field.key}" }
            span { class: "property-type", "{ty}" }
            if ty == PropType::Checkbox {
                input {
                    r#type: "checkbox",
                    class: "property-check",
                    "aria-label": "{field.key}",
                    initial_checked: field.checked,
                    onchange: move |e| {
                        let on = e.checked();
                        actions::set_property(&s, ui, &key, &serde_json::Value::Bool(on));
                    },
                }
            } else {
                input {
                    r#type: input_type,
                    class: "property-input",
                    "aria-label": "{field.key}",
                    list: "{list_id}",
                    initial_value: "{field.text}",
                    oninput: move |e| typed.set(e.value()),
                    onchange: {
                        let commit = commit.clone();
                        move |e: Event<FormData>| commit(e.value())
                    },
                }
                if !suggestions.is_empty() {
                    datalist { id: "{list_id}",
                        for o in suggestions {
                            option { value: "{o}" }
                        }
                    }
                }
            }
        }
    }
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
            if block.kind == BlockType::Table && Table::parse(block.text(&text)).is_some() {
                TableGrid { block, text: text.clone(), cx: cx.clone() }
            } else {
                div {
                    class: "block-body",
                    onclick: move |_| actions::begin_edit(ui, block.from, block.to),
                    {markdown::nodes(&nodes, &cx)}
                }
            }
        }
    }
}

/// Whole-note source mode: the note as one textarea, saved like any edit
/// (hash-checked). Undo and Vim run on `monk_editor::source` (the editor
/// engine); with `[app] vim`, keys go through Vim first.
#[component]
fn SourceEditor(text: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let vim = s.app.config().app.vim;
    let mode = ui
        .source_doc
        .read()
        .as_ref()
        .and_then(|(_, src)| src.vim_mode())
        .unwrap_or_default();
    let mode = match mode {
        VimMode::Normal => "NORMAL",
        VimMode::Insert => "INSERT",
        VimMode::Visual { line: false, .. } => "VISUAL",
        VimMode::Visual { line: true, .. } => "VISUAL LINE",
    };
    let (s_mount, s_in, s_key, s_caret) = (s.clone(), s.clone(), s.clone(), s.clone());
    rsx! {
        div { class: "source-wrap",
            textarea {
                class: if vim && mode != "INSERT" { "edit source vim-normal" } else { "edit source" },
                "aria-label": "Note source",
                initial_value: "{text}",
                spellcheck: "true",
                onmounted: move |e| {
                    let s = s_mount.clone();
                    async move {
                        _ = e.set_focus(true).await;
                        actions::source_mounted(&s, ui);
                    }
                },
                oninput: move |e| actions::source_input(&s_in, ui, &e.value()),
                onkeydown: move |e| actions::source_key(&s_key, ui, &e),
            }
            input {
                class: "caret-report",
                r#type: "text",
                hidden: true,
                "aria-hidden": "true",
                tabindex: "-1",
                oninput: move |e| actions::caret_report(&s_caret, ui, &e.value()),
            }
            if vim {
                div { class: "vim-mode", "-- {mode} --" }
            }
            div { class: "muted source-hint", "Source mode. Ctrl+Z undo, Ctrl+Shift+Z redo, Ctrl+E for live preview." }
        }
    }
}

/// A table block as a grid: cells drawn as Markdown, the clicked cell a
/// field (Tab to the next, Enter to keep, Esc to drop the change), and a
/// toolbar for rows, columns and alignment. Every change is a table edit
/// written back by `monk_editor::table`; "Source" edits the Markdown.
#[component]
fn TableGrid(block: Block, text: String, cx: Cx) -> Element {
    let s = use_context::<Session>();
    let ui = cx.ui;
    let mut sel = use_signal(|| None::<Cell>);
    let mut typed = use_signal(String::new);
    let Some(table) = Table::parse(block.text(&text)) else {
        return rsx! {};
    };
    let from = block.from;
    let (cols, rows) = (table.columns(), table.rows.len());
    let commit = {
        let s = s.clone();
        move |at: Cell| {
            let value = typed.peek().clone();
            actions::edit_table(&s, ui, from, |t| {
                t.set_cell(at, &value);
            });
        }
    };
    let next = move |at: Cell| -> Option<Cell> {
        if at.col + 1 < cols {
            return Some(Cell {
                col: at.col + 1,
                ..at
            });
        }
        let row = match at.row {
            None => 0,
            Some(r) => r + 1,
        };
        (row < rows).then_some(Cell {
            row: Some(row),
            col: 0,
        })
    };
    let cell_view = |at: Cell, source: &str| {
        let align = table.align.get(at.col).copied().unwrap_or_default().css();
        let selected = sel() == Some(at);
        let commit = commit.clone();
        let commit_blur = commit.clone();
        let nodes = render_at(source, 0);
        let source = source.to_owned();
        let text = text.clone();
        rsx! {
            div { class: "cell", style: "text-align: {align}",
                onclick: move |e| {
                    e.stop_propagation();
                    typed.set(source.clone());
                    sel.set(Some(at));
                },
                if selected {
                    input {
                        class: "cell-input",
                        "aria-label": "Cell",
                        initial_value: "{typed.peek()}",
                        onmounted: move |e| async move {
                            _ = e.set_focus(true).await;
                        },
                        oninput: move |e| typed.set(e.value()),
                        onkeydown: move |e| match e.key() {
                            Key::Enter => {
                                e.prevent_default();
                                commit(at);
                                sel.set(None);
                            }
                            Key::Tab => {
                                e.prevent_default();
                                commit(at);
                                sel.set(next(at));
                                if let Some(n) = next(at) {
                                    let t = Table::parse(block.text(&text));
                                    typed.set(t.and_then(|t| t.cell(n).map(str::to_owned)).unwrap_or_default());
                                }
                            }
                            Key::Escape => sel.set(None),
                            _ => {}
                        },
                        onblur: move |_| {
                            if sel.peek().is_some_and(|c| c == at) {
                                commit_blur(at);
                                sel.set(None);
                            }
                        },
                    }
                } else {
                    {markdown::nodes(&nodes, &cx)}
                }
            }
        }
    };
    let col = sel().map_or(cols.saturating_sub(1), |c| c.col);
    let row = sel().and_then(|c| c.row);
    let tool =
        |label: &'static str, title: &'static str, op: fn(&mut Table, Option<usize>, usize)| {
            let s = s.clone();
            rsx! {
                button {
                    class: "link-button",
                    title,
                    onmousedown: move |e| e.prevent_default(),
                    onclick: move |e| {
                        e.stop_propagation();
                        actions::edit_table(&s, ui, from, |t| op(t, row, col));
                        sel.set(None);
                    },
                    "{label}"
                }
            }
        };
    let head: Vec<Element> = (table.header.iter().enumerate())
        .map(|(c, h)| cell_view(Cell { row: None, col: c }, h))
        .collect();
    let body: Vec<Vec<Element>> = (table.rows.iter().enumerate())
        .map(|(r, cells)| {
            (cells.iter().enumerate())
                .map(|(c, v)| {
                    cell_view(
                        Cell {
                            row: Some(r),
                            col: c,
                        },
                        v,
                    )
                })
                .collect()
        })
        .collect();
    let tools = [
        tool("+ Row", "Add a row below the selected one", |t, row, _| {
            t.insert_row(row.map_or(t.rows.len(), |r| r + 1));
        }),
        tool(
            "- Row",
            "Remove the selected row (or the last)",
            |t, row, _| {
                t.remove_row(row.unwrap_or(t.rows.len().saturating_sub(1)));
            },
        ),
        tool(
            "+ Column",
            "Add a column right of the selected one",
            |t, _, col| {
                t.insert_col(col + 1);
            },
        ),
        tool(
            "- Column",
            "Remove the selected column (or the last)",
            |t, _, col| {
                t.remove_col(col);
            },
        ),
        tool(
            "Align",
            "Step the selected column's alignment",
            |t, _, col| {
                let next = t.align.get(col).copied().unwrap_or_default().next();
                t.set_align(col, next);
            },
        ),
    ];
    rsx! {
        div { class: "block-body table-grid",
            table {
                thead {
                    tr {
                        for (c, h) in head.into_iter().enumerate() {
                            th { key: "{c}", {h} }
                        }
                    }
                }
                tbody {
                    for (r, cells) in body.into_iter().enumerate() {
                        tr { key: "{r}",
                            for (c, v) in cells.into_iter().enumerate() {
                                td { key: "{c}", {v} }
                            }
                        }
                    }
                }
            }
            div { class: "table-tools",
                {tools.into_iter()}
                button {
                    class: "link-button",
                    onclick: move |e| {
                        e.stop_propagation();
                        actions::begin_edit(ui, block.from, block.to);
                    },
                    "Source"
                }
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
