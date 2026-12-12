//! The tools sub-agents use on the mission's memory, given to Monk's agent
//! loop as a [`ToolExtension`]. Reads use a read-only snapshot. Writes go
//! straight to the mission store with no prompt: the user approved the
//! plan, and nothing here touches the vault (docs/adr/0033). Each role gets
//! only the tools its template lists ([`Template::tools_of`]).

use std::sync::{Arc, Mutex};

use monk_agent::tools::tool;
use monk_agent::{AgentError, Outcome, ToolExtension};
use monk_embed::Embedder;
use monk_graph::{GraphError, Params, Relate, params};
use serde_json::{Value, json};

use crate::mission::{int, text, texts};
use crate::plan::{self, TaskRow, TaskSpec};
use crate::template::Template;
use crate::write;

/// Whether `e` is the entity named `m`: by key, name or alias, ignoring
/// case. A fixed fragment; `m` and `e` are bound by the statement.
const ENTITY_IS: &str = "(e.key = m OR toLower(e.name) = toLower(m)
     OR toLower(m) IN [x IN coalesce(e.aliases, []) | toLower(x)])";

/// What a sub-agent's tool calls left for the scheduler to read.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Handed {
    /// The artifact submitted, if any.
    pub artifact: Option<String>,
    /// Tasks the planner proposed (its last accepted proposal).
    pub proposed: usize,
}

/// The mission tools for one sub-agent run.
pub struct MissionTools {
    graph: Relate,
    reader: Relate,
    template: Template,
    task: Option<TaskRow>,
    max_tasks: usize,
    rows: usize,
    embedder: Option<Arc<dyn Embedder>>,
    handed: Arc<Mutex<Handed>>,
}

