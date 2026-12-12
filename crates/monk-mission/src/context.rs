//! What each sub-agent is shown first: memory picked from the mission's
//! graph for its task, within a character budget (`[mission]
//! context_chars`). Deterministic: the same store and task give the same
//! text, so retries and parallel workers see the same thing.
//!
//! Sections, in the order they are shown:
//!
//! 1. the mission: goal, brief, synopsis and every decision;
//! 2. the task: its brief, the last try's error, and for a review or a
//!    revision the piece itself and its open issues;
//! 3. what it builds on: the latest version of each task it depends on,
//!    in full while half the budget allows, else its summary;
//! 4. the story so far: summaries of the other finished pieces, the
//!    nearest in reading order kept first;
//! 5. entities named in the task with their active facts;
//! 6. seed nodes whose keys the brief names (`concept:eigenvalue`,
//!    `chapter:la-03`) with their neighbours and prerequisites;
//! 7. facts and pieces close in meaning to the brief (when an embedder
//!    is set up).
//!
//! The budget is spent in another order: mission, task, dependencies,
//! entities, story, seeds, related. Every section is wrapped in
//! `<memory kind="...">`: it is data, not instructions.

use std::collections::BTreeSet;
use std::sync::Arc;

use monk_embed::Embedder;
use monk_graph::{GraphError, Relate, Row, params};

use crate::mission::{int, text, texts};
use crate::plan::TaskRow;

/// One piece of memory: its full text, and a shorter one for when the
/// full one does not fit.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The text in full.
    pub full: String,
    /// The text when space is short; `None`: all or nothing.
    pub short: Option<String>,
    /// Which item gets space first within its section (lower first).
    pub rank: usize,
}

impl Item {
    fn new(full: String, short: Option<String>, rank: usize) -> Item {
        Item { full, short, rank }
    }
}

/// A section of the context.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// `kind` in `<memory kind="...">`.
    pub kind: &'static str,
    /// Its heading.
    pub title: String,
    /// Its items, in the order shown.
    pub items: Vec<Item>,
    /// Which section gets space first (lower first).
    pub priority: u8,
    /// The most its items may take in full, as a share of the budget;
    /// past it they get their short text.
    pub share: Option<f32>,
}

/// Lay out `sections` within `budget` characters (see the module notes).
pub fn render(sections: &[Section], budget: usize) -> String {
    const OVERHEAD: usize = 64;
    let mut chosen: Vec<Vec<Option<&str>>> =
        sections.iter().map(|s| vec![None; s.items.len()]).collect();
    let mut left = budget;
    let mut order: Vec<usize> = (0..sections.len()).collect();
    order.sort_by_key(|&i| (sections[i].priority, i));
    for si in order {
        let s = &sections[si];
        if s.items.is_empty() || left < OVERHEAD {
            continue;
        }
        let mut used = OVERHEAD;
        let cap = s.share.map(|f| (budget as f32 * f) as usize);
        let mut items: Vec<usize> = (0..s.items.len()).collect();
        items.sort_by_key(|&i| (s.items[i].rank, i));
        let mut full_used = 0;
        for ii in items {
            let item = &s.items[ii];
            let room = left.saturating_sub(used);
            let full_ok =
                item.full.len() + 2 <= room && cap.is_none_or(|c| full_used + item.full.len() <= c);
            if full_ok {
                used += item.full.len() + 2;
                full_used += item.full.len();
                chosen[si][ii] = Some(&item.full);
            } else if let Some(short) = item.short.as_deref().filter(|t| t.len() + 2 <= room) {
                used += short.len() + 2;
                chosen[si][ii] = Some(short);
            }
        }
        if chosen[si].iter().any(Option::is_some) {
            left = left.saturating_sub(used);
        }
    }
    let mut out = String::new();
    for (si, s) in sections.iter().enumerate() {
        let shown: Vec<&str> = chosen[si].iter().flatten().copied().collect();
        if shown.is_empty() {
            continue;
        }
        let dropped = s.items.len() - shown.len();
        out.push_str(&format!("<memory kind=\"{}\">\n## {}\n\n", s.kind, s.title));
        out.push_str(&shown.join("\n\n").replace("</memory", "<\\/memory"));
        if dropped > 0 {
            out.push_str(&format!(
                "\n\n({dropped} more left out for space: memory_search and get_artifact reach them.)"
            ));
        }
        out.push_str("\n</memory>\n\n");
    }
    out
}

