//! Draw `monk_editor::render` trees. Every string from a note goes into a
//! text node; nothing is ever inserted as HTML.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use monk_editor::blocks::toggle_task;
use monk_editor::path::{base_name, is_image};
use monk_editor::render::{Inline, Item, Node};

use crate::actions;
use crate::session::Session;
use crate::state::{Panel, Ui};

/// What rendering needs besides the tree.
#[derive(Clone)]
pub struct Cx {
    pub s: Session,
    pub ui: Ui,
    /// Lower-cased names a `[[link]]` can use (titles, file names, aliases,
    /// paths), to style unresolved links.
    pub known: Rc<HashSet<String>>,
}

impl PartialEq for Cx {
    fn eq(&self, other: &Cx) -> bool {
        self.s == other.s && self.ui == other.ui && Rc::ptr_eq(&self.known, &other.known)
    }
}

impl Cx {
    pub fn new(s: Session, ui: Ui) -> Cx {
        let known = ui
            .notes
            .read()
            .iter()
            .flat_map(|n| {
                let path = n.path.trim_suffix(".md");
                [
                    n.title.clone(),
                    base_name(&n.path).to_owned(),
                    path.to_owned(),
                ]
                .into_iter()
                .chain(n.aliases.iter().cloned())
            })
            .map(|k| k.to_lowercase())
            .collect();
        Cx {
            s,
            ui,
            known: Rc::new(known),
        }
    }

    fn exists(&self, target: &str) -> bool {
        target.is_empty()
            || self
                .known
                .contains(&target.trim_suffix(".md").to_lowercase())
    }
}

pub fn nodes(list: &[Node], cx: &Cx) -> Element {
    rsx! {
        {list.iter().map(|n| node(n, cx))}
    }
}

fn node(n: &Node, cx: &Cx) -> Element {
    match n {
        Node::Heading { level, content } => {
            let body = inlines(content, cx);
            match level {
                1 => rsx! { h1 { {body} } },
                2 => rsx! { h2 { {body} } },
                3 => rsx! { h3 { {body} } },
                4 => rsx! { h4 { {body} } },
                5 => rsx! { h5 { {body} } },
                _ => rsx! { h6 { {body} } },
            }
        }
        Node::Paragraph(content) => rsx! { p { {inlines(content, cx)} } },
        Node::List {
            start: Some(start),
            items,
        } => rsx! {
            ol { start: "{start}", {items.iter().map(|i| item(i, cx))} }
        },
        Node::List { start: None, items } => rsx! {
            ul { {items.iter().map(|i| item(i, cx))} }
        },
        Node::Quote {
            callout: Some(c),
            children,
        } => {
            let title = if c.title.is_empty() {
                let mut k = c.kind.clone();
                if let Some(first) = k.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                rsx! { "{k}" }
            } else {
                inlines(&c.title, cx)
            };
            let folded = c.folded == Some(true);
            rsx! {
                div { class: "callout callout-{c.kind}",
                    div { class: "callout-title", {title} }
                    if !folded {
                        div { class: "callout-body", {nodes(children, cx)} }
                    }
                }
            }
        }
        Node::Quote {
            callout: None,
            children,
        } => rsx! { blockquote { {nodes(children, cx)} } },
        Node::Code { lang, code } => {
            let lang = lang.clone().unwrap_or_default();
            rsx! {
                pre { class: "code", "data-lang": "{lang}", code { "{code}" } }
            }
        }
        Node::Table { head, rows } => rsx! {
            table {
                thead { tr { {head.iter().map(|c| rsx! { th { {inlines(c, cx)} } })} } }
                tbody {
                    {rows.iter().map(|r| rsx! {
                        tr { {r.iter().map(|c| rsx! { td { {inlines(c, cx)} } })} }
                    })}
                }
            }
        },
        Node::Footnote { label, children } => rsx! {
            div { class: "footnote", span { class: "footnote-label", "[^{label}]" } {nodes(children, cx)} }
        },
        Node::Rule => rsx! { hr {} },
        Node::Raw(source) => rsx! { pre { class: "raw", "{source}" } },
    }
}

