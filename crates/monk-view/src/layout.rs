//! Node positions for a subgraph, computed here rather than in a page
//! script: a force-directed layout (Fruchterman-Reingold with a pull to
//! the middle, so separate pieces stay near each other). The same graph
//! always gets the same picture. The desktop app draws the result as SVG.

use std::collections::HashMap;

use monk_graph::map::{NodeKind, Subgraph};
use serde::Serialize;

/// The drawing area positions fall in: `[0, SIZE]` on both axes.
pub const SIZE: f64 = 1000.0;
/// Room kept free at the edges for labels.
const MARGIN: f64 = 60.0;
const ROUNDS: usize = 220;

/// A node and where it goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LaidNode {
    /// The node's key: a note id, `?name` or `#tag`.
    pub key: String,
    /// Text to draw: a note's title, a missing note's name, `#tag`.
    pub label: String,
    /// Note, missing note or tag.
    pub kind: NodeKind,
    /// Vault-relative file path (notes only).
    pub path: Option<String>,
    /// Links in and out, in this subgraph.
    pub degree: usize,
    /// Horizontal position, in `[0, SIZE]`.
    pub x: f64,
    /// Vertical position, in `[0, SIZE]`.
    pub y: f64,
}

/// An edge between two laid-out nodes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LaidEdge {
    /// Indices in [`Laid::nodes`].
    pub from: usize,
    /// Index of the other end in [`Laid::nodes`].
    pub to: usize,
    /// `link`, `embed` or `tag`.
    pub kind: String,
}

/// A subgraph with a position for every node.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Laid {
    /// Nodes in the subgraph's order.
    pub nodes: Vec<LaidNode>,
    /// Edges between distinct nodes; self-links are left out.
    pub edges: Vec<LaidEdge>,
    /// The index of the center note, for a centered map.
    pub center: Option<usize>,
    /// The subgraph's limit cut nodes off.
    pub truncated: bool,
}

/// Place `g`'s nodes in a `SIZE` x `SIZE` square.
pub fn lay_out(g: &Subgraph) -> Laid {
    let index: HashMap<&str, usize> = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.key.as_str(), i))
        .collect();
    let edges: Vec<LaidEdge> = g
        .edges
        .iter()
        .filter_map(|e| {
            let (from, to) = (*index.get(e.from.as_str())?, *index.get(e.to.as_str())?);
            (from != to).then(|| LaidEdge {
                from,
                to,
                kind: e.kind.clone(),
            })
        })
        .collect();
    let mut degree = vec![0usize; g.nodes.len()];
    for e in &edges {
        degree[e.from] += 1;
        degree[e.to] += 1;
    }
    let center = g.center.as_deref().and_then(|c| index.get(c).copied());
    let pairs: Vec<(usize, usize)> = edges.iter().map(|e| (e.from, e.to)).collect();
    let at = positions(g.nodes.len(), &pairs, center);
    Laid {
        nodes: g
            .nodes
            .iter()
            .zip(at)
            .zip(degree)
            .map(|((n, (x, y)), degree)| LaidNode {
                key: n.key.clone(),
                label: n.label.clone(),
                kind: n.kind,
                path: n.path.clone(),
                degree,
                x,
                y,
            })
            .collect(),
        edges,
        center,
        truncated: g.truncated,
    }
}

/// Positions for `n` nodes joined by `edges`, scaled into the square.
/// `pinned` stays in the middle.
pub fn positions(n: usize, edges: &[(usize, usize)], pinned: Option<usize>) -> Vec<(f64, f64)> {
    if n == 0 {
        return Vec::new();
    }
    // Start on a sunflower spiral: spread out, and the same every time.
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let mut p: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let r = 10.0 * (i as f64 + 0.5).sqrt();
            let a = i as f64 * golden;
            (r * a.cos(), r * a.sin())
        })
        .collect();
    if let Some(c) = pinned {
        p[c] = (0.0, 0.0);
    }
    let k = (SIZE * SIZE / n as f64).sqrt() * 0.5;
    let mut heat = SIZE / 10.0;
    let cool = heat / ROUNDS as f64;
    let mut moves = vec![(0.0f64, 0.0f64); n];
    for _ in 0..ROUNDS {
        moves.iter_mut().for_each(|m| *m = (0.0, 0.0));
        // Every pair pushes apart.
        for i in 0..n {
            for j in i + 1..n {
                let (dx, dy) = (p[i].0 - p[j].0, p[i].1 - p[j].1);
                let d2 = (dx * dx + dy * dy).max(0.01);
                let f = k * k / d2;
                moves[i].0 += dx * f;
                moves[i].1 += dy * f;
                moves[j].0 -= dx * f;
                moves[j].1 -= dy * f;
            }
        }
        // Links pull together.
        for &(a, b) in edges {
            let (dx, dy) = (p[a].0 - p[b].0, p[a].1 - p[b].1);
            let d = (dx * dx + dy * dy).sqrt().max(0.1);
            let f = d / k;
            moves[a].0 -= dx * f;
            moves[a].1 -= dy * f;
            moves[b].0 += dx * f;
            moves[b].1 += dy * f;
        }
        for (i, m) in moves.iter().enumerate() {
            if Some(i) == pinned {
                continue;
            }
            // A pull to the middle keeps loose pieces near.
            let (gx, gy) = (
                m.0 - p[i].0 * 0.05 * k / 10.0,
                m.1 - p[i].1 * 0.05 * k / 10.0,
            );
            let len = (gx * gx + gy * gy).sqrt().max(1e-9);
            let step = len.min(heat);
            p[i].0 += gx / len * step;
            p[i].1 += gy / len * step;
        }
        heat = (heat - cool).max(1.0);
    }
    fit(&mut p, pinned);
    p
}

