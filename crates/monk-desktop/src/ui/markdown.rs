//! Draw `monk_editor::render` trees. Every string from a note goes into a
//! text node; nothing is ever inserted as HTML.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use base64::Engine as _;
use dioxus::prelude::*;
use monk_app::embed::{Embed, Media};
use monk_editor::blocks::toggle_task;
use monk_editor::link::LinkRef;
use monk_editor::math::{self, MathNode};
use monk_editor::path::base_name;
use monk_editor::render::{Inline, Item, Node, render_at};
use monk_editor::{highlight, mermaid};

use crate::actions;
use crate::session::Session;
use crate::state::{Panel, Ui};
use crate::ui::panels;

/// What rendering needs besides the tree.
#[derive(Clone)]
pub(crate) struct Cx {
    pub s: Session,
    pub ui: Ui,
    /// Lower-cased names a `[[link]]` can use (titles, file names, aliases,
    /// paths), to style unresolved links.
    pub known: Rc<HashSet<String>>,
    /// How many `![[note]]` embeds deep this is: 0 for the note itself.
    /// Embedded text is read-only, and embeds stop at [`MAX_DEPTH`].
    pub depth: usize,
    /// The note being drawn when it is not the open one (an embed).
    pub this: Option<String>,
    /// Citekeys to (short label, note path), read on the first citation.
    pub cites: Rc<std::cell::OnceCell<HashMap<String, (String, String)>>>,
    /// An agent's answer: its base and chart blocks get Insert into note
    /// and Save as .base.
    pub answer: bool,
}

/// Embeds in embeds stop here, so a note that embeds itself ends.
const MAX_DEPTH: usize = 3;

impl PartialEq for Cx {
    fn eq(&self, other: &Cx) -> bool {
        self.s == other.s
            && self.ui == other.ui
            && Rc::ptr_eq(&self.known, &other.known)
            && self.depth == other.depth
            && self.this == other.this
            && self.answer == other.answer
    }
}

/// A base or chart block; in an answer, with what the user can do with it.
fn answer_block(cx: &Cx, lang: &'static str, code: &str, block: Element) -> Element {
    if !cx.answer {
        return block;
    }
    let (s, ui) = (cx.s.clone(), cx.ui);
    let s2 = s.clone();
    let (c1, c2) = (code.to_owned(), code.to_owned());
    rsx! {
        div { class: "answer-block",
            {block}
            div { class: "answer-actions",
                button {
                    class: "link-button",
                    title: "Add this block at the end of the open note",
                    onclick: move |_| actions::answer_insert(&s, ui, lang, &c1),
                    "Insert into note"
                }
                button {
                    class: "link-button",
                    title: "Save this view as a .base file (shown before it is written)",
                    onclick: move |_| actions::answer_save_base(&s2, ui, lang, &c2),
                    "Save as .base"
                }
            }
        }
    }
}

impl Cx {
    /// Whether this is the open note itself, as the editor draws it: the
    /// only text whose task boxes write back to it.
    pub(crate) fn live(&self) -> bool {
        self.depth == 0 && self.this.is_none()
    }

    pub(crate) fn new(s: Session, ui: Ui) -> Cx {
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
            depth: 0,
            this: None,
            cites: Rc::default(),
            answer: false,
        }
    }

    /// The short label ("Walker 2017") and path of the source cited as `key`.
    fn cited(&self, key: &str) -> Option<(String, String)> {
        self.cites
            .get_or_init(|| {
                self.s
                    .app
                    .citekeys()
                    .into_iter()
                    .map(|k| (k.key.to_lowercase(), (k.short, k.path)))
                    .collect()
            })
            .get(&key.to_lowercase())
            .cloned()
    }

    fn exists(&self, target: &str) -> bool {
        target.is_empty()
            || self
                .known
                .contains(&target.trim_suffix(".md").to_lowercase())
    }
}

