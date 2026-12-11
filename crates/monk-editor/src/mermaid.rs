//! Mermaid diagrams drawn to SVG in Rust (mermaid-rs-renderer: no
//! JavaScript, no browser). The SVG is then rebuilt from an allowlist:
//! drawing elements and presentation attributes only, no script, no
//! `foreignObject`, no event handlers, no links, and no reference that is
//! not inside the document (`url(#id)`, `href="#id"`). The view shows it as
//! an `<img>` `data:` URL, where an SVG can run nothing anyway.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// SVG elements kept. `a` is unwrapped (its children kept); anything else
/// is dropped with its children.
const ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "defs",
    "marker",
    "title",
    "desc",
    "style",
    "clipPath",
    "mask",
    "linearGradient",
    "radialGradient",
    "stop",
    "symbol",
    "use",
    "pattern",
];

const XLINK: &str = "http://www.w3.org/1999/xlink";

/// Rendered diagrams kept, by source, so drawing the note again is free.
const CACHE: usize = 64;

/// `source` as a clean SVG document, or why it could not be drawn.
pub fn to_svg(source: &str) -> Result<Arc<String>, String> {
    static CACHED: OnceLock<Mutex<HashMap<String, Arc<String>>>> = OnceLock::new();
    let cache = CACHED.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(source) {
        return Ok(hit.clone());
    }
    let raw = mermaid_rs_renderer::render(source).map_err(|e| e.to_string())?;
    let svg = Arc::new(clean_svg(&raw)?);
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= CACHE {
        map.clear();
    }
    map.insert(source.to_owned(), svg.clone());
    Ok(svg)
}

/// An SVG document rebuilt from the allowlist (see the module docs).
pub fn clean_svg(svg: &str) -> Result<String, String> {
    let doc = roxmltree::Document::parse(svg).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err("not an SVG".into());
    }
    let mut out = String::with_capacity(svg.len());
    write(root, &mut out, true);
    Ok(out)
}

fn write(node: roxmltree::Node<'_, '_>, out: &mut String, root: bool) {
    if node.is_text() {
        if let Some(t) = node.text() {
            escape(t, out);
        }
        return;
    }
    if !node.is_element() {
        return;
    }
    let name = node.tag_name().name();
    if name == "a" {
        for c in node.children() {
            write(c, out, false);
        }
        return;
    }
    let Some(tag) = ELEMENTS.iter().copied().find(|e| *e == name) else {
        return;
    };
    if tag == "style" {
        let css: String = node.children().filter_map(|c| c.text()).collect();
        if safe_value(&css) && !css.to_ascii_lowercase().contains("@font-face") {
            out.push_str("<style>");
            escape(&css, out);
            out.push_str("</style>");
        }
        return;
    }
    out.push('<');
    out.push_str(tag);
    if root {
        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"");
        out.push_str(XLINK);
        out.push('"');
    }
    for a in node.attributes() {
        let local = a.name();
        let value = a.value();
        let lower = local.to_ascii_lowercase();
        if lower.starts_with("on") || !safe_value(value) {
            continue;
        }
        let name = match a.namespace() {
            None => local.to_owned(),
            Some(XLINK) => format!("xlink:{local}"),
            // `xml:space` and the like.
            Some("http://www.w3.org/XML/1998/namespace") => format!("xml:{local}"),
            Some(_) => continue,
        };
        if lower == "href" && !value.starts_with('#') {
            continue;
        }
        out.push(' ');
        out.push_str(&name);
        out.push_str("=\"");
        escape(value, out);
        out.push('"');
    }
    out.push('>');
    for c in node.children() {
        write(c, out, false);
    }
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

/// No script, import or reference outside the document in a value or a
/// stylesheet: every `url(` must be `url(#`.
fn safe_value(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    if lower.contains("javascript:") || lower.contains("@import") || lower.contains("expression(") {
        return false;
    }
    lower.match_indices("url(").all(|(i, _)| {
        lower[i + 4..]
            .trim_start_matches([' ', '"', '\''])
            .starts_with('#')
    })
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flowchart_draws_with_its_labels() {
        let svg = to_svg("flowchart LR\n  A[Start] --> B[End]").unwrap();
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.contains("Start") && svg.contains("End"));
        assert!(!svg.contains("https://"));
        assert!(to_svg("not a diagram at all {{{").is_err());
    }

    #[test]
    fn scripts_links_and_remote_references_are_dropped() {
        let dirty = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" onload="x()">
            <script>alert(1)</script>
            <foreignObject><div>html</div></foreignObject>
            <a href="javascript:alert(1)"><text onclick="y()">kept</text></a>
            <rect fill="url(https://evil.test/x)" stroke="url(#grad)" width="4"/>
            <use xlink:href="https://evil.test/s.svg#a"/>
            <use href="#local"/>
            <style>@import url(https://evil.test/a.css); .x{fill:red}</style>
            <style>.y{fill:url(#g)}</style>
        </svg>"##;
        let svg = clean_svg(dirty).unwrap();
        for bad in [
            "script",
            "foreignObject",
            "onload",
            "onclick",
            "javascript",
            "evil",
            "@import",
            "<a",
        ] {
            assert!(!svg.contains(bad), "{bad} in {svg}");
        }
        assert!(svg.contains(">kept</text>"));
        assert!(svg.contains("stroke=\"url(#grad)\""));
        assert!(svg.contains("href=\"#local\""));
        assert!(svg.contains(".y{fill:url(#g)}"));
    }
}
