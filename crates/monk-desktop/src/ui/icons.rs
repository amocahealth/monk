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
        _ => "",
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