pub(crate) fn nodes(list: &[Node], cx: &Cx) -> Element {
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
        Node::Code {
            lang: Some(lang),
            code,
        } if lang == "base" => {
            let path = cx
                .this
                .clone()
                .or_else(|| cx.ui.note().map(|n| n.path))
                .unwrap_or_default();
            let block = rsx! { panels::BaseBlock { path, yaml: code.clone() } };
            answer_block(cx, "base", code, block)
        }
        Node::Code {
            lang: Some(lang),
            code,
        } if lang == "chart" => {
            let path = cx
                .this
                .clone()
                .or_else(|| cx.ui.note().map(|n| n.path))
                .unwrap_or_default();
            let block = rsx! { panels::ChartBlock { path, yaml: code.clone() } };
            answer_block(cx, "chart", code, block)
        }
        Node::Code {
            lang: Some(lang),
            code,
        } if lang == "mermaid" => match mermaid::to_svg(code) {
            Ok(svg) => {
                let data = base64::engine::general_purpose::STANDARD.encode(svg.as_bytes());
                rsx! {
                    img { class: "mermaid", src: "data:image/svg+xml;base64,{data}", alt: "Mermaid diagram" }
                }
            }
            Err(e) => rsx! {
                pre { class: "code", "data-lang": "mermaid", code { "{code}" } }
                div { class: "warning", "Mermaid: {e}" }
            },
        },
        Node::Code { lang, code } => {
            let lang = lang.clone().unwrap_or_default();
            match highlight::highlight(&lang, code) {
                Some(tokens) => rsx! {
                    pre { class: "code", "data-lang": "{lang}",
                        code {
                            for (class, text) in tokens.iter() {
                                span { class: class.css(), "{text}" }
                            }
                        }
                    }
                },
                None => rsx! {
                    pre { class: "code", "data-lang": "{lang}", code { "{code}" } }
                },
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
    let live = cx.live();
    rsx! {
        li { class,
            input {
                r#type: "checkbox",
                checked: task.checked,
                // Only the open note's own tasks tick: an embedded or
                // previewed task belongs to another note.
                disabled: !cx.live(),
                "aria-label": if task.checked { "Done" } else { "To do" },
                onclick: move |e| {
                    e.stop_propagation();
                    if !live {
                        return;
                    }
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

pub(crate) fn inlines(list: &[Inline], cx: &Cx) -> Element {
    rsx! {
        {list.iter().map(|i| inline(i, cx))}
    }
}

fn inline(i: &Inline, cx: &Cx) -> Element {
    match i {
        Inline::Text(t) => rsx! { "{t}" },
        Inline::Code(c) => rsx! { code { "{c}" } },
        Inline::Math { tex, display } => match math::to_mathml(tex, *display) {
            Ok(tree) => {
                let class = if *display { "math display" } else { "math" };
                rsx! { span { class, title: "{tex}", {math_element(&tree)} } }
            }
            // Bad TeX shows as its source.
            Err(e) => rsx! { code { class: "math error", title: "{e}", "{tex}" } },
        },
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
            if *embed && let Some(shown) = embedded(link, cx) {
                return shown;
            }
            let class = match (cx.exists(&target), embed) {
                (true, false) => "wikilink",
                (true, true) => "wikilink embed",
                (false, false) => "wikilink unresolved",
                (false, true) => "wikilink embed unresolved",
            };
            let shown = link_span(class, &target, rsx! { "{link.label()}" }, cx);
            if class != "wikilink" {
                return shown;
            }
            // A resolved link previews its note on hover.
            let full = match &link.heading {
                Some(h) => format!("{target}#{h}"),
                None => target.clone(),
            };
            let ui = cx.ui;
            rsx! {
                span {
                    class: "hover-target",
                    onmouseenter: move |e| {
                        let p = e.client_coordinates();
                        actions::hover_link(ui, &full, p.x, p.y);
                    },
                    onmouseleave: move |_| actions::unhover(ui),
                    {shown}
                }
            }
        }
        Inline::Link { url, content } => link_span("mdlink", url, inlines(content, cx), cx),
        Inline::Image { url, alt } => match actions::image_url(&cx.s, cx.ui, url) {
            Some(data) => rsx! { img { class: "embed-image", src: "{data}", alt: "{alt}" } },
            // Remote images are never fetched: local means local.
            None => link_span("mdlink image-link", url, rsx! { "🖼 {alt}" }, cx),
        },
        Inline::FootnoteRef(r) => rsx! { sup { class: "footnote-ref", "[{r}]" } },
        Inline::Cite(items) => cite_chip(items, cx),
        Inline::SoftBreak => rsx! { " " },
        Inline::HardBreak => rsx! { br {} },
    }
}

/// What `![[...]]` shows in place of the link: an image, a player, a PDF,
/// or the embedded part of a note. `None` leaves the link as a link (a
/// missing target, or too many embeds deep).
fn embedded(link: &LinkRef, cx: &Cx) -> Option<Element> {
    let name = if link.target.is_empty() {
        match &cx.this {
            Some(this) => this.trim_suffix(".md").to_owned(),
            None => cx.ui.note()?.path.trim_suffix(".md").to_owned(),
        }
    } else {
        link.target.clone()
    };
    let full = match &link.heading {
        Some(h) => format!("{name}#{h}"),
        None => name.clone(),
    };
    match cx.s.app.embed(&full) {
        Embed::File {
            path,
            kind: Media::Image,
        } => {
            let url = actions::image_url(&cx.s, cx.ui, &path)?;
            Some(rsx! { img { class: "embed-image", src: "{url}", alt: "{name}" } })
        }
        Embed::File {
            path,
            kind: Media::Audio,
        } => {
            let url = actions::asset_url(&cx.s, &path)?;
            Some(
                rsx! { audio { class: "embed-audio", controls: true, preload: "metadata", src: "{url}" } },
            )
        }
        Embed::File {
            path,
            kind: Media::Video,
        } => {
            let url = actions::asset_url(&cx.s, &path)?;
            Some(
                rsx! { video { class: "embed-video", controls: true, preload: "metadata", src: "{url}" } },
            )
        }
        Embed::File {
            path,
            kind: Media::Pdf,
        } => {
            let url = actions::asset_url(&cx.s, &path)?;
            let page = link
                .heading
                .as_deref()
                .and_then(|h| h.strip_prefix("page="))
                .map(|p| format!("#page={p}"))
                .unwrap_or_default();
            let fallback = link_span("wikilink embed", &path, rsx! { "📄 {name}" }, cx);
            Some(rsx! {
                object { class: "embed-pdf", data: "{url}{page}", r#type: "application/pdf",
                    {fallback}
                }
            })
        }
        Embed::Note {
            path, title, text, ..
        } if cx.depth < MAX_DEPTH => {
            let inner = Cx {
                depth: cx.depth + 1,
                this: Some(path.clone()),
                ..cx.clone()
            };
            let label = link
                .heading
                .as_deref()
                .filter(|h| !h.starts_with('^'))
                .map_or(title.clone(), |h| format!("{title} › {h}"));
            let heading = link_span("embed-title", &path, rsx! { "{label}" }, cx);
            let body = nodes(&render_at(&text, 0), &inner);
            Some(rsx! {
                span { class: "embed-note", role: "note",
                    {heading}
                    {body}
                }
            })
        }
        _ => None,
    }
}

/// A citation group as a chip: "(see Walker 2017, p. 4; Stickgold 2005)".
/// Each resolved key opens its source; an unknown key is marked.
fn cite_chip(items: &[monk_editor::render::CiteItem], cx: &Cx) -> Element {
    let parts = items.iter().enumerate().map(|(n, item)| {
        let sep = if n == 0 { "" } else { "; " };
        let found = cx.cited(&item.key);
        let label = match &found {
            Some((short, _)) if item.suppress_author => short
                .rsplit_once(' ')
                .map_or(short.clone(), |(_, year)| year.to_owned()),
            Some((short, _)) => short.clone(),
            None => format!("@{}", item.key),
        };
        let before = item.prefix.as_deref().map(|p| format!("{p} ")).unwrap_or_default();
        let after = item.locator.as_deref().map(|l| format!(", {l}")).unwrap_or_default();
        let body = match found {
            Some((_, path)) => {
                let (s, ui) = (cx.s.clone(), cx.ui);
                rsx! {
                    span {
                        class: "cite-key",
                        role: "link",
                        title: "@{item.key}",
                        onclick: move |e| {
                            e.stop_propagation();
                            actions::open_link(&s, ui, &path);
                        },
                        "{label}"
                    }
                }
            }
            None => rsx! {
                span { class: "cite-key cite-missing", title: "No source has this citekey", "{label}" }
            },
        };
        rsx! { "{sep}{before}" {body} "{after}" }
    });
    rsx! {
        span { class: "cite", "(" {parts} ")" }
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

/// The note a hovered link points to, in a popover near the pointer.
#[component]
pub fn HoverPreview() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let Some(h) = ui.hover.read().clone() else {
        return rsx! {};
    };
    let Some(p) = s.app.preview(&h.target, 14) else {
        return rsx! {};
    };
    let cx = Cx {
        depth: 1,
        this: Some(p.path.clone()),
        ..Cx::new(s.clone(), ui)
    };
    let body = nodes(&render_at(&p.text, 0), &cx);
    let (left, top) = (h.x + 12.0, h.y + 18.0);
    let path = p.path.clone();
    rsx! {
        div {
            class: "hover-preview",
            role: "tooltip",
            style: "left: {left}px; top: {top}px",
            onmouseenter: move |_| actions::keep_hover(ui),
            onmouseleave: move |_| actions::unhover(ui),
            div {
                class: "hover-title",
                onclick: move |_| {
                    actions::open(&s, ui, &path);
                    actions::unhover(ui);
                },
                "{p.title}"
            }
            {body}
            if p.more {
                div { class: "muted", "..." }
            }
        }
    }
}

/// A MathML tree from `monk_editor::math` as elements. The tree holds
/// only allowlisted tags and attributes; text is text.
fn math_element(n: &MathNode) -> Element {
    let (tag, attrs, children) = match n {
        MathNode::Text(t) => return rsx! { "{t}" },
        MathNode::Element {
            tag,
            attrs,
            children,
        } => (*tag, attrs, children),
    };
    let attrs: Vec<Attribute> = attrs
        .iter()
        .map(|(k, v)| Attribute::new(k, v.clone(), None, false))
        .collect();
    let kids = children.iter().map(math_element);
    macro_rules! elements {
        ($($el:ident),*) => {
            match tag {
                $(stringify!($el) => rsx! { $el { ..attrs, {kids} } },)*
                _ => rsx! { mrow { {kids} } },
            }
        };
    }
    elements!(
        math, mi, mn, mo, mrow, mfrac, msqrt, mroot, msub, msup, msubsup, munder, mover,
        munderover, mtable, mtr, mtd, mtext, mspace, mstyle, mpadded, mphantom, merror, semantics,
        annotation
    )
}