impl MissionTools {
    /// Tools on the store `graph` (writable; a server's when one runs) for
    /// the sub-agent doing `task` (`None`: the planner). Queries time out
    /// after `timeout_secs` and return at most `rows` rows.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        graph: Relate,
        template: Template,
        task: Option<TaskRow>,
        max_tasks: usize,
        timeout_secs: u64,
        rows: usize,
        embedder: Option<Arc<dyn Embedder>>,
        handed: Arc<Mutex<Handed>>,
    ) -> MissionTools {
        MissionTools {
            reader: graph
                .clone()
                .read_only()
                .with_timeout(format!("{timeout_secs}s")),
            graph,
            template,
            task,
            max_tasks,
            rows,
            embedder,
            handed,
        }
    }

    fn task_slug(&self) -> String {
        self.task.as_ref().map_or_else(
            || "planner".to_owned(),
            |t| t.key.trim_start_matches("task:").to_owned(),
        )
    }

    fn task_key(&self) -> String {
        self.task
            .as_ref()
            .map(|t| t.key.clone())
            .unwrap_or_default()
    }

    fn embed(&self, texts: &[String]) -> Vec<Value> {
        match &self.embedder {
            Some(e) if !texts.is_empty() => e
                .embed(texts)
                .into_iter()
                .map(|v| {
                    if v.iter().all(|x| *x == 0.0) {
                        Value::Null
                    } else {
                        json!(v)
                    }
                })
                .collect(),
            _ => texts.iter().map(|_| Value::Null).collect(),
        }
    }

    fn run(&mut self, name: &str, input: &Value) -> Result<Outcome, GraphError> {
        match name {
            "memory_search" => self.search(&s(input, "text"), input["limit"].as_u64().unwrap_or(8)),
            "memory_query" => self.query(&s(input, "cypher"), &s(input, "params_json")),
            "get_artifact" => self.artifact(&s(input, "key")),
            "submit_artifact" => self.submit(input),
            "record_facts" => self.facts(input),
            "retract_fact" => self.retract(&s(input, "key"), &s(input, "reason")),
            "upsert_entities" => self.entities(input),
            "raise_issue" => self.issue(input),
            "record_decisions" => self.decisions(input),
            "propose_tasks" => self.propose(input),
            _ => Ok(Outcome::Failed(format!("no tool {name}"))),
        }
    }

    fn search(&self, query: &str, limit: u64) -> Result<Outcome, GraphError> {
        let limit = limit.clamp(1, 20);
        let words: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 1)
            .map(str::to_owned)
            .collect();
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut push = |key: String, line: String| {
            if !lines.iter().any(|(k, _)| *k == key) {
                lines.push((key, line));
            }
        };
        if !words.is_empty() {
            let q = words.join(" OR ");
            let p = params! { "q" => q, "k" => limit };
            for row in self.reader.query(
                "CALL db.index.fulltext.queryNodes('fact_text', $q) YIELD node, score
                 WHERE node.status = 'active'
                 OPTIONAL MATCH (node)-[:ABOUT]->(e:Entity)
                 RETURN node.key AS key, node.text AS text, collect(e.name) AS about, score
                 ORDER BY score DESC LIMIT $k",
                &p,
            )? {
                push(text(&row, "key"), fact_line(&row));
            }
            for row in self.reader.query(
                "CALL db.index.fulltext.queryNodes('entity_text', $q) YIELD node, score
                 RETURN node.key AS key, node.name AS name, node.kind AS kind,
                        node.description AS description, score
                 ORDER BY score DESC LIMIT $k",
                &p,
            )? {
                push(text(&row, "key"), entity_line(&row));
            }
            for row in self.reader.query(
                "CALL db.index.fulltext.queryNodes('artifact_text', $q) YIELD node, score
                 RETURN node.key AS key, node.title AS title, node.summary AS summary, score
                 ORDER BY score DESC LIMIT $k",
                &p,
            )? {
                push(text(&row, "key"), artifact_line(&row));
            }
        }
        if let Some(v) = self
            .embed(&[query.to_owned()])
            .pop()
            .filter(|v| !v.is_null())
        {
            // Without the vector indexes (no embedder at `new`), skip.
            let p = params! { "v" => v, "k" => limit };
            if let Ok(rows) = self.reader.query(
                "CALL db.index.vector.queryNodes('fact_embedding', $k, $v) YIELD node, score
                 WHERE node.status = 'active'
                 OPTIONAL MATCH (node)-[:ABOUT]->(e:Entity)
                 RETURN node.key AS key, node.text AS text, collect(e.name) AS about, score",
                &p,
            ) {
                for row in rows {
                    push(text(&row, "key"), fact_line(&row));
                }
            }
            if let Ok(rows) = self.reader.query(
                "CALL db.index.vector.queryNodes('artifact_embedding', $k, $v) YIELD node, score
                 RETURN node.key AS key, node.title AS title, node.summary AS summary, score",
                &p,
            ) {
                for row in rows {
                    push(text(&row, "key"), artifact_line(&row));
                }
            }
        }
        if lines.is_empty() {
            return Ok(Outcome::Done(format!(
                "Nothing in memory matches {query:?}."
            )));
        }
        let out: Vec<String> = lines
            .into_iter()
            .map(|(_, l)| l)
            .take(limit as usize * 2)
            .collect();
        Ok(Outcome::Done(out.join("\n")))
    }

    fn query(&self, cypher: &str, params_json: &str) -> Result<Outcome, GraphError> {
        let params: Params = if params_json.trim().is_empty() {
            Params::new()
        } else {
            match serde_json::from_str::<Value>(params_json) {
                Ok(Value::Object(m)) => m,
                _ => {
                    return Ok(Outcome::Failed(
                        "params_json must be a JSON object, or \"\"".into(),
                    ));
                }
            }
        };
        match self.reader.query(cypher, &params) {
            Ok(rows) => {
                let n = rows.len();
                let mut out: Vec<String> = rows
                    .into_iter()
                    .take(self.rows)
                    .map(|r| Value::Object(r).to_string())
                    .collect();
                if n > self.rows {
                    out.push(format!("({} more rows left out)", n - self.rows));
                }
                if out.is_empty() {
                    out.push("No rows.".into());
                }
                Ok(Outcome::Done(out.join("\n")))
            }
            Err(e) => Ok(Outcome::Failed(e.to_string())),
        }
    }

    fn artifact(&self, key: &str) -> Result<Outcome, GraphError> {
        let rows = if key.starts_with("task:") {
            self.reader.query(
                "MATCH (t:Task {key: $k}) MATCH (w:Task {root: t.root})-[:PRODUCED]->(a:Artifact)
                 WHERE w.stage <> 'review' AND w.status = 'done'
                 WITH a ORDER BY a.version DESC LIMIT 1
                 OPTIONAL MATCH (i:Issue)-[:ON]->(a)
                 RETURN a.key AS key, a.title AS title, a.body AS body, a.summary AS summary,
                        a.version AS version, collect(i) AS issues",
                &params! { "k" => key },
            )?
        } else {
            self.reader.query(
                "MATCH (a:Artifact {key: $k}) OPTIONAL MATCH (i:Issue)-[:ON]->(a)
                 RETURN a.key AS key, a.title AS title, a.body AS body, a.summary AS summary,
                        a.version AS version, collect(i) AS issues",
                &params! { "k" => key },
            )?
        };
        let Some(a) = rows.first() else {
            return Ok(Outcome::Failed(format!(
                "no artifact {key} (or that task has none yet)"
            )));
        };
        let mut out = format!(
            "# {} ({}, version {})\n\nSummary: {}\n\n{}",
            text(a, "title"),
            text(a, "key"),
            int(a, "version"),
            text(a, "summary"),
            text(a, "body")
        );
        if let Some(issues) = a["issues"].as_array().filter(|i| !i.is_empty()) {
            out.push_str("\n\nIssues:\n");
            for i in issues {
                out.push_str(&format!(
                    "- [{} {}] {}\n",
                    i["severity"].as_str().unwrap_or(""),
                    i["status"].as_str().unwrap_or(""),
                    i["text"].as_str().unwrap_or("")
                ));
            }
        }
        Ok(Outcome::Done(out))
    }

    fn submit(&mut self, input: &Value) -> Result<Outcome, GraphError> {
        let Some(task) = self.task.clone() else {
            return Ok(Outcome::Failed(
                "the planner submits a plan with propose_tasks".into(),
            ));
        };
        let (title, body, summary) = (s(input, "title"), s(input, "body"), s(input, "summary"));
        if body.trim().is_empty() || title.trim().is_empty() {
            return Ok(Outcome::Failed(
                "give the piece a title and its full text in body".into(),
            ));
        }
        let key = format!("artifact:{}", self.task_slug());
        let kind = if task.stage == "review" {
            "review".to_owned()
        } else {
            task.kind.clone()
        };
        let words = body.split_whitespace().count();
        let embedding = self.embed(&[format!("{title}\n{summary}")]).remove(0);
        let mentions = strings(input, "mentions");
        let edge = match task.stage.as_str() {
            "review" => "REVIEWS",
            "revision" => "REVISES",
            _ => "",
        };
        let mention = format!(
            "UNWIND $mentions AS m MATCH (a:Artifact {{key: $key}}), (e:Entity) WHERE {ENTITY_IS}
             MERGE (a)-[:MENTIONS]->(e)"
        );
        // `edge` is one of two fixed names, never input.
        let link = format!(
            "MATCH (a:Artifact {{key: $key}}), (b:Artifact {{key: $subject}}) MERGE (a)-[:{edge}]->(b)"
        );
        let mut stmts = vec![
            "MATCH (t:Task {key: $task}) MERGE (a:Artifact {key: $key})
             SET a.kind = $kind, a.title = $title, a.body = $body, a.summary = $summary,
                 a.words = $words, a.version = $version, a.root = $root, a.order = $order,
                 a.stage = $stage, a.at = $now, a.embedding = $embedding
             MERGE (t)-[:PRODUCED]->(a)",
        ];
        stmts.push(&mention);
        if !edge.is_empty() {
            stmts.push(&link);
        }
        write(
            &self.graph,
            &stmts,
            &params! {
                "task" => task.key, "key" => key, "kind" => kind, "title" => title.trim(),
                "body" => body, "summary" => summary, "words" => words,
                "version" => task.round + 1, "root" => task.root, "order" => task.order,
                "stage" => task.stage, "now" => crate::now(), "embedding" => embedding,
                "mentions" => mentions, "subject" => task.subject,
            },
        )?;
        if let Ok(mut h) = self.handed.lock() {
            h.artifact = Some(key.clone());
        }
        Ok(Outcome::Done(format!(
            "Submitted {key} ({words} words). If this was your last step, end your turn with a one-line note."
        )))
    }

    fn facts(&self, input: &Value) -> Result<Outcome, GraphError> {
        let items = input["facts"].as_array().cloned().unwrap_or_default();
        let mut facts = Vec::new();
        let texts_: Vec<String> = items
            .iter()
            .map(|f| s(f, "text").trim().to_owned())
            .collect();
        let vectors = self.embed(&texts_);
        let mut names = Vec::new();
        for ((f, t), v) in items.iter().zip(&texts_).zip(vectors) {
            if t.is_empty() {
                continue;
            }
            let about = strings(f, "about");
            names.extend(about.iter().cloned());
            let hash = blake3::hash(t.as_bytes()).to_hex();
            facts.push(
                json!({"key": format!("fact:{}/{}", self.task_slug(), &hash[..8]),
                              "text": t, "about": about, "embedding": v}),
            );
        }
        if facts.is_empty() {
            return Ok(Outcome::Failed("no facts given".into()));
        }
        let about = format!(
            "UNWIND $facts AS f UNWIND f.about AS m MATCH (x:Fact {{key: f.key}}), (e:Entity)
             WHERE {ENTITY_IS} MERGE (x)-[:ABOUT]->(e)"
        );
        write(
            &self.graph,
            &[
                "UNWIND $facts AS f MERGE (x:Fact {key: f.key})
                 SET x.text = f.text, x.status = 'active', x.at = $now, x.task = $task,
                     x.embedding = f.embedding",
                &about,
                "UNWIND $facts AS f MATCH (t:Task {key: $task}), (x:Fact {key: f.key})
                 MERGE (t)-[:RECORDED]->(x)",
            ],
            &params! { "facts" => facts, "now" => crate::now(), "task" => self.task_key() },
        )?;
        let unknown = self.unknown_entities(&names)?;
        let mut out = format!("Recorded {} fact(s).", facts.len());
        if !unknown.is_empty() {
            out.push_str(&format!(
                " No entity is named {}: upsert_entities first, then record the fact again to link it.",
                unknown.join(", ")
            ));
        }
        Ok(Outcome::Done(out))
    }

    fn unknown_entities(&self, names: &[String]) -> Result<Vec<String>, GraphError> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let q = format!(
            "UNWIND $names AS m OPTIONAL MATCH (e:Entity) WHERE {ENTITY_IS}
             WITH m, count(e) AS n WHERE n = 0 RETURN DISTINCT m"
        );
        Ok(self
            .reader
            .query(&q, &params! { "names" => names })?
            .iter()
            .map(|r| text(r, "m"))
            .collect())
    }

    fn retract(&self, key: &str, reason: &str) -> Result<Outcome, GraphError> {
        let found = self.reader.query(
            "MATCH (f:Fact {key: $k}) RETURN f.text AS text",
            &params! { "k" => key },
        )?;
        let Some(f) = found.first() else {
            return Ok(Outcome::Failed(format!("no fact {key}")));
        };
        write(
            &self.graph,
            &[
                "MATCH (f:Fact {key: $k}) SET f.status = 'retracted', f.retracted_because = $why,
                 f.retracted_at = $now, f.retracted_by = $task",
            ],
            &params! { "k" => key, "why" => reason, "now" => crate::now(), "task" => self.task_key() },
        )?;
        Ok(Outcome::Done(format!("Retracted: {}", text(f, "text"))))
    }

    fn entities(&self, input: &Value) -> Result<Outcome, GraphError> {
        let items = input["entities"].as_array().cloned().unwrap_or_default();
        let mut out = Vec::new();
        let mut keys = Vec::new();
        for e in &items {
            let (kind, name) = (crate::slug(&s(e, "kind")), s(e, "name").trim().to_owned());
            if kind.is_empty() || name.is_empty() {
                continue;
            }
            let mut aliases = strings(e, "aliases");
            aliases.retain(|a| !a.trim().is_empty());
            let q = format!(
                "MATCH (e:Entity) WITH e, $m AS m WHERE {ENTITY_IS} RETURN e.key AS key LIMIT 1"
            );
            let existing = self.reader.query(&q, &params! { "m" => name.clone() })?;
            let key = existing
                .first()
                .map(|r| text(r, "key"))
                .unwrap_or_else(|| format!("{kind}:{}", crate::slug(&name)));
            keys.push(key.clone());
            out.push(
                json!({"key": key, "kind": kind, "name": name, "aliases": aliases,
                            "description": s(e, "description").trim()}),
            );
        }
        if out.is_empty() {
            return Ok(Outcome::Failed("give each entity a kind and a name".into()));
        }
        write(
            &self.graph,
            &["UNWIND $es AS e MERGE (x:Entity {key: e.key})
               SET x.kind = coalesce(x.kind, e.kind), x.name = coalesce(x.name, e.name),
                   x.created_by = coalesce(x.created_by, $task),
                   x.description = CASE WHEN e.description = '' THEN x.description ELSE e.description END,
                   x.aliases = coalesce(x.aliases, []) + [a IN e.aliases WHERE NOT a IN coalesce(x.aliases, [])]"],
            &params! { "es" => out, "task" => self.task_key() },
        )?;
        Ok(Outcome::Done(format!("Entities: {}", keys.join(", "))))
    }

    fn issue(&self, input: &Value) -> Result<Outcome, GraphError> {
        let Some(task) = self.task.as_ref().filter(|t| t.stage == "review") else {
            return Ok(Outcome::Failed("only a review raises issues".into()));
        };
        let severity = s(input, "severity");
        if severity != "minor" && severity != "major" {
            return Ok(Outcome::Failed("severity is minor or major".into()));
        }
        let t = s(input, "text");
        let hash = blake3::hash(t.as_bytes()).to_hex();
        let key = format!("issue:{}/{}", self.task_slug(), &hash[..8]);
        write(
            &self.graph,
            &[
                "MATCH (a:Artifact {key: $subject}) MERGE (i:Issue {key: $key})
               SET i.text = $text, i.quote = $quote, i.severity = $severity, i.status = 'open',
                   i.at = $now, i.task = $task
               MERGE (i)-[:ON]->(a)",
            ],
            &params! { "subject" => task.subject, "key" => key, "text" => t,
            "quote" => s(input, "quote"), "severity" => severity,
            "now" => crate::now(), "task" => task.key },
        )?;
        Ok(Outcome::Done(format!("Raised {key} ({severity}).")))
    }

    fn decisions(&self, input: &Value) -> Result<Outcome, GraphError> {
        let ds: Vec<Value> = strings(input, "decisions")
            .into_iter()
            .filter(|d| !d.trim().is_empty())
            .map(|d| {
                let hash = blake3::hash(d.as_bytes()).to_hex();
                json!({"key": format!("decision:{}", &hash[..10]), "text": d.trim()})
            })
            .collect();
        if ds.is_empty() {
            return Ok(Outcome::Failed("no decisions given".into()));
        }
        write(
            &self.graph,
            &[
                "UNWIND $ds AS d MERGE (x:Decision {key: d.key}) SET x.text = d.text, x.at = $now, x.task = $task",
            ],
            &params! { "ds" => ds.clone(), "now" => crate::now(), "task" => self.task_key() },
        )?;
        Ok(Outcome::Done(format!("Recorded {} decision(s).", ds.len())))
    }

    fn propose(&self, input: &Value) -> Result<Outcome, GraphError> {
        let specs: Vec<TaskSpec> = match serde_json::from_value(input["tasks"].clone()) {
            Ok(s) => s,
            Err(e) => return Ok(Outcome::Failed(format!("tasks: {e}"))),
        };
        let all = match plan::tasks(&self.reader) {
            Ok(t) => t,
            Err(e) => return Ok(Outcome::Failed(e.to_string())),
        };
        let kept: Vec<TaskRow> = all
            .into_iter()
            .filter(|t| t.status != "planned" && t.status != "cancelled")
            .collect();
        let checked = match plan::validate(&self.template, &specs, &kept, self.max_tasks) {
            Ok(c) => c,
            Err(e) => {
                return Ok(Outcome::Failed(format!(
                    "{e}. Fix it and propose the whole plan again."
                )));
            }
        };
        if let Err(e) = plan::write_plan(&self.graph, &self.template, &checked) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if let Ok(mut h) = self.handed.lock() {
            h.proposed = checked.len();
        }
        Ok(Outcome::Done(format!(
            "Plan stored: {} task(s). The user reviews it before any work starts. End your turn with a short summary of the plan.",
            checked.len()
        )))
    }
}

