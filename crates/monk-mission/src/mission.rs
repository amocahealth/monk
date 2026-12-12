//! A mission on disk: `<vault>/.monk/missions/<id>/`, holding its Relate
//! store (`graph/`), its template as it was when it began
//! (`template.toml`), an event log (`events.jsonl`) and the sub-agents'
//! transcripts (`sessions/`).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use monk_core::Config;
use monk_graph::pack::{self, Prefer};
use monk_graph::{Relate, Row, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::template::{self, Template};
use crate::{MissionError, error::io};

/// Where a vault's missions are: `<vault>/.monk/missions`.
pub fn missions_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".monk").join("missions")
}

/// The files of one mission.
#[derive(Debug, Clone, PartialEq)]
pub struct Paths {
    /// `<vault>/.monk/missions/<id>`.
    pub dir: PathBuf,
    /// Its Relate store (a directory store).
    pub graph: PathBuf,
    /// One JSON line per thing that happened.
    pub events: PathBuf,
    /// The sub-agents' transcripts.
    pub sessions: PathBuf,
    /// Its template, as it was when the mission began.
    pub template: PathBuf,
}

impl Paths {
    /// The files of mission `id` in the vault at `vault_root`.
    pub fn of(vault_root: &Path, id: &str) -> Paths {
        let dir = missions_dir(vault_root).join(id);
        Paths {
            graph: dir.join("graph"),
            events: dir.join("events.jsonl"),
            sessions: dir.join("sessions"),
            template: dir.join("template.toml"),
            dir,
        }
    }
}

/// A mission's state, as `status` and `list` show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissionInfo {
    /// Its id (the folder name).
    pub id: String,
    /// Its title.
    pub title: String,
    /// The template it follows.
    pub template: String,
    /// What it is for.
    pub goal: String,
    /// `new`, `planned`, `approved`, `running`, `paused`, `blocked` or `done`.
    pub status: String,
    /// Why it stopped, when it is paused or blocked.
    pub reason: String,
    /// When the user approved the plan, if they have.
    pub plan_approved_at: Option<String>,
    /// The token budget.
    pub budget_tokens: u64,
    /// Tokens used so far.
    pub used_tokens: u64,
    /// When it was created.
    pub created_at: String,
    /// Tasks by status.
    pub tasks: BTreeMap<String, u64>,
}

/// An open mission.
#[derive(Debug, Clone)]
pub struct Mission {
    /// Its id.
    pub id: String,
    /// Its files.
    pub paths: Paths,
    /// Its template.
    pub template: Template,
    /// The `relate` program.
    pub relate_bin: PathBuf,
}

/// What `monk mission new` asks for.
#[derive(Debug, Clone, Default)]
pub struct NewMission {
    /// The template's name.
    pub template: String,
    /// What the mission is for, in the user's words.
    pub goal: String,
    /// Its title; empty: from the goal.
    pub title: String,
    /// More instructions for every sub-agent (audience, length, style).
    pub brief: String,
    /// Packs (`.rl`) composed into its memory first.
    pub seeds: Vec<PathBuf>,
    /// Its token budget; `None`: `[mission] budget_tokens`.
    pub budget_tokens: Option<u64>,
    /// The embedding size, for the vector indexes; `None`: none.
    pub embed_dim: Option<usize>,
}

impl Mission {
    /// A writable handle on the store. While `monk mission run` serves
    /// it, writes go through that server.
    pub fn graph(&self) -> Relate {
        Relate::new(&self.relate_bin, &self.paths.graph)
    }

    /// A read-only handle: a snapshot, beside a running writer.
    pub fn reader(&self) -> Relate {
        self.graph().read_only()
    }

    /// The mission's state.
    pub fn info(&self) -> Result<MissionInfo, MissionError> {
        let r = self.reader();
        let rows = r.query(
            "MATCH (m:Mission {key: 'mission'}) RETURN m.title AS title, m.template AS template,
                    m.goal AS goal, m.status AS status, m.reason AS reason,
                    m.plan_approved_at AS approved, m.budget_tokens AS budget,
                    m.used_tokens AS used, m.created_at AS created",
            &params! {},
        )?;
        let m = rows.first().ok_or_else(|| {
            MissionError::Invalid(format!("mission {}: no Mission node", self.id))
        })?;
        let mut tasks = BTreeMap::new();
        for row in r.query(
            "MATCH (t:Task) RETURN t.status AS status, count(*) AS n",
            &params! {},
        )? {
            tasks.insert(text(&row, "status"), int(&row, "n") as u64);
        }
        Ok(MissionInfo {
            id: self.id.clone(),
            title: text(m, "title"),
            template: text(m, "template"),
            goal: text(m, "goal"),
            status: text(m, "status"),
            reason: text(m, "reason"),
            plan_approved_at: m["approved"].as_str().map(str::to_owned),
            budget_tokens: int(m, "budget") as u64,
            used_tokens: int(m, "used") as u64,
            created_at: text(m, "created"),
            tasks,
        })
    }

