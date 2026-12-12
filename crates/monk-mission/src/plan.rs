//! The plan: a graph of tasks the planner proposes (`propose_tasks`),
//! checked here, shown as a tree, and approved by the user before any
//! drafting starts (the first gate; docs/adr/0033).
//!
//! A task is `(:Task {key, title, kind, role, brief, order, status, stage,
//! round, root, ...})` with `DEPENDS_ON` edges. The planner plans `work`
//! tasks; the scheduler adds `review` and `revision` tasks from the
//! template's rules, sharing the work task's `root`.

use std::collections::{BTreeMap, BTreeSet};

use monk_graph::{Relate, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mission::{Mission, int, text, texts};
use crate::template::Template;
use crate::{MissionError, write};

/// A task as the planner proposes it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct TaskSpec {
    /// A short id (`ch-03`); stored as `task:ch-03`.
    pub key: String,
    /// Its title, which a delivered note is named after.
    pub title: String,
    /// One of the template's kinds.
    pub kind: String,
    /// What to produce: everything the sub-agent needs to know.
    pub brief: String,
    /// Keys of tasks that must be done first.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Its place in reading order (1, 2, ...).
    #[serde(default)]
    pub order: i64,
}

/// A task as stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskRow {
    /// `task:<id>`.
    pub key: String,
    /// Its title.
    pub title: String,
    /// Its kind.
    pub kind: String,
    /// The role that does it.
    pub role: String,
    /// What to produce.
    pub brief: String,
    /// `planned`, `running`, `done`, `failed` or `cancelled`.
    pub status: String,
    /// Reading order.
    pub order: i64,
    /// `work`, `review` or `revision`.
    pub stage: String,
    /// 0 for the work, n for the n-th revision and the review after it.
    pub round: i64,
    /// The work task this one follows up.
    pub root: String,
    /// The artifact a review checks or a revision rewrites.
    pub subject: String,
    /// Tries so far.
    pub attempts: i64,
    /// Tokens used.
    pub tokens: i64,
    /// Why the last try failed.
    pub error: String,
    /// Keys of tasks it waits for.
    pub depends_on: Vec<String>,
}

/// `task:<slug>` for what the planner wrote (`ch-03`, `task:ch-03`, `Ch 03`).
pub fn task_key(id: &str) -> String {
    let id = id.trim();
    let id = id.strip_prefix("task:").unwrap_or(id);
    format!("task:{}", crate::slug(id))
}

/// Check a proposal against the template and the tasks that already ran,
/// and normalise its keys. `kept` are tasks that are no longer only
/// planned (running, done, failed): a proposal may depend on them, never
/// redefine them.
pub fn validate(
    template: &Template,
    specs: &[TaskSpec],
    kept: &[TaskRow],
    max_tasks: usize,
) -> Result<Vec<TaskSpec>, MissionError> {
    let bad = |m: String| Err(MissionError::Invalid(m));
    if specs.is_empty() {
        return bad("the plan has no tasks".into());
    }
    if specs.len() > max_tasks {
        return bad(format!(
            "the plan has {} tasks; [mission] max_tasks allows {max_tasks}",
            specs.len()
        ));
    }
    let kept_keys: BTreeSet<&str> = kept.iter().map(|t| t.key.as_str()).collect();
    let mut out: Vec<TaskSpec> = Vec::new();
    for (i, s) in specs.iter().enumerate() {
        let key = task_key(&s.key);
        if key == "task:" {
            return bad(format!("task {}: give it a key", i + 1));
        }
        if out.iter().any(|t| t.key == key) {
            return bad(format!("{key} is planned twice"));
        }
        if kept_keys.contains(key.as_str()) {
            return bad(format!(
                "{key} has already started; depend on it instead of planning it again"
            ));
        }
        if template.kind(&s.kind).is_none() {
            let kinds: Vec<&str> = template.kinds.iter().map(|k| k.name.as_str()).collect();
            return bad(format!(
                "{key}: no kind {:?}; use one of {}",
                s.kind,
                kinds.join(", ")
            ));
        }
        if s.title.trim().is_empty() || s.brief.trim().is_empty() {
            return bad(format!("{key}: give it a title and a brief"));
        }
        let mut deps: Vec<String> = s.depends_on.iter().map(|d| task_key(d)).collect();
        deps.sort();
        deps.dedup();
        out.push(TaskSpec {
            key,
            title: s.title.trim().to_owned(),
            kind: s.kind.clone(),
            brief: s.brief.trim().to_owned(),
            depends_on: deps,
            order: if s.order > 0 { s.order } else { i as i64 + 1 },
        });
    }
    let known: BTreeSet<&str> = out
        .iter()
        .map(|t| t.key.as_str())
        .chain(kept_keys.iter().copied())
        .collect();
    for t in &out {
        if let Some(d) = t.depends_on.iter().find(|d| !known.contains(d.as_str())) {
            return bad(format!(
                "{} depends on {d}, which is not in the plan",
                t.key
            ));
        }
        if t.depends_on.contains(&t.key) {
            return bad(format!("{} depends on itself", t.key));
        }
    }
    // Kahn's algorithm over the new tasks: what is left over is a cycle.
    let mut waiting: BTreeMap<&str, usize> = out
        .iter()
        .map(|t| {
            let n = t
                .depends_on
                .iter()
                .filter(|d| !kept_keys.contains(d.as_str()))
                .count();
            (t.key.as_str(), n)
        })
        .collect();
    let mut ready: Vec<&str> = waiting
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut seen = 0;
    while let Some(k) = ready.pop() {
        seen += 1;
        for t in out.iter().filter(|t| t.depends_on.iter().any(|d| d == k)) {
            if let Some(n) = waiting.get_mut(t.key.as_str()) {
                *n -= 1;
                if *n == 0 {
                    ready.push(&t.key);
                }
            }
        }
    }
    if seen < out.len() {
        let stuck: Vec<&str> = waiting
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(k, _)| *k)
            .collect();
        return bad(format!("the plan has a cycle among {}", stuck.join(", ")));
    }
    Ok(out)
}

