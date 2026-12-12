//! The editor's render tree ([`monk_editor::render`]) as HTML. Every piece
//! of note text is escaped; the only markup is what this module writes.

use std::collections::HashMap;

use monk_editor::render::{Callout, Inline, Item, Node, plain_text};

/// Where links and embeds go. A `None` renders the link as plain text.
pub(crate) trait Links {
    /// URL of the page a `[[wikilink]]` or Markdown link target names.
    fn page(&mut self, target: &str) -> Option<String>;
    /// URL of an attachment (`![[image.png]]`, `![](img.png)`).
    fn asset(&mut self, target: &str) -> Option<String>;
    /// HTML for a fenced block a page runs (` ```base `, ` ```chart `), or
    /// `None` to show it as code.
    fn block(&mut self, _lang: &str, _code: &str) -> Option<String> {
        None
    }
}

pub(crate) struct Writer<'l, L: Links> {
    pub links: &'l mut L,
    pub out: String,
    ids: HashMap<String, usize>,
}

impl<'l, L: Links> Writer<'l, L> {
    pub(crate) fn new(links: &'l mut L) -> Self {
        Writer {
            links,
            out: String::new(),
            ids: HashMap::new(),
        }
    }

    pub(crate) fn nodes(&mut self, nodes: &[Node]) {
        for n in nodes {
            self.node(n);
        }
    }

    fn node(&mut self, node: &Node) {
        match node {
            Node::Heading { level, content } => {
                let level = (*level).clamp(1, 6);
                let id = self.heading_id(&plain_text(content));
                self.out.push_str(&format!("<h{level} id=\"{id}\">"));
                self.inlines(content);
                self.out.push_str(&format!("</h{level}>\n"));
            }
            Node::Paragraph(inlines) => {
                self.out.push_str("<p>");
                self.inlines(inlines);
                self.out.push_str("</p>\n");
            }
            Node::List { start, items } => {
                match start {
                    Some(1) => self.out.push_str("<ol>\n"),
                    Some(n) => self.out.push_str(&format!("<ol start=\"{n}\">\n")),
                    None => self.out.push_str("<ul>\n"),
                }
                for item in items {
                    self.item(item);
                }
                self.out.push_str(if start.is_some() {
                    "</ol>\n"
                } else {
                    "</ul>\n"
                });
            }
            Node::Quote { callout, children } => match callout {
                Some(c) => self.callout(c, children),
                None => {
                    self.out.push_str("<blockquote>\n");
                    self.nodes(children);
                    self.out.push_str("</blockquote>\n");
                }
            },
            Node::Code { lang, code } => {
                if let Some(html) = lang.as_deref().and_then(|l| self.links.block(l, code)) {
                    self.out.push_str(&html);
                    return;
                }
                match lang.as_deref().map(class_token).filter(|l| !l.is_empty()) {
                    Some(l) => self
                        .out
                        .push_str(&format!("<pre><code class=\"language-{l}\">")),
                    None => self.out.push_str("<pre><code>"),
                }
                self.out.push_str(&escape(code));
                self.out.push_str("</code></pre>\n");
            }
            Node::Table { head, rows } => {
                self.out
                    .push_str("<div class=\"table\"><table>\n<thead><tr>");
                for cell in head {
                    self.out.push_str("<th>");
                    self.inlines(cell);
                    self.out.push_str("</th>");
                }
                self.out.push_str("</tr></thead>\n<tbody>\n");
                for row in rows {
                    self.out.push_str("<tr>");
                    for cell in row {
                        self.out.push_str("<td>");
                        self.inlines(cell);
                        self.out.push_str("</td>");
                    }
                    self.out.push_str("</tr>\n");
                }
                self.out.push_str("</tbody></table></div>\n");
            }
            Node::Footnote { label, children } => {
                let id = slug(label);
                self.out.push_str(&format!(
                    "<div class=\"footnote\" id=\"fn-{id}\"><sup>{}</sup>",
                    escape(label)
                ));
                self.nodes(children);
                self.out.push_str("</div>\n");
            }
            Node::Rule => self.out.push_str("<hr>\n"),
            // HTML in a note is shown as its source, never parsed.
            Node::Raw(source) => {
                self.out.push_str("<pre class=\"raw\">");
                self.out.push_str(&escape(source));
                self.out.push_str("</pre>\n");
            }
        }
    }

