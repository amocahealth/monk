//! Delivery, the second gate: finished pieces become `create_note`
//! proposals in `.monk/agent/pending/`, which the user reviews with
//! `monk proposals review` (or in the app). A mission never writes the
//! vault itself.
//!
//! A piece is ready when its kind is delivered, every task of its chain
//! (work, reviews, revisions) is finished, and its latest version has no
//! open major issue.

use std::path::Path;

use monk_graph::params;
use serde::Serialize;
use serde_json::json;

use crate::mission::{Mission, int, text, texts};
use crate::template::fill_path;
use crate::{MissionError, write};

/// One piece `deliver` handled.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Delivered {
    /// The work task.
    pub task: String,
    /// The artifact.
    pub artifact: String,
    /// The vault path proposed.
    pub path: String,
    /// The pending proposal's id; empty when skipped.
    pub pending: String,
    /// Why it was skipped, if it was.
    pub skipped: String,
}

/// Queue a `create_note` proposal for each ready piece (or only `task`'s).
/// A piece already queued is skipped unless `again`; one with open major
/// issues unless `force`.
pub fn deliver(
    vault_root: &Path,
    mission: &Mission,
    task: Option<&str>,
    again: bool,
    force: bool,
) -> Result<Vec<Delivered>, MissionError> {
    let reader = mission.reader();
    let title = reader
        .query(
            "MATCH (m:Mission {key: 'mission'}) RETURN m.title AS title",
            &params! {},
        )?
        .first()
        .map(|r| text(r, "title"))
        .unwrap_or_else(|| mission.id.clone());
    let only = task.map(crate::plan::task_key);
    let rows = reader.query(
        "MATCH (r:Task {stage: 'work'}) WHERE r.status = 'done' AND ($only IS NULL OR r.key = $only)
         OPTIONAL MATCH (f:Task {root: r.key}) WHERE NOT f.status IN ['done', 'cancelled']
         WITH r, count(f) AS open
         MATCH (w:Task {root: r.key})-[:PRODUCED]->(a:Artifact) WHERE w.stage <> 'review'
         WITH r, open, a ORDER BY a.version DESC
         WITH r, open, collect(a)[0] AS a
         OPTIONAL MATCH (i:Issue {severity: 'major', status: 'open'})-[:ON]->(a)
         OPTIONAL MATCH (a)-[:MENTIONS]->(e:Entity)
         RETURN r.key AS task, r.kind AS kind, r.order AS order, r.title AS title, open,
                a.key AS key, a.body AS body, a.summary AS summary, a.queued_path AS queued,
                count(DISTINCT i) AS majors, collect(DISTINCT e.name) AS mentions
         ORDER BY order, task",
        &params! { "only" => only.clone() },
    )?;
    if let Some(k) = &only
        && rows.is_empty()
    {
        return Err(MissionError::Invalid(format!(
            "{k} is not a finished work task"
        )));
    }
    let mut out = Vec::new();
    for r in &rows {
        let kind_name = text(r, "kind");
        let Some(kind) = mission.template.kind(&kind_name) else {
            continue;
        };
        let piece_title = text(r, "title");
        let path = fill_path(
            &kind.path,
            &title,
            &piece_title,
            &kind_name,
            int(r, "order"),
        );
        let mut d = Delivered {
            task: text(r, "task"),
            artifact: text(r, "key"),
            path: path.clone(),
            pending: String::new(),
            skipped: String::new(),
        };
        d.skipped = if !kind.deliver {
            format!("{kind_name} pieces are not delivered")
        } else if int(r, "open") > 0 {
            "its review or revision is not finished".into()
        } else if int(r, "majors") > 0 && !force {
            format!(
                "{} open major issue(s); --force delivers it anyway",
                int(r, "majors")
            )
        } else if !text(r, "queued").is_empty() && !again {
            format!("already queued as {}", text(r, "queued"))
        } else {
            String::new()
        };
        if !d.skipped.is_empty() {
            out.push(d);
            continue;
        }
        let content = note(
            &kind.note_type,
            &title,
            int(r, "order"),
            &text(r, "summary"),
            &texts(r, "mentions"),
            &piece_title,
            &text(r, "body"),
        );
        let input = json!({
            "path": path,
            "content": content,
            "reason": format!("Written by mission {} ({}), task {}.", mission.id, title, d.task),
        });
        d.pending = monk_agent::pending::save(
            vault_root,
            "create_note",
            &input,
            &format!("mission:{}", mission.id),
        )?;
        write(
            &mission.graph(),
            &[
                "MATCH (a:Artifact {key: $k}) SET a.queued_path = $path, a.queued_at = $now, a.pending = $id",
            ],
            &params! { "k" => d.artifact.clone(), "path" => path, "now" => crate::now(), "id" => d.pending.clone() },
        )?;
        mission.event(
            json!({"event": "delivered", "task": d.task, "path": d.path, "pending": d.pending}),
        )?;
        out.push(d);
    }
    Ok(out)
}

/// The note: frontmatter (JSON strings are valid YAML), then the piece
/// under its title unless it starts with one.
fn note(
    note_type: &str,
    mission: &str,
    order: i64,
    summary: &str,
    mentions: &[String],
    title: &str,
    body: &str,
) -> String {
    let q = |s: &str| serde_json::Value::String(s.to_owned()).to_string();
    let mut fm = String::from("---\n");
    if !note_type.is_empty() {
        fm.push_str(&format!("type: {}\n", q(note_type)));
    }
    fm.push_str(&format!("mission: {}\norder: {order}\n", q(mission)));
    if !summary.is_empty() {
        fm.push_str(&format!("summary: {}\n", q(summary)));
    }
    if !mentions.is_empty() {
        let mut m = mentions.to_vec();
        m.sort();
        let list: Vec<String> = m.iter().map(|x| q(x)).collect();
        fm.push_str(&format!("mentions: [{}]\n", list.join(", ")));
    }
    fm.push_str("---\n\n");
    let body = body.trim();
    if body.starts_with("# ") {
        format!("{fm}{body}\n")
    } else {
        format!("{fm}# {title}\n\n{body}\n")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn notes_have_quoted_frontmatter_and_a_title() {
        let n = super::note(
            "Chapter",
            "The \"Lighthouse\" Archive",
            3,
            "Mara: finds the map.",
            &["Mara Vell".into()],
            "Low Tide",
            "It was low tide.",
        );
        assert!(n.starts_with(
            "---\ntype: \"Chapter\"\nmission: \"The \\\"Lighthouse\\\" Archive\"\norder: 3\n"
        ));
        assert!(n.contains("summary: \"Mara: finds the map.\""));
        assert!(n.contains("mentions: [\"Mara Vell\"]"));
        assert!(n.ends_with("# Low Tide\n\nIt was low tide.\n"));
        let titled = super::note("", "m", 1, "", &[], "T", "# Own title\n\nText");
        assert!(titled.ends_with("---\n\n# Own title\n\nText\n"));
    }
}