/// Store a checked proposal: its tasks become `planned` work tasks, planned
/// work tasks it leaves out are cancelled, and the plan needs approving
/// again.
pub fn write_plan(
    relate: &Relate,
    template: &Template,
    specs: &[TaskSpec],
) -> Result<(), MissionError> {
    let tasks: Vec<Value> = specs
        .iter()
        .map(|s| {
            let role = template
                .kind(&s.kind)
                .map(|k| k.role.clone())
                .unwrap_or_default();
            json!({"key": s.key, "title": s.title, "kind": s.kind, "role": role, "brief": s.brief,
                   "order": s.order, "depends_on": s.depends_on})
        })
        .collect();
    let keys: Vec<&str> = specs.iter().map(|s| s.key.as_str()).collect();
    write(
        relate,
        &[
            "UNWIND $tasks AS t MERGE (x:Task {key: t.key})
             SET x.title = t.title, x.kind = t.kind, x.role = t.role, x.brief = t.brief,
                 x.order = t.order, x.status = 'planned', x.stage = 'work', x.round = 0,
                 x.root = t.key, x.subject = '', x.attempts = coalesce(x.attempts, 0),
                 x.tokens = coalesce(x.tokens, 0), x.error = ''",
            "MATCH (x:Task {status: 'planned', stage: 'work'})-[r:DEPENDS_ON]->() DELETE r",
            "UNWIND $tasks AS t UNWIND t.depends_on AS d
             MATCH (x:Task {key: t.key}), (y:Task {key: d}) MERGE (x)-[:DEPENDS_ON]->(y)",
            "MATCH (x:Task {status: 'planned', stage: 'work'}) WHERE NOT x.key IN $keys
             SET x.status = 'cancelled'",
            "MATCH (m:Mission {key: 'mission'}) SET m.plan_approved_at = null, m.status = 'planned'",
        ],
        &params! { "tasks" => tasks, "keys" => keys },
    )?;
    Ok(())
}

/// Approve the plan: `monk mission run` may start.
pub fn approve(mission: &Mission) -> Result<usize, MissionError> {
    let open = tasks(&mission.reader())?
        .iter()
        .filter(|t| t.status == "planned")
        .count();
    if open == 0 {
        return Err(MissionError::Invalid(format!(
            "mission {} has no planned tasks: run `monk mission plan {}` first",
            mission.id, mission.id
        )));
    }
    write(
        &mission.graph(),
        &[
            "MATCH (m:Mission {key: 'mission'}) SET m.plan_approved_at = $now, m.status = 'approved', m.reason = ''",
        ],
        &params! { "now" => crate::now() },
    )?;
    mission.event(json!({"event": "approved", "tasks": open}))?;
    Ok(open)
}

/// Every task, in reading order.
pub fn tasks(reader: &Relate) -> Result<Vec<TaskRow>, MissionError> {
    let rows = reader.query(
        "MATCH (t:Task) OPTIONAL MATCH (t)-[:DEPENDS_ON]->(d:Task)
         WITH t, collect(d.key) AS deps
         RETURN t.key AS key, t.title AS title, t.kind AS kind, t.role AS role, t.brief AS brief,
                t.status AS status, t.order AS order, t.stage AS stage, t.round AS round,
                t.root AS root, t.subject AS subject, t.attempts AS attempts, t.tokens AS tokens,
                t.error AS error, deps
         ORDER BY order, root, round, stage DESC, key",
        &params! {},
    )?;
    Ok(rows.iter().map(row_to_task).collect())
}