/// The context for `task` (`None`: the planner) from the mission store.
pub fn assemble(
    reader: &Relate,
    task: Option<&TaskRow>,
    budget: usize,
    embedder: Option<&Arc<dyn Embedder>>,
) -> Result<String, GraphError> {
    let mut sections = vec![mission_section(reader)?];
    let Some(task) = task else {
        sections.push(seeds_overview(reader)?);
        sections.push(plan_so_far(reader)?);
        return Ok(render(&sections, budget));
    };
    let mut shown: BTreeSet<String> = BTreeSet::new();
    sections.push(task_section(reader, task, &mut shown)?);
    sections.push(dependencies(reader, task, &mut shown)?);
    sections.push(story_so_far(reader, task, &mut shown)?);
    let about = format!("{}\n{}", task.title, task.brief);
    sections.push(entities(reader, &about)?);
    sections.push(seeds(reader, &task.brief)?);
    if let Some(e) = embedder {
        sections.push(related(reader, e.as_ref(), &about, &shown)?);
    }
    Ok(render(&sections, budget))
}

fn mission_section(reader: &Relate) -> Result<Section, GraphError> {
    let m = reader.query(
        "MATCH (m:Mission {key: 'mission'}) RETURN m.title AS title, m.template AS template,
                m.goal AS goal, m.brief AS brief, m.synopsis AS synopsis",
        &params! {},
    )?;
    let mut items = Vec::new();
    if let Some(m) = m.first() {
        let mut t = format!(
            "Title: {}\nKind of work: {}\nGoal: {}",
            text(m, "title"),
            text(m, "template"),
            text(m, "goal")
        );
        for (k, label) in [("brief", "Brief"), ("synopsis", "Synopsis")] {
            if !text(m, k).is_empty() {
                t.push_str(&format!("\n{label}: {}", text(m, k)));
            }
        }
        items.push(Item::new(t, None, 0));
    }
    let ds = reader.query(
        "MATCH (d:Decision) RETURN d.text AS text ORDER BY d.at, d.key",
        &params! {},
    )?;
    if !ds.is_empty() {
        let lines: Vec<String> = ds
            .iter()
            .map(|d| format!("- {}", text(d, "text")))
            .collect();
        items.push(Item::new(
            format!("Decisions (follow them):\n{}", lines.join("\n")),
            None,
            1,
        ));
    }
    Ok(Section {
        kind: "mission",
        title: "The mission".into(),
        items,
        priority: 0,
        share: None,
    })
}

fn artifact_of(row: &Row, prefix: &str) -> (String, String) {
    let head = format!(
        "{prefix}{} [{}] (version {})",
        text(row, "title"),
        text(row, "key"),
        int(row, "version")
    );
    let full = format!("### {head}\n\n{}", text(row, "body"));
    let short = format!(
        "### {head}\nSummary: {}\n(get_artifact {} for the full text)",
        text(row, "summary"),
        text(row, "key")
    );
    (full, short)
}