    /// Append `event` (with the time) to `events.jsonl`.
    pub fn event(&self, mut event: Value) -> Result<(), MissionError> {
        if let Some(o) = event.as_object_mut() {
            o.insert("at".into(), json!(crate::now()));
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.paths.events)
            .map_err(io(&self.paths.events))?;
        writeln!(f, "{event}").map_err(io(&self.paths.events))
    }

    /// The last `n` events, oldest first.
    pub fn events(&self, n: usize) -> Result<Vec<Value>, MissionError> {
        let text = match std::fs::read_to_string(&self.paths.events) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(&self.paths.events)(e)),
        };
        let all: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        Ok(all[all.len().saturating_sub(n)..].to_vec())
    }

    /// Write the mission's memory as a pack bundle at `out` (`.rl`): it
    /// composes like any other pack (`monk pack compose`).
    pub fn export(&self, out: &Path, force: bool) -> Result<pack::CheckReport, MissionError> {
        let info = self.info()?;
        let seeds = self
            .reader()
            .query(
                "MATCH (m:Mission {key: 'mission'}) RETURN m.seeds AS seeds",
                &params! {},
            )?
            .first()
            .map(|r| texts(r, "seeds"))
            .unwrap_or_default();
        let pack = pack::PackInfo {
            key: format!("pack:mission-{}", self.id),
            name: format!("mission-{}", self.id),
            version: "1.0".into(),
            description: format!("{} (a {} mission)", info.title, info.template),
            requires: Vec::new(),
            schema: crate::schema::statements(),
            built_with: self.graph().version().unwrap_or_default(),
            built_at: crate::now(),
            composed_of: seeds,
        };
        Ok(pack::export_store(
            &self.relate_bin,
            &self.paths.graph,
            out,
            &pack,
            force,
        )?)
    }

    /// A task (`task:...` or its short id) with its latest piece, or an
    /// artifact (`artifact:...`) with its issues, as text.
    pub fn show(&self, key: &str) -> Result<String, MissionError> {
        let r = self.reader();
        let key = if key.starts_with("artifact:") {
            key.to_owned()
        } else {
            crate::plan::task_key(key)
        };
        let mut out = String::new();
        if key.starts_with("task:") {
            let t = crate::plan::tasks(&r)?
                .into_iter()
                .find(|t| t.key == key)
                .ok_or_else(|| MissionError::Invalid(format!("no task {key}")))?;
            out.push_str(&format!(
                "{} ({} {}, {}): {}\nstatus: {}  order: {}  round: {}  attempts: {}  tokens: {}\n",
                t.key,
                t.stage,
                t.kind,
                t.role,
                t.title,
                t.status,
                t.order,
                t.round,
                t.attempts,
                t.tokens
            ));
            if !t.depends_on.is_empty() {
                out.push_str(&format!("after: {}\n", t.depends_on.join(", ")));
            }
            if !t.error.is_empty() {
                out.push_str(&format!("last error: {}\n", t.error));
            }
            out.push_str(&format!("\n{}\n", t.brief));
        }
        let rows = r.query(
            "OPTIONAL MATCH (t:Task {key: $k})-[:PRODUCED]->(x:Artifact)
             OPTIONAL MATCH (y:Artifact {key: $k})
             WITH coalesce(x, y) AS a WHERE a IS NOT NULL
             OPTIONAL MATCH (i:Issue)-[:ON]->(a)
             RETURN a.key AS key, a.title AS title, a.summary AS summary, a.body AS body,
                    a.words AS words, a.queued_path AS queued,
                    [x IN collect(i) WHERE x IS NOT NULL | x.severity + ' ' + x.status + ': ' + x.text] AS issues",
            &params! { "k" => key.clone() },
        )?;
        if rows.is_empty() && !key.starts_with("task:") {
            return Err(MissionError::Invalid(format!("no artifact {key}")));
        }
        for a in &rows {
            out.push_str(&format!(
                "\n--- {} [{}], {} words{}\nSummary: {}\n",
                text(a, "title"),
                text(a, "key"),
                int(a, "words"),
                if text(a, "queued").is_empty() {
                    String::new()
                } else {
                    format!(", queued as {}", text(a, "queued"))
                },
                text(a, "summary")
            ));
            for i in texts(a, "issues") {
                out.push_str(&format!("issue: {i}\n"));
            }
            out.push_str(&format!("\n{}\n", text(a, "body")));
        }
        Ok(out)
    }

    /// Set the mission's status, and why.
    pub fn set_status(&self, status: &str, reason: &str) -> Result<(), MissionError> {
        self.graph().transaction(
            &["MATCH (m:Mission {key: 'mission'}) SET m.status = $status, m.reason = $reason"],
            &params! { "status" => status, "reason" => reason },
        )?;
        Ok(())
    }
}