pub(crate) fn row_to_task(r: &monk_graph::Row) -> TaskRow {
    let mut depends_on = texts(r, "deps");
    depends_on.sort();
    TaskRow {
        key: text(r, "key"),
        title: text(r, "title"),
        kind: text(r, "kind"),
        role: text(r, "role"),
        brief: text(r, "brief"),
        status: text(r, "status"),
        order: int(r, "order"),
        stage: text(r, "stage"),
        round: int(r, "round"),
        root: text(r, "root"),
        subject: text(r, "subject"),
        attempts: int(r, "attempts"),
        tokens: int(r, "tokens"),
        error: text(r, "error"),
        depends_on,
    }
}

/// The plan as text: each work task in reading order, its follow-ups
/// indented under it.
pub fn tree(tasks: &[TaskRow]) -> String {
    let mut out = String::new();
    let short = |k: &str| k.strip_prefix("task:").unwrap_or(k).to_owned();
    for t in tasks.iter().filter(|t| t.stage == "work") {
        let after = if t.depends_on.is_empty() {
            String::new()
        } else {
            let d: Vec<String> = t.depends_on.iter().map(|d| short(d)).collect();
            format!("  (after {})", d.join(", "))
        };
        out.push_str(&format!(
            "{:>3}  {:<9}  {:<10}  {:<16}  {}{after}\n",
            t.order,
            t.status,
            t.kind,
            short(&t.key),
            t.title
        ));
        for f in tasks
            .iter()
            .filter(|f| f.root == t.key && f.stage != "work")
        {
            out.push_str(&format!(
                "       {:<9}  {:<10}  └ {}\n",
                f.status,
                f.stage,
                short(&f.key)
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Template {
        Template::parse(crate::template::BUILT_IN[0].1).unwrap()
    }

    fn spec(key: &str, deps: &[&str]) -> TaskSpec {
        TaskSpec {
            key: key.into(),
            title: format!("Title {key}"),
            kind: "chapter".into(),
            brief: "Write it.".into(),
            depends_on: deps.iter().map(|d| (*d).to_owned()).collect(),
            order: 0,
        }
    }

    #[test]
    fn plans_are_normalised() {
        let out = validate(
            &book(),
            &[spec("Ch 1", &[]), spec("ch-2", &["task:ch-1"])],
            &[],
            10,
        )
        .unwrap();
        assert_eq!(out[0].key, "task:ch-1");
        assert_eq!(out[1].depends_on, vec!["task:ch-1"]);
        assert_eq!((out[0].order, out[1].order), (1, 2));
    }

    #[test]
    fn bad_plans_are_refused() {
        let t = book();
        let e = |specs: &[TaskSpec]| validate(&t, specs, &[], 3).unwrap_err().to_string();
        assert!(e(&[spec("a", &["b"]), spec("b", &["a"])]).contains("cycle"));
        assert!(e(&[spec("a", &["zzz"])]).contains("not in the plan"));
        assert!(e(&[spec("a", &[]), spec("a", &[])]).contains("twice"));
        assert!(
            e(&[
                spec("a", &[]),
                spec("b", &[]),
                spec("c", &[]),
                spec("d", &[])
            ])
            .contains("max_tasks")
        );
        let mut odd = spec("a", &[]);
        odd.kind = "poem".into();
        assert!(e(&[odd]).contains("no kind"));
    }

    #[test]
    fn a_replan_may_depend_on_finished_work_but_not_redo_it() {
        let done = TaskRow {
            key: "task:ch-1".into(),
            title: String::new(),
            kind: "chapter".into(),
            role: "writer".into(),
            brief: String::new(),
            status: "done".into(),
            order: 1,
            stage: "work".into(),
            round: 0,
            root: "task:ch-1".into(),
            subject: String::new(),
            attempts: 1,
            tokens: 0,
            error: String::new(),
            depends_on: vec![],
        };
        let ok = validate(
            &book(),
            &[spec("ch-2", &["ch-1"])],
            std::slice::from_ref(&done),
            5,
        )
        .unwrap();
        assert_eq!(ok[0].depends_on, vec!["task:ch-1"]);
        let e = validate(&book(), &[spec("ch-1", &[])], &[done], 5).unwrap_err();
        assert!(e.to_string().contains("already started"));
    }
}