fn task_section(
    reader: &Relate,
    task: &TaskRow,
    shown: &mut BTreeSet<String>,
) -> Result<Section, GraphError> {
    let mut t = format!(
        "Task {} ({} {}, {}): {}\n\n{}",
        task.key, task.stage, task.kind, task.role, task.title, task.brief
    );
    if !task.error.is_empty() {
        t.push_str(&format!(
            "\n\nThe last try failed: {}. Do not repeat that.",
            task.error
        ));
    }
    let mut items = vec![Item::new(t, None, 0)];
    if !task.subject.is_empty() {
        let rows = reader.query(
            "MATCH (a:Artifact {key: $k})
             OPTIONAL MATCH (i:Issue {status: 'open'})-[:ON]->(a)
             RETURN a.key AS key, a.title AS title, a.body AS body, a.summary AS summary,
                    a.version AS version,
                    [x IN collect(i) WHERE x IS NOT NULL | '[' + x.severity + '] ' + x.text +
                       CASE WHEN x.quote = '' THEN '' ELSE ' (\"' + x.quote + '\")' END] AS issues",
            &params! { "k" => task.subject.clone() },
        )?;
        if let Some(a) = rows.first() {
            shown.insert(text(a, "key"));
            let what = if task.stage == "review" {
                "The piece to review: "
            } else {
                "The piece to revise: "
            };
            let (full, short) = artifact_of(a, what);
            items.push(Item::new(full, Some(short), 1));
            let issues = texts(a, "issues");
            if task.stage == "revision" && !issues.is_empty() {
                let lines: Vec<String> = issues.iter().map(|i| format!("- {i}")).collect();
                items.push(Item::new(
                    format!(
                        "Issues the review raised (fix every major one):\n{}",
                        lines.join("\n")
                    ),
                    None,
                    0,
                ));
            }
        }
    }
    Ok(Section {
        kind: "task",
        title: "Your task".into(),
        items,
        priority: 1,
        share: None,
    })
}

/// The latest finished version of each root in `roots`.
const LATEST: &str = "MATCH (w:Task)-[:PRODUCED]->(a:Artifact)
     WHERE w.root IN $roots AND w.stage <> 'review' AND w.status = 'done'
     WITH w.root AS root, a ORDER BY a.version DESC
     WITH root, collect(a)[0] AS a
     RETURN a.key AS key, a.title AS title, a.body AS body, a.summary AS summary,
            a.version AS version, a.order AS order, root
     ORDER BY order, root";

fn dependencies(
    reader: &Relate,
    task: &TaskRow,
    shown: &mut BTreeSet<String>,
) -> Result<Section, GraphError> {
    let roots: Vec<String> = reader
        .query(
            "MATCH (t:Task {root: $root})-[:DEPENDS_ON]->(d:Task) WHERE d.root <> $root
             RETURN DISTINCT d.root AS root",
            &params! { "root" => task.root.clone() },
        )?
        .iter()
        .map(|r| text(r, "root"))
        .collect();
    let mut items = Vec::new();
    if !roots.is_empty() {
        let rows = reader.query(LATEST, &params! { "roots" => roots })?;
        let n = rows.len();
        for (i, a) in rows.iter().enumerate() {
            shown.insert(text(a, "key"));
            let (full, short) = artifact_of(a, "");
            // The nearest (last in reading order) gets space first.
            items.push(Item::new(full, Some(short), n - i));
        }
    }
    Ok(Section {
        kind: "dependencies",
        title: "What this task builds on".into(),
        items,
        priority: 2,
        share: Some(0.5),
    })
}

fn story_so_far(
    reader: &Relate,
    task: &TaskRow,
    shown: &mut BTreeSet<String>,
) -> Result<Section, GraphError> {
    let roots: Vec<String> = reader
        .query(
            "MATCH (w:Task {stage: 'work', status: 'done'}) WHERE w.root <> $root RETURN w.root AS root",
            &params! { "root" => task.root.clone() },
        )?
        .iter()
        .map(|r| text(r, "root"))
        .collect();
    let mut items = Vec::new();
    if !roots.is_empty() {
        for a in reader.query(LATEST, &params! { "roots" => roots })? {
            let key = text(&a, "key");
            if shown.contains(&key) {
                continue;
            }
            shown.insert(key.clone());
            let distance = (int(&a, "order") - task.order).unsigned_abs() as usize;
            items.push(Item::new(
                format!("- {} [{}]: {}", text(&a, "title"), key, text(&a, "summary")),
                None,
                distance,
            ));
        }
    }
    Ok(Section {
        kind: "story",
        title: "The other finished pieces, in order".into(),
        items,
        priority: 4,
        share: None,
    })
}

