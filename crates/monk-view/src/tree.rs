//! A breadth-first spanning tree over a subgraph, for tree-shaped views.

use std::collections::{HashMap, HashSet, VecDeque};

use monk_graph::map::{Subgraph, degrees};

/// Parent/child structure of a spanning tree (or forest).
#[derive(Debug, Default)]
pub struct Tree<'a> {
    /// The center note; `None` when the map has no center, in which case the
    /// children of `None` are the roots of a forest.
    pub root: Option<&'a str>,
    children: HashMap<Option<&'a str>, Vec<&'a str>>,
}

impl<'a> Tree<'a> {
    /// The children of `key`; for `None`, the roots of a forest.
    pub fn children_of(&self, key: Option<&'a str>) -> &[&'a str] {
        self.children.get(&key).map_or(&[], Vec::as_slice)
    }
}

/// Breadth-first over links in both directions, from the center (or, for a
/// whole-vault map, from each still-unreached node in order of degree), so
/// every node appears exactly once at its shortest distance. Children are
/// ordered by label.
pub fn spanning_tree(g: &Subgraph) -> Tree<'_> {
    let label: HashMap<&str, &str> = g
        .nodes
        .iter()
        .map(|n| (n.key.as_str(), n.label.as_str()))
        .collect();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &g.edges {
        if label.contains_key(e.from.as_str()) && label.contains_key(e.to.as_str()) {
            adj.entry(&e.from).or_default().push(&e.to);
            adj.entry(&e.to).or_default().push(&e.from);
        }
    }
    let by_label = |a: &&str, b: &&str| {
        let (la, lb) = (label[a].to_lowercase(), label[b].to_lowercase());
        la.cmp(&lb).then_with(|| a.cmp(b))
    };

    let mut roots: Vec<&str> = match g.center.as_deref() {
        Some(c) if label.contains_key(c) => vec![c],
        _ => {
            let deg = degrees(g);
            let mut all: Vec<&str> = g.nodes.iter().map(|n| n.key.as_str()).collect();
            all.sort_by(|a, b| deg[b].cmp(&deg[a]).then_with(|| by_label(a, b)));
            all
        }
    };
    let centered = g.center.is_some() && roots.len() == 1;

    let mut tree = Tree {
        root: if centered { Some(roots[0]) } else { None },
        children: HashMap::new(),
    };
    let mut seen: HashSet<&str> = HashSet::new();
    for root in roots.drain(..) {
        if !seen.insert(root) {
            continue;
        }
        if !centered {
            tree.children.entry(None).or_default().push(root);
        }
        let mut queue = VecDeque::from([root]);
        while let Some(k) = queue.pop_front() {
            let mut kids: Vec<&str> = adj
                .get(k)
                .into_iter()
                .flatten()
                .copied()
                .filter(|n| seen.insert(n))
                .collect();
            kids.sort_by(by_label);
            kids.dedup();
            queue.extend(kids.iter().copied());
            if !kids.is_empty() {
                tree.children.insert(Some(k), kids);
            }
        }
    }
    tree
}

#[cfg(test)]
mod tests {
    use monk_graph::map::{MapEdge, MapNode, NodeKind};

    use super::*;

    fn g(center: Option<&str>, nodes: &[&str], edges: &[(&str, &str)]) -> Subgraph {
        Subgraph {
            center: center.map(Into::into),
            nodes: nodes
                .iter()
                .map(|k| MapNode {
                    key: (*k).into(),
                    label: (*k).into(),
                    kind: NodeKind::Note,
                    path: None,
                    tags: vec![],
                    depth: None,
                })
                .collect(),
            edges: edges
                .iter()
                .map(|(f, t)| MapEdge {
                    from: (*f).into(),
                    to: (*t).into(),
                    kind: "link".into(),
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn centered_tree_uses_shortest_paths() {
        let g = g(
            Some("c"),
            &["c", "a", "b", "d"],
            &[("c", "b"), ("a", "c"), ("a", "b"), ("b", "d")],
        );
        let t = spanning_tree(&g);
        assert_eq!(t.root, Some("c"));
        assert_eq!(t.children_of(Some("c")), ["a", "b"]);
        assert_eq!(t.children_of(Some("b")), ["d"]);
        assert!(
            t.children_of(Some("a")).is_empty(),
            "a-b would close a cycle"
        );
    }

    #[test]
    fn forest_roots_by_degree() {
        let g = g(
            None,
            &["x", "hub", "y", "lone"],
            &[("hub", "x"), ("y", "hub")],
        );
        let t = spanning_tree(&g);
        assert_eq!(t.root, None);
        assert_eq!(t.children_of(None), ["hub", "lone"]);
        assert_eq!(t.children_of(Some("hub")), ["x", "y"]);
    }
}