impl ToolExtension for MissionTools {
    fn definitions(&self) -> Vec<Value> {
        definitions(&self.template)
    }

    fn call(&mut self, name: &str, input: &Value) -> Option<Result<Outcome, AgentError>> {
        if !definitions(&self.template)
            .iter()
            .any(|d| d["name"].as_str() == Some(name))
        {
            return None;
        }
        Some(Ok(self.run(name, input).unwrap_or_else(|e| {
            Outcome::Failed(format!("the mission store failed: {e}"))
        })))
    }
}

/// Every mission tool's definition, in a fixed order (part of the cached
/// prefix). `template` names the kinds `propose_tasks` accepts.
pub fn definitions(template: &Template) -> Vec<Value> {
    let st = json!({"type": "string"});
    let strings = json!({"type": "array", "items": {"type": "string"}});
    let kinds: Vec<&str> = template.kinds.iter().map(|k| k.name.as_str()).collect();
    let object = |props: Value, required: &[&str]| json!({"type": "object", "properties": props, "required": required, "additionalProperties": false});
    vec![
        tool(
            "memory_search",
            "Search the mission's memory (facts, entities such as characters, places and concepts, and finished pieces) by words and meaning. Use it before writing about anything you have not been shown.",
            json!({"text": st, "limit": {"type": "integer", "description": "At most this many hits per kind (1-20)"}}),
            &["text", "limit"],
        ),
        tool(
            "memory_query",
            "Run a read-only Cypher query on the mission's memory. Labels: Mission, Task, Artifact (title, summary, body, version), Entity (kind, name, aliases), Fact (text, status), Issue, Decision, plus the seed packs' (Concept -[:REQUIRES]-> Concept, Lesson -[:TEACHES]-> Concept, Chapter, Character, Scene, Beat...). Pass values as $params in params_json (a JSON object, or \"\").",
            json!({"cypher": st, "params_json": st}),
            &["cypher", "params_json"],
        ),
        tool(
            "get_artifact",
            "Read a finished piece in full: an artifact key (artifact:...) or a task key (task:...) for that task's latest version, with its review issues.",
            json!({"key": st}),
            &["key"],
        ),
        tool(
            "submit_artifact",
            "Hand in what your task asked for: the complete piece in Markdown (no frontmatter), never an outline. Call it exactly once, when the piece is finished. `summary`: 2-4 sentences later tasks will read instead of the whole piece. `mentions`: names or keys of entities it involves.",
            json!({"title": st, "body": st, "summary": st, "mentions": strings}),
            &["title", "body", "summary", "mentions"],
        ),
        tool(
            "record_facts",
            "Record facts later tasks must respect (continuity: who knows what, what happened, injuries, objects, dates; or definitions and results a later lesson relies on). One fact per item; `about` names the entities it concerns.",
            json!({"facts": {"type": "array", "items": object(json!({"text": st, "about": strings}), &["text", "about"])}}),
            &["facts"],
        ),
        tool(
            "retract_fact",
            "Mark a fact (fact:...) as no longer true, with the reason. It stays in memory as retracted.",
            json!({"key": st, "reason": st}),
            &["key", "reason"],
        ),
        tool(
            "upsert_entities",
            "Add or update entities: characters, places, objects, concepts, terms. An entity with the same name or alias is updated, not duplicated. `kind` is one word (character, place, concept...).",
            json!({"entities": {"type": "array", "items": object(json!({"kind": st, "name": st, "aliases": strings, "description": st}), &["kind", "name", "aliases", "description"])}}),
            &["entities"],
        ),
        tool(
            "raise_issue",
            "Report one problem in the piece you are reviewing. `major`: a contradiction, an error, a missing required element; `minor`: style or clarity. Quote the passage.",
            json!({"text": st, "severity": {"type": "string", "enum": ["minor", "major"]}, "quote": st}),
            &["text", "severity", "quote"],
        ),
        tool(
            "record_decisions",
            "Record choices every later task must follow (voice, tense, notation, names, rules of the world).",
            json!({"decisions": strings}),
            &["decisions"],
        ),
        tool(
            "propose_tasks",
            "Propose the whole plan: every task, each with a short key (ch-01), title, kind, a complete brief, the keys it depends on and its reading order. Replaces the previous proposal's unstarted tasks. The user approves the plan before work starts.",
            json!({"tasks": {"type": "array", "items": object(json!({
                "key": st, "title": st,
                "kind": {"type": "string", "enum": kinds},
                "brief": st, "depends_on": strings, "order": {"type": "integer"}
            }), &["key", "title", "kind", "brief", "depends_on", "order"])}}),
            &["tasks"],
        ),
    ]
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn strings(v: &Value, k: &str) -> Vec<String> {
    v[k].as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn fact_line(row: &monk_graph::Row) -> String {
    let about = texts(row, "about");
    let about = if about.is_empty() {
        String::new()
    } else {
        format!(" (about {})", about.join(", "))
    };
    format!("[{}] {}{about}", text(row, "key"), text(row, "text"))
}

fn entity_line(row: &monk_graph::Row) -> String {
    format!(
        "[{}] {} ({}): {}",
        text(row, "key"),
        text(row, "name"),
        text(row, "kind"),
        text(row, "description")
    )
}

fn artifact_line(row: &monk_graph::Row) -> String {
    format!(
        "[{}] {}: {}",
        text(row, "key"),
        text(row, "title"),
        text(row, "summary")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_are_strict_and_cover_the_template_tools() {
        let t = Template::parse(crate::template::BUILT_IN[0].1).unwrap();
        let defs = definitions(&t);
        let names: Vec<&str> = defs.iter().filter_map(|d| d["name"].as_str()).collect();
        for n in crate::template::MEMORY_READ
            .iter()
            .chain(crate::template::MEMORY_WRITE)
            .chain(crate::template::PLANNER_TOOLS)
            .chain([&crate::template::SUBMIT])
        {
            assert!(names.contains(n), "{n}");
        }
        for d in &defs {
            assert_eq!(d["strict"], true);
            assert_eq!(d["input_schema"]["additionalProperties"], false);
        }
        assert_eq!(
            defs.last().unwrap()["input_schema"]["properties"]["tasks"]["items"]["properties"]["kind"]
                ["enum"],
            json!(["groundwork", "chapter"])
        );
    }
}