/// Scale and move positions into the square, keeping the aspect.
fn fit(p: &mut [(f64, f64)], pinned: Option<usize>) {
    let inner = SIZE - 2.0 * MARGIN;
    let mid = SIZE / 2.0;
    if p.len() == 1 {
        p[0] = (mid, mid);
        return;
    }
    // Centered on the pinned node, or on the box around them all.
    let (cx, cy) = match pinned {
        Some(c) => p[c],
        None => {
            let (x0, x1) = min_max(p.iter().map(|q| q.0));
            let (y0, y1) = min_max(p.iter().map(|q| q.1));
            ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
        }
    };
    let reach = p
        .iter()
        .map(|q| (q.0 - cx).abs().max((q.1 - cy).abs()))
        .fold(0.0f64, f64::max)
        .max(1e-9);
    let scale = inner / 2.0 / reach;
    for q in p.iter_mut() {
        *q = (mid + (q.0 - cx) * scale, mid + (q.1 - cy) * scale);
    }
}

fn min_max(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_graph::map::{MapEdge, MapNode};

    fn node(key: &str) -> MapNode {
        MapNode {
            key: key.into(),
            label: key.to_uppercase(),
            kind: NodeKind::Note,
            path: Some(format!("{key}.md")),
            tags: vec![],
            depth: None,
        }
    }

    fn edge(a: &str, b: &str) -> MapEdge {
        MapEdge {
            from: a.into(),
            to: b.into(),
            kind: "link".into(),
        }
    }

    fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
    }

    #[test]
    fn linked_nodes_sit_closer_than_unlinked_ones() {
        // Two triangles joined by one link.
        let g = Subgraph {
            center: None,
            nodes: ["a", "b", "c", "x", "y", "z"].map(node).to_vec(),
            edges: vec![
                edge("a", "b"),
                edge("b", "c"),
                edge("c", "a"),
                edge("x", "y"),
                edge("y", "z"),
                edge("z", "x"),
                edge("c", "x"),
            ],
            truncated: false,
        };
        let l = lay_out(&g);
        let at = |i: usize| (l.nodes[i].x, l.nodes[i].y);
        let inside = (dist(at(0), at(1)) + dist(at(3), at(4))) / 2.0;
        let across = (dist(at(0), at(4)) + dist(at(1), at(5))) / 2.0;
        assert!(inside < across, "{inside} < {across}");
        for n in &l.nodes {
            assert!(
                (MARGIN - 0.01..=SIZE - MARGIN + 0.01).contains(&n.x),
                "{n:?}"
            );
            assert!(
                (MARGIN - 0.01..=SIZE - MARGIN + 0.01).contains(&n.y),
                "{n:?}"
            );
        }
        assert_eq!(l.nodes[2].degree, 3);
        assert_eq!(l.edges.len(), 7);
        // The same graph, the same picture.
        assert_eq!(lay_out(&g), l);
    }

    #[test]
    fn the_center_note_sits_in_the_middle_and_odd_edges_are_dropped() {
        let g = Subgraph {
            center: Some("b".into()),
            nodes: ["a", "b", "c"].map(node).to_vec(),
            edges: vec![
                edge("a", "b"),
                edge("b", "c"),
                edge("b", "b"),
                edge("b", "gone"),
            ],
            truncated: true,
        };
        let l = lay_out(&g);
        assert_eq!(l.center, Some(1));
        assert_eq!((l.nodes[1].x, l.nodes[1].y), (SIZE / 2.0, SIZE / 2.0));
        assert_eq!(l.edges.len(), 2);
        assert!(l.truncated);
    }

    #[test]
    fn tiny_graphs() {
        assert!(positions(0, &[], None).is_empty());
        assert_eq!(positions(1, &[], None), [(SIZE / 2.0, SIZE / 2.0)]);
        let two = positions(2, &[(0, 1)], None);
        assert!(two.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
        assert!(dist(two[0], two[1]) > 1.0);
    }
}