/// Create a mission: its folder, its store seeded from `new.seeds`, the
/// mission schema, its `Mission` and `Role` nodes.
pub fn create(vault_root: &Path, cfg: &Config, new: &NewMission) -> Result<Mission, MissionError> {
    let (template, text) = template::find(vault_root, &new.template)?;
    let goal = new.goal.trim();
    if goal.is_empty() {
        return Err(MissionError::Invalid("say what the mission is for".into()));
    }
    let title = if new.title.trim().is_empty() {
        goal.chars().take(80).collect::<String>()
    } else {
        new.title.trim().to_owned()
    };
    let base: String = crate::slug(&title).chars().take(40).collect();
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "mission" } else { base };
    let mut id = base.to_owned();
    let mut n = 2;
    while missions_dir(vault_root).join(&id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    let paths = Paths::of(vault_root, &id);
    std::fs::create_dir_all(&paths.sessions).map_err(io(&paths.sessions))?;
    std::fs::write(&paths.template, &text).map_err(io(&paths.template))?;
    let mission = Mission {
        id: id.clone(),
        paths,
        template,
        relate_bin: cfg.graph.relate_bin.clone(),
    };
    let result = seed(&mission, cfg, new, goal, &title);
    if result.is_err() {
        // Nothing half-made stays behind; it was never the vault's.
        let _ = std::fs::remove_dir_all(&mission.paths.dir);
    }
    result.map(|()| mission)
}

fn seed(
    mission: &Mission,
    cfg: &Config,
    new: &NewMission,
    goal: &str,
    title: &str,
) -> Result<(), MissionError> {
    let graph = mission.graph();
    let mut seeded = Vec::new();
    if !new.seeds.is_empty() {
        let plan = pack::plan_compose(&mission.relate_bin, &new.seeds, Prefer::Last)?;
        pack::write_plan(&graph, &plan, &[])?;
        seeded = plan.packs.iter().map(|p| p.label()).collect::<Vec<_>>();
    }
    crate::schema::ensure(&graph, new.embed_dim)?;
    let roles: Vec<Value> = mission
        .template
        .roles
        .iter()
        .map(|r| {
            json!({"key": format!("role:{}", r.name), "name": r.name, "prompt": r.prompt,
                   "tools": mission.template.tools_of(&r.name), "effort": r.effort})
        })
        .collect();
    graph.transaction(
        &[
            "CREATE (m:Mission {key: 'mission', id: $id, title: $title, template: $template,
                     goal: $goal, brief: $brief, status: 'new', reason: '', synopsis: '',
                     budget_tokens: $budget, used_tokens: 0, created_at: $now,
                     seeds: $seeds, packs: ['mission-' + $id]})",
            "UNWIND $roles AS r MERGE (x:Role {key: r.key})
             SET x.name = r.name, x.prompt = r.prompt, x.tools = r.tools, x.effort = r.effort,
                 x.packs = ['mission-' + $id]",
        ],
        &params! {
            "id" => mission.id.clone(),
            "title" => title,
            "template" => mission.template.name.clone(),
            "goal" => goal,
            "brief" => new.brief.trim(),
            "budget" => new.budget_tokens.unwrap_or(cfg.mission.budget_tokens),
            "now" => crate::now(),
            "seeds" => seeded.clone(),
            "roles" => roles,
        },
    )?;
    mission.event(json!({"event": "created", "template": mission.template.name, "seeds": seeded}))
}

/// Open mission `id`.
pub fn open(vault_root: &Path, cfg: &Config, id: &str) -> Result<Mission, MissionError> {
    let paths = Paths::of(vault_root, id);
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') || !paths.graph.exists() {
        return Err(MissionError::NotFound(id.to_owned()));
    }
    let text = std::fs::read_to_string(&paths.template).map_err(io(&paths.template))?;
    Ok(Mission {
        id: id.to_owned(),
        template: Template::parse(&text)?,
        paths,
        relate_bin: cfg.graph.relate_bin.clone(),
    })
}

/// Every mission in the vault, newest first. One that cannot be read is
/// left out.
pub fn list(vault_root: &Path, cfg: &Config) -> Vec<Result<MissionInfo, (String, MissionError)>> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(missions_dir(vault_root)) else {
        return out;
    };
    for e in entries.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        if id == "templates" || !e.path().join("graph").exists() {
            continue;
        }
        out.push(
            open(vault_root, cfg, &id)
                .and_then(|m| m.info())
                .map_err(|err| (id, err)),
        );
    }
    out.sort_by(|a, b| match (a, b) {
        (Ok(a), Ok(b)) => b.created_at.cmp(&a.created_at),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(a), Err(b)) => a.0.cmp(&b.0),
    });
    out
}

/// A row's text field, `""` when missing.
pub(crate) fn text(row: &Row, key: &str) -> String {
    match &row.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

/// A row's number field, 0 when missing.
pub(crate) fn int(row: &Row, key: &str) -> i64 {
    row.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

/// A row's list-of-text field.
pub(crate) fn texts(row: &Row, key: &str) -> Vec<String> {
    row.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}