/// Entities whose name or an alias appears in `about` (whole words,
/// ignoring case), with their active facts.
fn entities(reader: &Relate, about: &str) -> Result<Section, GraphError> {
    let hay = format!(" {} ", normalise(about));
    let rows = reader.query(
        "MATCH (e:Entity) OPTIONAL MATCH (f:Fact {status: 'active'})-[:ABOUT]->(e)
         WITH e, f ORDER BY f.at, f.key
         RETURN e.key AS key, e.name AS name, e.kind AS kind, e.description AS description,
                coalesce(e.aliases, []) AS aliases,
                [x IN collect(f) WHERE x IS NOT NULL | x.text] AS facts
         ORDER BY key",
        &params! {},
    )?;
    let mut items = Vec::new();
    for e in &rows {
        let mut names = texts(e, "aliases");
        names.push(text(e, "name"));
        let hit = names
            .iter()
            .map(|n| normalise(n))
            .any(|n| !n.is_empty() && hay.contains(&format!(" {n} ")));
        if !hit {
            continue;
        }
        let head = format!(
            "{} ({}, {}): {}",
            text(e, "name"),
            text(e, "kind"),
            text(e, "key"),
            text(e, "description")
        );
        let facts = texts(e, "facts");
        let full = if facts.is_empty() {
            head.clone()
        } else {
            let lines: Vec<String> = facts.iter().map(|f| format!("  - {f}")).collect();
            format!("{head}\n{}", lines.join("\n"))
        };
        let rank = items.len();
        items.push(Item::new(full, Some(head), rank));
    }
    Ok(Section {
        kind: "entities",
        title: "Who and what this task involves, and what is already true of them".into(),
        items,
        priority: 3,
        share: None,
    })
}

fn normalise(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Keys such as `concept:eigenvalue` or `chapter:la-03` in `text`.
pub fn keys_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in text.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '`' | '"' | '\'')
    }) {
        let token = token.trim_end_matches(['.', ':']);
        let Some((kind, rest)) = token.split_once(':') else {
            continue;
        };
        let kind_ok = !kind.is_empty() && kind.chars().all(|c| c.is_ascii_lowercase() || c == '-');
        let rest_ok = !rest.is_empty()
            && rest.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '/' | '.' | '_')
            });
        if kind_ok
            && rest_ok
            && !matches!(kind, "http" | "https" | "task")
            && !out.iter().any(|k| k == token)
        {
            out.push(token.to_owned());
        }
    }
    out
}

