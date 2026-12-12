//! A base view's body, by its type: table (cells edit their property),
//! cards, list, board (drag a card to another column) and calendar (a
//! month grid by the view's date property). Edits go to `monk_app`.

use chrono::{Datelike, Local};
use dioxus::prelude::*;
use monk_app::views::{month_grid, shift_month};
use monk_vault::base::{BaseResult, Row};
use serde_json::Value;

use crate::actions;
use crate::session::Session;
use crate::state::Ui;

/// What a value shows as in a cell.
pub(crate) fn cell(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "✓" } else { "" }.to_owned(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| cell(Some(x)))
            .collect::<Vec<_>>()
            .join(", "),
        Some(other) => other.to_string(),
    }
}

/// A view's result as a component prop: equal only to itself, so a new
/// result always draws again.
#[derive(Clone)]
pub(crate) struct Shown(std::rc::Rc<BaseResult>);

impl PartialEq for Shown {
    fn eq(&self, other: &Shown) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The body of the view `r` ran.
pub(crate) fn base_body(r: &BaseResult, s: &Session, ui: Ui) -> Element {
    let kind = r.views.get(r.view).map_or("table", |v| v.kind.as_str());
    match kind {
        "cards" => cards(r, s, ui),
        "list" => list(r, s, ui),
        "kanban" | "board" => rsx! { Board { r: Shown(std::rc::Rc::new(r.clone())) } },
        "calendar" => rsx! { Calendar { r: Shown(std::rc::Rc::new(r.clone())) } },
        "chart" => match &r.chart {
            Some(data) => {
                let dark = monk_app::charts::dark_of(ui.appearance.read().mode);
                let out = monk_app::charts::draw(data, dark);
                rsx! { ChartFigure { out: Drawn(std::rc::Rc::new(out)) } }
            }
            None => table(r, s, ui),
        },
        _ => table(r, s, ui),
    }
}

/// A drawn chart as a component prop: equal only to itself.
#[derive(Clone)]
pub(crate) struct Drawn(pub std::rc::Rc<monk_app::charts::ChartOut>);

impl PartialEq for Drawn {
    fn eq(&self, other: &Drawn) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A chart (docs/adr/0031): its SVG as an image (a `data:` image runs
/// nothing; the SVG is rebuilt from the same allowlist as Mermaid's), its
/// warnings, and the numbers behind it on request.
#[component]
pub(crate) fn ChartFigure(out: Drawn) -> Element {
    let mut show = use_signal(|| false);
    let out = out.0;
    let img = match monk_editor::mermaid::clean_svg(&out.svg) {
        Ok(svg) => {
            use base64::Engine as _;
            let data = base64::engine::general_purpose::STANDARD.encode(svg.as_bytes());
            rsx! { img { class: "chart", src: "data:image/svg+xml;base64,{data}", alt: "{out.alt}" } }
        }
        Err(e) => rsx! { div { class: "warning", "chart: {e}" } },
    };
    let (head, rows) = out.table.clone();
    rsx! {
        figure { class: "chart-figure",
            {img}
            for w in out.warnings.iter() {
                div { class: "muted chart-note", "{w}" }
            }
            button {
                class: "link-button",
                onclick: move |e| {
                    e.stop_propagation();
                    show.toggle();
                },
                if show() { "Hide data" } else { "Show data" }
            }
            if show() {
                table { class: "chart-data",
                    thead { tr { for h in head.iter() { th { "{h}" } } } }
                    tbody {
                        for r in rows.iter() {
                            tr { for c in r.iter() { td { "{c}" } } }
                        }
                    }
                }
            }
        }
    }
}

fn count(r: &BaseResult) -> Element {
    rsx! { div { class: "muted", "{r.rows.len()} of {r.total} rows" } }
}

fn table(r: &BaseResult, s: &Session, ui: Ui) -> Element {
    rsx! {
        table {
            thead { tr { for c in r.columns.iter() { th { "{c.label}" } } } }
            tbody {
                for row in r.rows.iter() {
                    {
                        let s = s.clone();
                        let p = row.path.clone();
                        rsx! {
                            tr { key: "{row.path}", class: "row",
                                for (i, c) in r.columns.iter().enumerate() {
                                    if c.editable {
                                        td { key: "{c.key}",
                                            // The first column opens the row's note; when it
                                            // is a property to edit, a button does.
                                            if i == 0 {
                                                button {
                                                    class: "row-open link-button",
                                                    title: "Open {row.path}",
                                                    "aria-label": "Open {row.path}",
                                                    onclick: {
                                                        let (s, p) = (s.clone(), p.clone());
                                                        move |_| actions::open(&s, ui, &p)
                                                    },
                                                    "\u{2197}"
                                                }
                                            }
                                            Cell { path: row.path.clone(), column: c.key.clone(), text: cell(row.values.get(&c.key)) }
                                        }
                                    } else if i == 0 {
                                        td { key: "{c.key}", class: "open-cell",
                                            onclick: {
                                                let (s, p) = (s.clone(), p.clone());
                                                move |_| actions::open(&s, ui, &p)
                                            },
                                            "{cell(row.values.get(&c.key))}"
                                        }
                                    } else {
                                        td { key: "{c.key}", "{cell(row.values.get(&c.key))}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        {count(r)}
    }
}

/// An editable cell: its text, and a field after a click. Enter or
/// leaving the field writes it; Esc drops the change.
#[component]
fn Cell(path: String, column: String, text: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut editing = use_signal(|| false);
    let mut typed = use_signal(String::new);
    if !editing() {
        let shown = text.clone();
        return rsx! {
            div {
                class: "cell editable",
                title: "Click to edit",
                onclick: move |e| {
                    e.stop_propagation();
                    typed.set(shown.clone());
                    editing.set(true);
                },
                "{text}"
                if text.is_empty() { "\u{a0}" }
            }
        };
    }
    let commit = move || {
        if *editing.peek() {
            editing.set(false);
            if *typed.peek() != text {
                actions::base_cell(&s, ui, &path, &column, &typed.peek());
            }
        }
    };
    let mut commit_key = commit.clone();
    let mut commit_blur = commit;
    rsx! {
        input {
            class: "cell-input",
            "aria-label": "Cell",
            initial_value: "{typed.peek()}",
            onmounted: move |e| async move { _ = e.set_focus(true).await; },
            onclick: move |e| e.stop_propagation(),
            oninput: move |e| typed.set(e.value()),
            onkeydown: move |e| match e.key() {
                Key::Enter => commit_key(),
                Key::Escape => editing.set(false),
                _ => {}
            },
            onblur: move |_| commit_blur(),
        }
    }
}

/// A card's cover: the image property's file, as a `data:` URL.
fn cover(row: &Row, key: Option<&str>, s: &Session, ui: Ui) -> Option<String> {
    let value = row.values.get(key?)?;
    let target = match value {
        Value::String(t) => t.clone(),
        Value::Array(a) => a.first()?.as_str()?.to_owned(),
        _ => return None,
    };
    let target = target
        .trim()
        .trim_start_matches("![[")
        .trim_start_matches("[[")
        .trim_end_matches("]]");
    let target = target.split('|').next().unwrap_or(target);
    actions::image_url(s, ui, target)
}

fn cards(r: &BaseResult, s: &Session, ui: Ui) -> Element {
    let image = r.views.get(r.view).and_then(|v| v.image.clone());
    rsx! {
        div { class: "cards",
            for row in r.rows.iter() {
                {
                    let s2 = s.clone();
                    let p = row.path.clone();
                    let img = cover(row, image.as_deref(), s, ui);
                    rsx! {
                        div { key: "{row.path}", class: "card", onclick: move |_| actions::open(&s2, ui, &p),
                            if let Some(url) = img {
                                img { class: "card-cover", src: "{url}", alt: "" }
                            }
                            div { class: "card-title", "{row.title}" }
                            for c in r.columns.iter().filter(|c| c.key != "file.name") {
                                {
                                    let v = cell(row.values.get(&c.key));
                                    rsx! {
                                        if !v.is_empty() {
                                            div { key: "{c.key}", class: "card-field", span { class: "muted", "{c.label} " } "{v}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        {count(r)}
    }
}

fn list(r: &BaseResult, s: &Session, ui: Ui) -> Element {
    rsx! {
        ul { class: "base-list",
            for row in r.rows.iter() {
                {
                    let s = s.clone();
                    let p = row.path.clone();
                    let rest: Vec<String> = r
                        .columns
                        .iter()
                        .filter(|c| c.key != "file.name")
                        .map(|c| cell(row.values.get(&c.key)))
                        .filter(|v| !v.is_empty())
                        .collect();
                    let rest = rest.join(" · ");
                    rsx! {
                        li { key: "{row.path}", onclick: move |_| actions::open(&s, ui, &p),
                            span { class: "card-title", "{row.title}" }
                            if !rest.is_empty() {
                                span { class: "muted", "  {rest}" }
                            }
                        }
                    }
                }
            }
        }
        {count(r)}
    }
}

/// Columns by the view's group property. Dragging a card to another
/// column sets that property on its note, and nothing else.
#[component]
fn Board(r: Shown) -> Element {
    let r = &*r.0;
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let mut dragged = use_signal(|| None::<String>);
    let group_by = r
        .views
        .get(r.view)
        .and_then(|v| v.group_by.as_ref())
        .map(|g| g.property.clone());
    let Some(group_by) = group_by else {
        return rsx! { div { class: "warning", "This board has no groupBy property." } };
    };
    rsx! {
        div { class: "board",
            for g in r.groups.iter() {
                {
                    let (s, key, value) = (s.clone(), group_by.clone(), g.value.clone());
                    rsx! {
                        div {
                            key: "{g.label}",
                            class: "board-column",
                            ondragover: move |e| e.prevent_default(),
                            ondrop: move |e| {
                                e.prevent_default();
                                if let Some(path) = dragged.take() {
                                    actions::move_card(&s, ui, &path, &key, &value);
                                }
                            },
                            div { class: "board-title", "{g.label} " span { class: "muted", "{g.rows.len()}" } }
                            for &i in g.rows.iter() {
                                {
                                    let row = &r.rows[i];
                                    let (path, open_path) = (row.path.clone(), row.path.clone());
                                    let s = s.clone();
                                    let fields: Vec<String> = r
                                        .columns
                                        .iter()
                                        .filter(|c| c.key != "file.name" && c.key != group_by)
                                        .map(|c| cell(row.values.get(&c.key)))
                                        .filter(|v| !v.is_empty())
                                        .collect();
                                    let fields = fields.join(" · ");
                                    rsx! {
                                        div {
                                            key: "{row.path}",
                                            class: "card",
                                            draggable: "true",
                                            ondragstart: move |_| dragged.set(Some(path.clone())),
                                            onclick: move |_| actions::open(&s, ui, &open_path),
                                            div { class: "card-title", "{row.title}" }
                                            if !fields.is_empty() {
                                                div { class: "card-field muted", "{fields}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A month of the view's dated rows, Monday first, with the undated ones
/// under it.
#[component]
fn Calendar(r: Shown) -> Element {
    let r = &*r.0;
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let today = Local::now().date_naive();
    let start = r
        .days
        .iter()
        .filter_map(|d| chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d").ok())
        .find(|d| d.year() == today.year() && d.month() == today.month())
        .or_else(|| {
            r.days
                .last()
                .and_then(|d| chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d").ok())
        })
        .unwrap_or(today);
    let mut month = use_signal(|| (start.year(), start.month()));
    let (year, m) = month();
    let title = chrono::NaiveDate::from_ymd_opt(year, m, 1)
        .map(|d| d.format("%B %Y").to_string())
        .unwrap_or_default();
    let weeks = month_grid(year, m);
    rsx! {
        div { class: "calendar",
            div { class: "calendar-head",
                button { class: "link-button", onclick: move |_| month.set(shift_month(year, m, -1)), "‹" }
                span { class: "calendar-title", "{title}" }
                button { class: "link-button", onclick: move |_| month.set(shift_month(year, m, 1)), "›" }
            }
            table { class: "calendar-grid",
                thead { tr { for d in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] { th { "{d}" } } } }
                tbody {
                    for (w, week) in weeks.into_iter().enumerate() {
                        tr { key: "{w}",
                            for (i, day) in week.into_iter().enumerate() {
                                match day {
                                    None => rsx! { td { key: "{i}", class: "off" } },
                                    Some(d) => {
                                        let iso = d.format("%Y-%m-%d").to_string();
                                        let rows: Vec<&Row> = r
                                            .days
                                            .iter()
                                            .find(|x| x.date == iso)
                                            .map(|x| x.rows.iter().map(|&i| &r.rows[i]).collect())
                                            .unwrap_or_default();
                                        let class = if d == today { "day today" } else { "day" };
                                        rsx! {
                                            td { key: "{i}", class,
                                                div { class: "day-number", "{d.day()}" }
                                                for row in rows {
                                                    {
                                                        let s = s.clone();
                                                        let p = row.path.clone();
                                                        rsx! {
                                                            div { key: "{row.path}", class: "day-item", onclick: move |_| actions::open(&s, ui, &p), "{row.title}" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !r.undated.is_empty() {
                div { class: "muted", "No date:" }
                for &i in r.undated.iter() {
                    {
                        let s = s.clone();
                        let p = r.rows[i].path.clone();
                        rsx! { div { key: "{p}", class: "day-item", onclick: move |_| actions::open(&s, ui, &p), "{r.rows[i].title}" } }
                    }
                }
            }
        }
    }
}