    fn item(&mut self, item: &Item) {
        match item.task {
            Some(t) => self.out.push_str(&format!(
                "<li class=\"task\"><input type=\"checkbox\" disabled{}> ",
                if t.checked { " checked" } else { "" }
            )),
            None => self.out.push_str("<li>"),
        }
        // A tight item is one paragraph: no <p> around it.
        match &item.children[..] {
            [Node::Paragraph(inlines)] => self.inlines(inlines),
            children => self.nodes(children),
        }
        self.out.push_str("</li>\n");
    }

    fn callout(&mut self, c: &Callout, children: &[Node]) {
        let kind = class_token(&c.kind);
        let folded = c.folded.is_some();
        if folded {
            self.out.push_str(&format!(
                "<details class=\"callout\" data-kind=\"{kind}\"{}><summary class=\"callout-title\">",
                if c.folded == Some(false) { " open" } else { "" }
            ));
        } else {
            self.out.push_str(&format!(
                "<div class=\"callout\" data-kind=\"{kind}\"><p class=\"callout-title\">"
            ));
        }
        if c.title.is_empty() {
            let mut title = c.kind.clone();
            if let Some(first) = title.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            self.out.push_str(&escape(&title));
        } else {
            self.inlines(&c.title);
        }
        self.out
            .push_str(if folded { "</summary>\n" } else { "</p>\n" });
        self.nodes(children);
        self.out
            .push_str(if folded { "</details>\n" } else { "</div>\n" });
    }