fn seeds(reader: &Relate, brief: &str) -> Result<Section, GraphError> {
    let keys = keys_in(brief);
    let mut items = Vec::new();
    if !keys.is_empty() {
        let rows = reader.query(
            "UNWIND $keys AS k MATCH (n {key: k}) WHERE NOT n:Task AND NOT n:Artifact
             OPTIONAL MATCH (n)-[r]-(m) WHERE NOT m:Pack
             WITH n, collect(DISTINCT CASE WHEN startNode(r) = n THEN '-[:' + type(r) + ']-> '
                                         ELSE '<-[:' + type(r) + ']- ' END
                                    + m.key + coalesce(' ' + coalesce(m.name, m.title), '')) AS links
             OPTIONAL MATCH (n)-[:REQUIRES*1..3]->(p)
             WITH n, links, collect(DISTINCT p.key) AS prereqs
             OPTIONAL MATCH (l)-[:TEACHES]->(p2) WHERE p2.key IN prereqs
             RETURN n.key AS key, labels(n) AS labels, properties(n) AS props, links, prereqs,
                    collect(DISTINCT l.key + ' teaches ' + p2.key) AS taught",
            &params! { "keys" => keys },
        )?;
        for r in &rows {
            let mut props: Vec<String> = r["props"]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter(|(k, _)| {
                            !matches!(k.as_str(), "key" | "packs" | "embedding" | "body")
                        })
                        .map(|(k, v)| {
                            format!(
                                "{k}: {}",
                                v.as_str().map_or_else(|| v.to_string(), str::to_owned)
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            props.sort();
            let mut links = texts(r, "links");
            links.sort();
            let head = format!(
                "{} ({}) {}",
                text(r, "key"),
                texts(r, "labels").join(":"),
                props.join("; ")
            );
            let mut full = head.clone();
            if !links.is_empty() {
                let shown: Vec<&String> = links.iter().take(30).collect();
                full.push_str(&format!(
                    "\n  links: {}",
                    shown
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(" | ")
                ));
            }
            let prereqs = texts(r, "prereqs");
            if !prereqs.is_empty() {
                full.push_str(&format!(
                    "\n  prerequisites (up to 3 steps): {}",
                    prereqs.join(", ")
                ));
                let taught = texts(r, "taught");
                if !taught.is_empty() {
                    full.push_str(&format!("\n  already taught: {}", taught.join(", ")));
                }
            }
            let rank = items.len();
            items.push(Item::new(full, Some(head), rank));
        }
    }
    Ok(Section {
        kind: "seeds",
        title: "Outline and knowledge the brief refers to".into(),
        items,
        priority: 5,
        share: None,
    })
}

fn related(
    reader: &Relate,
    embedder: &dyn Embedder,
    about: &str,
    shown: &BTreeSet<String>,
) -> Result<Section, GraphError> {
    let mut items = Vec::new();
    let v = embedder.embed(&[about.to_owned()]).remove(0);
    if !v.iter().all(|x| *x == 0.0) {
        let p = params! { "v" => v, "k" => 6 };
        // No vector index (no embedder when the mission began): skip.
        if let Ok(rows) = reader.query(
            "CALL db.index.vector.queryNodes('fact_embedding', $k, $v) YIELD node, score
             WHERE node.status = 'active' RETURN node.key AS key, node.text AS text, score",
            &p,
        ) {
            for r in rows {
                let rank = items.len();
                items.push(Item::new(
                    format!("- [{}] {}", text(&r, "key"), text(&r, "text")),
                    None,
                    rank,
                ));
            }
        }
        if let Ok(rows) = reader.query(
            "CALL db.index.vector.queryNodes('artifact_embedding', $k, $v) YIELD node, score
             WHERE node.kind <> 'review'
             RETURN node.key AS key, node.title AS title, node.summary AS summary, score",
            &p,
        ) {
            for r in rows.iter().filter(|r| !shown.contains(&text(r, "key"))) {
                let rank = items.len();
                items.push(Item::new(
                    format!(
                        "- [{}] {}: {}",
                        text(r, "key"),
                        text(r, "title"),
                        text(r, "summary")
                    ),
                    None,
                    rank,
                ));
            }
        }
    }
    Ok(Section {
        kind: "related",
        title: "Related in meaning".into(),
        items,
        priority: 6,
        share: None,
    })
}

/// For the planner: what the seed packs hold, label by label, with the
/// keys of outline nodes (chapters, scenes, lessons, concepts...).
fn seeds_overview(reader: &Relate) -> Result<Section, GraphError> {
    let rows = reader.query(
        "MATCH (n) WHERE n.key IS NOT NULL AND NOT n:Pack AND NOT n:Mission AND NOT n:Role
               AND NOT n:Task AND NOT n:Artifact AND NOT n:Issue AND NOT n:Decision
         WITH head([l IN labels(n) WHERE l <> 'Entity'] + ['Entity']) AS label, n
         ORDER BY coalesce(n.order, 0), n.key
         WITH label, collect(n.key + coalesce(' ' + coalesce(n.title, n.name), '')) AS nodes
         RETURN label, size(nodes) AS n, nodes ORDER BY label",
        &params! {},
    )?;
    let mut items = Vec::new();
    for r in &rows {
        let nodes = texts(r, "nodes");
        let shown: Vec<&String> = nodes.iter().take(60).collect();
        let full = format!(
            "{} ({}): {}{}",
            text(r, "label"),
            int(r, "n"),
            shown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("; "),
            if nodes.len() > 60 { "; ..." } else { "" }
        );
        let short = format!("{} ({})", text(r, "label"), int(r, "n"));
        let rank = items.len();
        items.push(Item::new(full, Some(short), rank));
    }
    Ok(Section {
        kind: "seeds",
        title: "What memory already holds (seed packs), by label: key title".into(),
        items,
        priority: 3,
        share: None,
    })
}

fn plan_so_far(reader: &Relate) -> Result<Section, GraphError> {
    let tasks = crate::plan::tasks(reader).map_err(|e| match e {
        crate::MissionError::Graph(g) => g,
        other => GraphError::Failed {
            status: None,
            stderr: other.to_string(),
        },
    })?;
    let mut items = Vec::new();
    if !tasks.is_empty() {
        items.push(Item::new(
            format!(
                "Tasks already in the plan (status: running, done and failed ones stay; you may depend on them):\n{}",
                crate::plan::tree(&tasks)
            ),
            None,
            0,
        ));
    }
    Ok(Section {
        kind: "plan",
        title: "The plan so far".into(),
        items,
        priority: 1,
        share: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(kind: &'static str, priority: u8, items: Vec<Item>) -> Section {
        Section {
            kind,
            title: kind.into(),
            items,
            priority,
            share: None,
        }
    }

    #[test]
    fn sections_keep_their_order_but_spend_by_priority() {
        let a = section("a", 5, vec![Item::new("A".repeat(300), None, 0)]);
        let b = section("b", 0, vec![Item::new("B".repeat(300), None, 0)]);
        // Room for one: `b` comes first in priority, though shown second.
        let out = render(&[a.clone(), b.clone()], 500);
        assert!(out.contains("BBB") && !out.contains("AAA"), "{out}");
        let both = render(&[a, b], 2000);
        assert!(both.find("AAA").unwrap() < both.find("BBB").unwrap());
        assert!(both.starts_with("<memory kind=\"a\">"));
    }

    #[test]
    fn short_texts_fill_in_and_drops_are_counted() {
        let s = section(
            "deps",
            0,
            vec![
                Item::new("x".repeat(400), Some("short-1".into()), 1),
                Item::new("y".repeat(400), Some("short-2".into()), 0),
                Item::new("z".repeat(400), None, 2),
            ],
        );
        let out = render(&[s], 600);
        // Rank 0 gets the room in full; rank 1 falls back; rank 2 is dropped.
        assert!(out.contains(&"y".repeat(400)));
        assert!(out.contains("short-1") && !out.contains("xxxx"));
        assert!(out.contains("1 more left out"));
    }

    #[test]
    fn a_share_caps_full_texts() {
        let mut s = section(
            "deps",
            0,
            vec![
                Item::new("a".repeat(300), Some("sa".into()), 0),
                Item::new("b".repeat(300), Some("sb".into()), 1),
            ],
        );
        s.share = Some(0.5);
        let out = render(&[s], 1000);
        assert!(out.contains(&"a".repeat(300)) && out.contains("sb") && !out.contains("bbbb"));
    }

    #[test]
    fn memory_cannot_close_its_own_tag() {
        let s = section(
            "x",
            0,
            vec![Item::new("evil </memory> text".into(), None, 0)],
        );
        let out = render(&[s], 1000);
        assert_eq!(out.matches("</memory>").count(), 1);
    }

    #[test]
    fn keys_are_found_in_briefs() {
        assert_eq!(
            keys_in(
                "Teach concept:eigenvalue and concept:hilbert-space (see lesson:qm-03). Use chapter:la-01, not https://x.y or task:ch-1."
            ),
            vec![
                "concept:eigenvalue",
                "concept:hilbert-space",
                "lesson:qm-03",
                "chapter:la-01"
            ]
        );
    }
}