fn item(i: &Item, cx: &Cx) -> Element {
    let Some(task) = i.task else {
        return rsx! { li { {nodes(&i.children, cx)} } };
    };
    let (s, ui) = (cx.s.clone(), cx.ui);
    let class = if task.checked { "task done" } else { "task" };
    rsx! {
        li { class,
            input {
                r#type: "checkbox",
                checked: task.checked,
                "aria-label": if task.checked { "Done" } else { "To do" },
                onclick: move |e| {
                    e.stop_propagation();
                    let Some(note) = ui.note() else { return };
                    if let Some(change) = toggle_task(&note.text, task.bracket) {
                        actions::apply_change(&s, ui, &change);
                    }
                },
            }
            {nodes(&i.children, cx)}
        }
    }
}

pub fn inlines(list: &[Inline], cx: &Cx) -> Element {
    rsx! {
        {list.iter().map(|i| inline(i, cx))}
    }
}

fn inline(i: &Inline, cx: &Cx) -> Element {
    match i {
        Inline::Text(t) => rsx! { "{t}" },
        Inline::Code(c) => rsx! { code { "{c}" } },
        Inline::Math { tex, display } => {
            let class = if *display { "math display" } else { "math" };
            rsx! { span { class, "{tex}" } }
        }
        Inline::Emphasis(c) => rsx! { em { {inlines(c, cx)} } },
        Inline::Strong(c) => rsx! { strong { {inlines(c, cx)} } },
        Inline::Strike(c) => rsx! { del { {inlines(c, cx)} } },
        Inline::Highlight(t) => rsx! { mark { "{t}" } },
        Inline::Tag(t) => {
            let mut ui = cx.ui;
            let tag = format!("#{t}");
            rsx! {
                span {
                    class: "tag",
                    onclick: move |e| {
                        e.stop_propagation();
                        ui.search.set(tag.clone());
                        ui.panel.set(Panel::Search);
                    },
                    "#{t}"
                }
            }
        }
        Inline::WikiLink { link, embed } => {
            let target = link.target.clone();
            if *embed
                && is_image(&target)
                && let Some(url) = actions::image_url(&cx.s, cx.ui, &target)
            {
                return rsx! { img { class: "embed-image", src: "{url}", alt: "{target}" } };
            }
            let class = match (cx.exists(&target), embed) {
                (true, false) => "wikilink",
                (true, true) => "wikilink embed",
                (false, false) => "wikilink unresolved",
                (false, true) => "wikilink embed unresolved",
            };
            link_span(class, &target, rsx! { "{link.label()}" }, cx)
        }
        Inline::Link { url, content } => link_span("mdlink", url, inlines(content, cx), cx),
        Inline::Image { url, alt } => match actions::image_url(&cx.s, cx.ui, url) {
            Some(data) => rsx! { img { class: "embed-image", src: "{data}", alt: "{alt}" } },
            // Remote images are never fetched: local means local.
            None => link_span("mdlink image-link", url, rsx! { "🖼 {alt}" }, cx),
        },
        Inline::FootnoteRef(r) => rsx! { sup { class: "footnote-ref", "[{r}]" } },
        Inline::SoftBreak => rsx! { " " },
        Inline::HardBreak => rsx! { br {} },
    }
}

fn link_span(class: &'static str, target: &str, label: Element, cx: &Cx) -> Element {
    let (s, ui) = (cx.s.clone(), cx.ui);
    let to = target.to_owned();
    rsx! {
        span {
            class,
            title: "{target}",
            role: "link",
            onclick: move |e| {
                e.stop_propagation();
                actions::open_link(&s, ui, &to);
            },
            {label}
        }
    }
}