    pub(crate) fn inlines(&mut self, inlines: &[Inline]) {
        for i in inlines {
            self.inline(i);
        }
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Text(t) => self.out.push_str(&escape(t)),
            Inline::Code(c) => {
                self.out.push_str("<code>");
                self.out.push_str(&escape(c));
                self.out.push_str("</code>");
            }
            Inline::Math { tex, display } => {
                let tag = if *display { "div" } else { "code" };
                self.out
                    .push_str(&format!("<{tag} class=\"math\">{}</{tag}>", escape(tex)));
            }
            Inline::Emphasis(c) => self.wrap("em", c),
            Inline::Strong(c) => self.wrap("strong", c),
            Inline::Strike(c) => self.wrap("del", c),
            Inline::Highlight(t) => {
                self.out.push_str(&format!("<mark>{}</mark>", escape(t)));
            }
            Inline::Tag(t) => {
                self.out
                    .push_str(&format!("<span class=\"tag\">#{}</span>", escape(t)));
            }
            Inline::WikiLink { link, embed } => {
                let label = link.label();
                if *embed && let Some(url) = self.links.asset(&link.target) {
                    if is_image(&link.target) {
                        // `![[img.png|300]]` sets the width, as in Obsidian.
                        let width = link
                            .alias
                            .as_deref()
                            .and_then(|a| a.split('x').next())
                            .and_then(|w| w.trim().parse::<u32>().ok());
                        let alt = match width {
                            Some(_) => link.target.clone(),
                            None => label,
                        };
                        self.out.push_str(&format!(
                            "<img src=\"{}\" alt=\"{}\"{}>",
                            escape(&url),
                            escape(&alt),
                            width.map_or_else(String::new, |w| format!(" width=\"{w}\""))
                        ));
                    } else {
                        self.anchor(&url, &escape(&label), "attachment");
                    }
                    return;
                }
                if is_attachment(&link.target)
                    && let Some(asset) = self.links.asset(&link.target)
                {
                    self.anchor(&asset, &escape(&label), "attachment");
                    return;
                }
                let url = if link.target.is_empty() {
                    link.heading.as_ref().map(|h| format!("#{}", slug(h)))
                } else {
                    self.links
                        .page(&link.target)
                        .map(|page| match &link.heading {
                            Some(h) => format!("{page}#{}", slug(h)),
                            None => page,
                        })
                };
                let class = if *embed { "internal embed" } else { "internal" };
                match url {
                    Some(url) => self.anchor(&url, &escape(&label), class),
                    None => self.out.push_str(&format!(
                        "<span class=\"unlinked\">{}</span>",
                        escape(&label)
                    )),
                }
            }
            Inline::Link { url, content } => {
                let mut label = Writer::new(&mut *self.links);
                label.inlines(content);
                let label = label.out;
                match self.href(url) {
                    Some((href, class)) => self.anchor(&href, &label, class),
                    None => self
                        .out
                        .push_str(&format!("<span class=\"unlinked\">{label}</span>")),
                }
            }
            Inline::Image { url, alt } => {
                if is_external(url) {
                    // Remote images would load from elsewhere: link instead.
                    let text = if alt.is_empty() { url } else { alt };
                    self.anchor(url, &escape(text), "external");
                } else if let Some(src) = self.links.asset(&decode(strip_fragment(url))) {
                    self.out.push_str(&format!(
                        "<img src=\"{}\" alt=\"{}\">",
                        escape(&src),
                        escape(alt)
                    ));
                } else {
                    self.out
                        .push_str(&format!("<span class=\"unlinked\">{}</span>", escape(alt)));
                }
            }
            Inline::FootnoteRef(r) => {
                self.out.push_str(&format!(
                    "<sup class=\"fnref\"><a href=\"#fn-{}\">{}</a></sup>",
                    slug(r),
                    escape(r)
                ));
            }
            Inline::Cite(items) => {
                // Published as written, so Pandoc can still build it.
                let keys: Vec<String> = items
                    .iter()
                    .map(|i| {
                        let mut t = String::new();
                        if let Some(p) = &i.prefix {
                            t.push_str(p);
                            t.push(' ');
                        }
                        if i.suppress_author {
                            t.push('-');
                        }
                        t.push('@');
                        t.push_str(&i.key);
                        if let Some(l) = &i.locator {
                            t.push_str(", ");
                            t.push_str(l);
                        }
                        t
                    })
                    .collect();
                self.out.push_str(&format!(
                    "<span class=\"cite\">[{}]</span>",
                    escape(&keys.join("; "))
                ));
            }
            Inline::SoftBreak => self.out.push('\n'),
            Inline::HardBreak => self.out.push_str("<br>\n"),
        }
    }

    /// Where a Markdown link goes, and its class. `None` for a link that
    /// is not published or a scheme that is not safe to follow.
    fn href(&mut self, url: &str) -> Option<(String, &'static str)> {
        if is_external(url) {
            return Some((url.to_owned(), "external"));
        }
        if let Some(h) = url.strip_prefix('#') {
            return Some((format!("#{}", slug(&decode(h))), "internal"));
        }
        if url.contains(':') {
            return None; // javascript:, data:, file:, obsidian:, ...
        }
        let (path, fragment) = match url.split_once('#') {
            Some((p, f)) => (p, Some(f)),
            None => (url, None),
        };
        let path = decode(path);
        let is_note = path.to_ascii_lowercase().ends_with(".md") || !path.contains('.');
        if is_note {
            let page = self.links.page(&path)?;
            return Some((
                match fragment {
                    Some(f) => format!("{page}#{}", slug(&decode(f))),
                    None => page,
                },
                "internal",
            ));
        }
        self.links.asset(&path).map(|u| (u, "attachment"))
    }

    fn anchor(&mut self, href: &str, label_html: &str, class: &str) {
        let rel = if class == "external" {
            " rel=\"noopener noreferrer\""
        } else {
            ""
        };
        self.out.push_str(&format!(
            "<a class=\"{class}\" href=\"{}\"{rel}>{label_html}</a>",
            escape(href)
        ));
    }

    fn wrap(&mut self, tag: &str, children: &[Inline]) {
        self.out.push_str(&format!("<{tag}>"));
        self.inlines(children);
        self.out.push_str(&format!("</{tag}>"));
    }

    /// A unique id for a heading on this page: `Goals`, `Goals` -> `goals`, `goals-1`.
    fn heading_id(&mut self, text: &str) -> String {
        let base = slug(text);
        let n = self.ids.entry(base.clone()).or_insert(0);
        let id = if *n == 0 { base } else { format!("{base}-{n}") };
        *n += 1;
        id
    }
}

/// The plain text of a render tree, for the search index.
pub(crate) fn text_of(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Heading { content, .. } | Node::Paragraph(content) => {
                out.push_str(&plain_text(content));
            }
            Node::List { items, .. } => {
                for i in items {
                    text_of(&i.children, out);
                }
            }
            Node::Quote { callout, children } => {
                if let Some(c) = callout {
                    out.push_str(&plain_text(&c.title));
                    out.push(' ');
                }
                text_of(children, out);
            }
            Node::Code { code, .. } => out.push_str(code),
            Node::Table { head, rows } => {
                for cell in head.iter().chain(rows.iter().flatten()) {
                    out.push_str(&plain_text(cell));
                    out.push(' ');
                }
            }
            Node::Footnote { children, .. } => text_of(children, out),
            Node::Rule | Node::Raw(_) => {}
        }
        out.push(' ');
    }
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `My Heading: Two!` -> `my-heading-two`. Used for heading ids and page
/// names.
pub(crate) fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "section".into()
    } else {
        out.to_owned()
    }
}

