//! Small line icons, drawn inline as SVG in the text colour (the page
//! loads no icon font or image). 24-unit grid, stroked by `.icon` in the
//! stylesheet.

use dioxus::prelude::*;

/// The path of icon `name`; an unknown name draws nothing.
pub(crate) fn path(name: &str) -> &'static str {
    match name {
        "search" => "M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14z M16.5 16.5L21 21",
        "plus" => "M12 5v14 M5 12h14",
        "today" => "M4 6h16v14H4z M4 10h16 M8 3v4 M16 3v4 M9 14h2v2H9z",
        "graph" => {
            "M8.5 6a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0z M20.5 8a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0z \
                    M12.5 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0z M8.4 6.4L15.6 7.6 M7 8.3L9.4 15.6 M16.6 10.1L11.6 16.1"
        }
        "command" => "M4 5h16v14H4z M8 10l3 2-3 2 M13 14h4",
        "settings" => {
            "M4 7h7 M17 7h3 M4 17h3 M13 17h7 M16 7a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0z \
                       M12 17a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0z"
        }
        "palette" => {
            "M12 3a9 9 0 1 0 0 18c1.2 0 2-.8 2-1.8 0-1.3-1.1-1.7-1.1-2.9 0-1 .8-1.6 1.8-1.6H17a4 4 0 0 0 4-4 \
                      C21 6.4 17 3 12 3z M7.5 11.5h.01 M10 7.5h.01 M14.5 7.5h.01"
        }
        "updown" => "M8 9l4-4 4 4 M8 15l4 4 4-4",
        "sidebar-left" => "M4 5h16v14H4z M9 5v14",
        "sidebar-right" => "M4 5h16v14H4z M15 5v14",
        "chevron-down" => "M6 9l6 6 6-6",
        "half" => "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z M12 3v18",
        "library" => "M5 4h3v16H5z M10 4h3v16h-3z M15.2 4.6l2.9-.8 3.6 15.5-2.9.8z",
        "scale" => "M12 4v16 M7 20h10 M5 8h14 M5 8l-3 7h6z M19 8l-3 7h6z",
        "bridge" => "M3 17h18 M3 11h18 M5 11v6 M19 11v6 M5 11c2-4 12-4 14 0 M10 11v6 M14 11v6",
        "terminal" => "M4 5h16v14H4z M7 9l3 3-3 3 M12 15h5",
        "agent" => {
            "M12 3l1.8 4.6L18.5 9l-4.7 1.6L12 15l-1.8-4.4L5.5 9l4.7-1.4z M18 15l.9 2.1L21 18l-2.1.9L18 21l-.9-2.1L15 18l2.1-.9z"
        }
        "branch" => {
            "M7 4v10 M7 14a3 3 0 1 0 0 6a3 3 0 1 0 0-6z M17 4a3 3 0 1 0 0 6a3 3 0 1 0 0-6z M17 10c0 4-10 2-10 6"
        }
        "close" => "M6 6l12 12 M18 6L6 18",
        "maximize" => "M5 15v4h4 M19 9V5h-4 M5 19l6-6 M19 5l-6 6",
        "restore" => "M10 4v6H4 M14 20v-6h6 M4 4l6 6 M20 20l-6-6",
        "to-editor" => "M4 5h16v14H4z M4 9h16 M12 13v4 M10 15l2-2 2 2",
        _ => "",
    }
}

/// Monk's symbol, a complete circle with its graph inside, in one colour:
/// the shapes of `docs/brand/monk-glyph-mono.svg`. It takes the text colour,
/// which the stylesheet sets to the theme's accent (`.monk-mark`).
/// Decorative: the heading beside it names the app.
#[component]
pub(crate) fn MonkMark() -> Element {
    rsx! {
        svg { class: "monk-mark", view_box: "44 44 168 168", "aria-hidden": "true",
            circle { class: "monk-mark-ring", cx: "128", cy: "128", r: "68" }
            path { class: "monk-mark-graph", d: "M 128 96 L 155.71 144 L 100.29 144 Z" }
            circle { cx: "128", cy: "96", r: "11" }
            circle { cx: "155.71", cy: "144", r: "11" }
            circle { cx: "100.29", cy: "144", r: "11" }
        }
    }
}

/// Icon `name`, hidden from screen readers (the button beside it is named).
#[component]
pub(crate) fn Icon(name: &'static str, #[props(default)] class: &'static str) -> Element {
    let class = if class.is_empty() {
        "icon".to_owned()
    } else {
        format!("icon {class}")
    };
    rsx! {
        svg { class, view_box: "0 0 24 24", "aria-hidden": "true",
            path { d: path(name) }
        }
    }
}
