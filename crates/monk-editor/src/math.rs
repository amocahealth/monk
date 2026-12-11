//! TeX math as a MathML Core tree. math-core does the TeX; its MathML
//! text is read back with an XML parser into [`MathNode`]s that hold only
//! allowlisted elements and attributes, with text as text. The view draws
//! the tree as elements, so no markup string ever reaches the page.

use std::sync::OnceLock;

use math_core::{LatexToMathML, MathCoreConfig, MathDisplay};

/// A node of a MathML Core tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MathNode {
    /// An allowlisted element.
    Element {
        /// The element name (`mi`, `mfrac`, ...).
        tag: &'static str,
        /// Its allowlisted attributes: name and value.
        attrs: Vec<(&'static str, String)>,
        /// Child nodes, in order.
        children: Vec<MathNode>,
    },
    /// Text, drawn as a text node.
    Text(String),
}

/// MathML Core elements the view can draw.
const ELEMENTS: &[&str] = &[
    "math",
    "mi",
    "mn",
    "mo",
    "mrow",
    "mfrac",
    "msqrt",
    "mroot",
    "msub",
    "msup",
    "msubsup",
    "munder",
    "mover",
    "munderover",
    "mtable",
    "mtr",
    "mtd",
    "mtext",
    "mspace",
    "mstyle",
    "mpadded",
    "mphantom",
    "merror",
    "semantics",
    "annotation",
];

/// Presentation attributes kept; everything else (`style`, `class`, `id`,
/// `href`, event handlers) is dropped.
const ATTRIBUTES: &[&str] = &[
    "display",
    "mathvariant",
    "lspace",
    "rspace",
    "stretchy",
    "accent",
    "accentunder",
    "width",
    "height",
    "depth",
    "displaystyle",
    "scriptlevel",
    "movablelimits",
    "form",
    "fence",
    "separator",
    "largeop",
    "symmetric",
    "minsize",
    "maxsize",
    "linethickness",
    "columnalign",
    "rowalign",
    "columnspacing",
    "rowspacing",
    "voffset",
    "encoding",
];

fn converter() -> &'static LatexToMathML {
    static CONV: OnceLock<LatexToMathML> = OnceLock::new();
    CONV.get_or_init(|| {
        LatexToMathML::new(MathCoreConfig::default(), Vec::new())
            .expect("no custom macros to parse")
    })
}

/// `tex` as a `<math>` tree, block (`$$`) or inline (`$`). An error says
/// what is wrong with the TeX; show the source then.
pub fn to_mathml(tex: &str, display: bool) -> Result<MathNode, String> {
    let mode = if display {
        MathDisplay::Block
    } else {
        MathDisplay::Inline
    };
    let out = converter()
        .convert_with_local_state(tex, mode)
        .map_err(|e| format!("{e:?}"))?;
    let doc = roxmltree::Document::parse(&out.mathml).map_err(|e| e.to_string())?;
    match tree(doc.root_element()) {
        Some(m @ MathNode::Element { tag: "math", .. }) => Ok(m),
        _ => Err("not MathML".into()),
    }
}

fn tree(node: roxmltree::Node<'_, '_>) -> Option<MathNode> {
    if node.is_text() {
        return node.text().map(|t| MathNode::Text(t.to_owned()));
    }
    if !node.is_element() {
        return None;
    }
    let children: Vec<MathNode> = node.children().filter_map(tree).collect();
    let name = node.tag_name().name();
    let Some(tag) = ELEMENTS.iter().copied().find(|e| *e == name) else {
        // A link (`\eqref`) shows its text; anything else outside MathML
        // Core (`menclose`, `mmultiscripts`) keeps its children in a row.
        return Some(MathNode::Element {
            tag: "mrow",
            attrs: Vec::new(),
            children,
        });
    };
    let attrs = node
        .attributes()
        .filter(|a| a.namespace().is_none())
        .filter_map(|a| {
            let key = ATTRIBUTES.iter().copied().find(|k| *k == a.name())?;
            Some((key, a.value().to_owned()))
        })
        .collect();
    Some(MathNode::Element {
        tag,
        attrs,
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(n: &MathNode, out: &mut Vec<&'static str>) {
        if let MathNode::Element { tag, children, .. } = n {
            out.push(tag);
            children.iter().for_each(|c| tags(c, out));
        }
    }

    fn text(n: &MathNode) -> String {
        match n {
            MathNode::Text(t) => t.clone(),
            MathNode::Element { children, .. } => children.iter().map(text).collect(),
        }
    }

    #[test]
    fn fractions_and_scripts_become_elements() {
        let m = to_mathml(r"\frac{a}{b^2} + \sqrt{x}", true).unwrap();
        let mut seen = Vec::new();
        tags(&m, &mut seen);
        for t in ["math", "mfrac", "msup", "msqrt", "mi", "mn", "mo"] {
            assert!(seen.contains(&t), "{t} in {seen:?}");
        }
        let MathNode::Element { attrs, .. } = &m else {
            unreachable!()
        };
        assert!(attrs.contains(&("display", "block".into())));
    }

    #[test]
    fn markup_in_tex_stays_text() {
        let m = to_mathml(r"x<y \text{<script>alert(1)</script>}", false).unwrap();
        let mut seen = Vec::new();
        tags(&m, &mut seen);
        assert!(!seen.contains(&"script"));
        assert!(text(&m).contains("<script>"));
    }

    #[test]
    fn environments_render_and_bad_tex_is_an_error() {
        assert!(to_mathml(r"\begin{cases} a & b \\ c & d \end{cases}", true).is_ok());
        assert!(to_mathml(r"\frac{a", false).is_err());
    }
}