/// Only `[a-z0-9-]`, for class names and data attributes.
fn class_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .map(|c| c.to_ascii_lowercase())
        .take(40)
        .collect()
}

fn is_external(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

/// A link target with a file extension other than `.md`.
fn is_attachment(target: &str) -> bool {
    let ext = monk_editor::path::ext_of(target);
    !ext.is_empty() && ext != "md" && ext.len() <= 5
}

pub(crate) fn is_image(path: &str) -> bool {
    monk_editor::path::is_image(path)
}

fn strip_fragment(url: &str) -> &str {
    url.split(['#', '?']).next().unwrap_or(url)
}

pub(crate) use monk_vault::percent_decode as decode;

#[cfg(test)]
mod tests {
    use monk_editor::render::render_at;

    use super::*;

    struct Fake;
    impl Links for Fake {
        fn page(&mut self, target: &str) -> Option<String> {
            (target.trim_end_matches(".md") == "Public").then(|| "public.html".to_owned())
        }
        fn asset(&mut self, target: &str) -> Option<String> {
            (target == "pic.png").then(|| "assets/pic.png".to_owned())
        }
    }

    fn html(md: &str) -> String {
        let mut links = Fake;
        let mut w = Writer::new(&mut links);
        w.nodes(&render_at(md, 0));
        w.out
    }

    #[test]
    fn escapes_note_text() {
        let out = html("<script>alert(1)</script>\n\nA <b>bold</b> & \"q\"");
        assert!(!out.contains("<script>"), "{out}");
        assert!(!out.contains("<b>"), "{out}");
        assert!(out.contains("&lt;script&gt;"));
    }

    #[test]
    fn links_only_to_published_pages() {
        let out = html(
            "[[Public#Some Goal|the plan]] and [[Private]] and [x](Public.md) and [y](Secret.md)",
        );
        assert!(
            out.contains("<a class=\"internal\" href=\"public.html#some-goal\">the plan</a>"),
            "{out}"
        );
        assert!(
            out.contains("<span class=\"unlinked\">Private</span>"),
            "{out}"
        );
        assert!(out.contains("href=\"public.html\""), "{out}");
        assert!(out.contains("<span class=\"unlinked\">y</span>"), "{out}");
        assert!(
            !out.contains("Secret"),
            "the private file name is not shown"
        );
    }

    #[test]
    fn unsafe_schemes_are_not_links() {
        let out = html(
            "[a](javascript:alert(1)) [b](https://example.org) ![r](https://example.org/x.png)",
        );
        assert!(!out.contains("javascript:"), "{out}");
        assert!(out.contains("href=\"https://example.org\" rel=\"noopener noreferrer\""));
        assert!(!out.contains("<img"), "remote images become links: {out}");
    }

    #[test]
    fn renders_obsidian_syntax() {
        let out = html(
            "# Title\n\n## Title\n\n![[pic.png|300]]\n\n> [!warning] Careful\n> body\n\n- [x] done\n\n==hi== #tag",
        );
        assert!(out.contains("<h1 id=\"title\">"));
        assert!(out.contains("<h2 id=\"title-1\">"), "unique ids: {out}");
        assert!(
            out.contains("<img src=\"assets/pic.png\" alt=\"pic.png\" width=\"300\">"),
            "{out}"
        );
        assert!(out.contains("<div class=\"callout\" data-kind=\"warning\"><p class=\"callout-title\">Careful</p>"), "{out}");
        assert!(
            out.contains("<input type=\"checkbox\" disabled checked> done"),
            "{out}"
        );
        assert!(
            out.contains("<mark>hi</mark>") && out.contains("<span class=\"tag\">#tag</span>"),
            "{out}"
        );
    }

    #[test]
    fn slugs_and_decoding() {
        assert_eq!(slug("My Heading: Two!"), "my-heading-two");
        assert_eq!(slug("¿?"), "section");
        assert_eq!(decode("My%20Note.md"), "My Note.md");
        assert_eq!(decode("100%"), "100%");
    }
}
