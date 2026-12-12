//! Composable Relate packs (docs/packs.md, docs/adr/0032).
//!
//! A *pack* is a Relate store that keeps a small contract, so that two
//! packs can be merged into one on the things they share:
//!
//! - every node but `:Pack` has a string `key`, unique across the store,
//!   by convention `<kind>:<slug>` (`concept:eigenvalue`);
//! - every node has a label with a uniqueness constraint on `key` (its
//!   *primary* label, the merge key);
//! - a relationship is `(start key, type, end key)`, plus `r.key` when two
//!   edges of one type join the same pair;
//! - `(:Pack {key: 'pack:<name>', name, version, requires, schema, ...})`
//!   describes it, `schema` holding its own `CREATE ... IF NOT EXISTS`
//!   statements. A composed pack keeps every input's `:Pack` node and adds
//!   its own with `composed_of`, so composing is closed: its output is a
//!   valid input.
//!
//! Packs are built from readable sources (`pack.toml`, `schema.cypher`,
//! `data.cypher`) by [`build`], checked by [`check`], and merged by
//! [`plan_compose`] (a dry run) and [`compose_bundle`] or [`write_plan`].
//! Every value crosses as a parameter: labels and relationship types too,
//! through Cypher's dynamic `$(...)`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{GraphError, Params, Relate, Row, clone_store, params};

/// The label of the node that describes a pack.
pub const PACK_LABEL: &str = "Pack";
/// A pack's manifest, in its source folder.
pub const MANIFEST: &str = "pack.toml";
/// The constraint every pack store gets for its `:Pack` nodes.
pub const PACK_CONSTRAINT: &str =
    "CREATE CONSTRAINT pack_key IF NOT EXISTS FOR (p:Pack) REQUIRE p.key IS UNIQUE";
/// How many problems of one kind [`check`] lists before it counts the rest.
const LIST_LIMIT: usize = 20;

/// Why a pack could not be built, checked or composed.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// The store could not be read or written.
    #[error(transparent)]
    Graph(#[from] GraphError),
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// A source file is not what a pack needs.
    #[error("{path}: {message}")]
    Source {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        message: String,
    },
    /// An input is not a pack, or the request makes no sense.
    #[error("{0}")]
    Invalid(String),
    /// A pack requires one that no input provides (or only an older one).
    #[error("{pack} requires {requires}: {why}")]
    Missing {
        /// The pack that requires it.
        pack: String,
        /// The requirement, as written.
        requires: String,
        /// What the inputs offer instead.
        why: String,
    },
    /// Inputs require each other in a circle.
    #[error("these inputs require each other in a cycle: {}", .0.join(", "))]
    Cycle(Vec<String>),
    /// The store breaks the key contract.
    #[error("the store breaks the pack contract:\n  {}", .0.join("\n  "))]
    Contract(Vec<String>),
    /// The output exists and `force` was not given.
    #[error("{} exists: pass --force to replace it", .0.display())]
    Exists(PathBuf),
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> PackError + '_ {
    move |source| PackError::Io {
        path: path.to_path_buf(),
        source,
    }
}

// ---------------------------------------------------------------------------
// Manifests and requirements
// ---------------------------------------------------------------------------

/// `pack.toml`: what a pack's source folder holds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The pack's name: lower-case letters, digits and `-`.
    pub name: String,
    /// Its version, numbers separated by dots (`1`, `1.2.0`).
    pub version: String,
    /// One line about what it holds.
    #[serde(default)]
    pub description: String,
    /// Packs it builds on: `name` or `name@>=1.2`.
    #[serde(default)]
    pub requires: Vec<String>,
    /// The file of constraints and indexes, relative to the folder.
    #[serde(default = "default_schema")]
    pub schema: String,
    /// The data files, run in order after the schema.
    #[serde(default = "default_data")]
    pub data: Vec<String>,
}

fn default_schema() -> String {
    "schema.cypher".into()
}

fn default_data() -> Vec<String> {
    vec!["data.cypher".into()]
}

/// Read and check `<dir>/pack.toml`.
pub fn load_manifest(dir: &Path) -> Result<Manifest, PackError> {
    let path = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&path).map_err(io(&path))?;
    let m: Manifest = toml::from_str(&text).map_err(|e| PackError::Source {
        path: path.clone(),
        message: e.to_string(),
    })?;
    let bad = |message: String| PackError::Source {
        path: path.clone(),
        message,
    };
    if !valid_name(&m.name) {
        return Err(bad(format!(
            "name {:?}: use lower-case letters, digits and `-`",
            m.name
        )));
    }
    if parse_version(&m.version).is_none() {
        return Err(bad(format!(
            "version {:?}: use numbers separated by dots",
            m.version
        )));
    }
    for r in &m.requires {
        Requirement::parse(r).map_err(|e| bad(e.to_string()))?;
    }
    Ok(m)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn parse_version(v: &str) -> Option<Vec<u64>> {
    if v.is_empty() {
        return None;
    }
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// `have` is at least `min`, comparing numbers part by part (`1.10 > 1.9`,
/// a missing part is 0).
pub fn version_at_least(have: &str, min: &str) -> bool {
    let (Some(h), Some(m)) = (parse_version(have), parse_version(min)) else {
        return false;
    };
    let n = h.len().max(m.len());
    let part = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    for i in 0..n {
        match part(&h, i).cmp(&part(&m, i)) {
            std::cmp::Ordering::Greater => return true,
            std::cmp::Ordering::Less => return false,
            std::cmp::Ordering::Equal => {}
        }
    }
    true
}

/// A pack a pack builds on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    /// The pack's name.
    pub name: String,
    /// The oldest version that will do, if any.
    pub min: Option<String>,
}

impl Requirement {
    /// `name`, `name@>=1.2` or `name@1.2` (the same as `>=`).
    pub fn parse(text: &str) -> Result<Requirement, PackError> {
        let bad = || {
            PackError::Invalid(format!(
                "requirement {text:?}: write `name` or `name@>=version`"
            ))
        };
        let (name, min) = match text.split_once('@') {
            None => (text.trim(), None),
            Some((n, v)) => {
                let v = v.trim();
                let v = v.strip_prefix(">=").unwrap_or(v).trim();
                if parse_version(v).is_none() {
                    return Err(bad());
                }
                (n.trim(), Some(v.to_owned()))
            }
        };
        if !valid_name(name) {
            return Err(bad());
        }
        Ok(Requirement {
            name: name.to_owned(),
            min,
        })
    }

    /// Whether `info` meets it.
    pub fn met_by(&self, info: &PackInfo) -> bool {
        info.name == self.name
            && self
                .min
                .as_deref()
                .is_none_or(|m| version_at_least(&info.version, m))
    }
}

impl std::fmt::Display for Requirement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.min {
            Some(m) => write!(f, "{}@>={m}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

/// A `:Pack` node: what one pack is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PackInfo {
    /// `pack:<name>`.
    pub key: String,
    /// The pack's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// One line about it.
    pub description: String,
    /// What it builds on, as written in `pack.toml`.
    pub requires: Vec<String>,
    /// Its constraints and indexes, one statement each.
    pub schema: Vec<String>,
    /// `relate --version` of the build.
    pub built_with: String,
    /// When it was built (RFC 3339).
    pub built_at: String,
    /// For a composed pack, the packs it was made from (`name@version`).
    pub composed_of: Vec<String>,
}

impl PackInfo {
    /// The node's properties, for a parameter.
    pub fn to_props(&self) -> Value {
        json!({
            "key": self.key,
            "name": self.name,
            "version": self.version,
            "description": self.description,
            "requires": self.requires,
            "schema": self.schema,
            "built_with": self.built_with,
            "built_at": self.built_at,
            "composed_of": self.composed_of,
        })
    }

    fn from_props(p: &Map<String, Value>) -> PackInfo {
        let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let list = |k: &str| {
            p.get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        PackInfo {
            key: s("key"),
            name: s("name"),
            version: s("version"),
            description: s("description"),
            requires: list("requires"),
            schema: list("schema"),
            built_with: s("built_with"),
            built_at: s("built_at"),
            composed_of: list("composed_of"),
        }
    }

    /// `name@version`.
    pub fn label(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }
}

// ---------------------------------------------------------------------------
// Sources
// ---------------------------------------------------------------------------

/// Cut Cypher source into statements at top-level `;`, dropping `//` and
/// `/* */` comments and keeping string literals (`'...'`, `"..."`,
/// `` `...` ``) exactly. A statement may not start with `.`: the `relate`
/// shell's dot-commands (`.begin`, `.commit`) belong to Monk, not to a
/// pack's sources.
pub fn split_statements(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    let mut line = 1usize;
    let mut start_line = 1usize;
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' | '`' => {
                cur.push(c);
                let quote = c;
                while let Some(d) = chars.next() {
                    cur.push(d);
                    if d == '\n' {
                        line += 1;
                    }
                    if d == '\\' && quote != '`' {
                        if let Some(e) = chars.next() {
                            cur.push(e);
                        }
                    } else if d == quote {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                for d in chars.by_ref() {
                    if d == '\n' {
                        line += 1;
                        cur.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = ' ';
                for d in chars.by_ref() {
                    if d == '\n' {
                        line += 1;
                    }
                    if prev == '*' && d == '/' {
                        break;
                    }
                    prev = d;
                }
                cur.push(' ');
            }
            ';' => {
                push_statement(&mut out, &mut cur, start_line)?;
                start_line = line;
            }
            '\n' => {
                line += 1;
                if cur.trim().is_empty() {
                    start_line = line;
                }
                cur.push(c);
            }
            _ => cur.push(c),
        }
    }
    push_statement(&mut out, &mut cur, start_line)?;
    Ok(out)
}

fn push_statement(out: &mut Vec<String>, cur: &mut String, line: usize) -> Result<(), String> {
    let s = cur.trim();
    if s.starts_with('.') {
        return Err(format!(
            "line {line}: `{}` is a relate shell command, not Cypher; Monk runs each file in one transaction",
            s.split_whitespace().next().unwrap_or(".")
        ));
    }
    if !s.is_empty() {
        out.push(s.to_owned());
    }
    cur.clear();
    Ok(())
}

/// A schema statement a pack may hold: a constraint or index that is
/// created only if it is missing, so that packs can share it.
fn schema_statement_ok(s: &str) -> bool {
    let up = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let up = up.to_ascii_uppercase();
    up.starts_with("CREATE ")
        && (up.contains(" CONSTRAINT ") || up.contains(" INDEX ") || up.contains("CREATE INDEX"))
        && up.contains(" IF NOT EXISTS ")
}

fn read_statements(dir: &Path, file: &str, required: bool) -> Result<Vec<String>, PackError> {
    let path = dir.join(file);
    if !path.exists() && !required {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(io(&path))?;
    split_statements(&text).map_err(|message| PackError::Source { path, message })
}

// ---------------------------------------------------------------------------
// Build
// ---------------------------------------------------------------------------

/// What [`build`] made.
#[derive(Debug, Clone)]
pub struct Built {
    /// The pack's `:Pack` node.
    pub info: PackInfo,
    /// The bundle written.
    pub path: PathBuf,
    /// The store's contents.
    pub report: CheckReport,
}

/// Build the pack in `dir` into the bundle `out` (a `.rl` file): its schema
/// and data in a fresh store, the `:Pack` node, every node's `packs` set
/// to the pack's name, then [`check`], then `relate clone` into `out`.
/// Nothing is written at `out` unless every step succeeds; an existing
/// `out` is replaced only with `force`.
pub fn build(bin: &Path, dir: &Path, out: &Path, force: bool) -> Result<Built, PackError> {
    let m = load_manifest(dir)?;
    if out.extension().and_then(|e| e.to_str()) != Some("rl") {
        return Err(PackError::Invalid(format!(
            "{}: a pack is written to a `.rl` file",
            out.display()
        )));
    }
    if out.exists() && !force {
        return Err(PackError::Exists(out.to_path_buf()));
    }
    let schema = read_statements(dir, &m.schema, m.schema != default_schema())?;
    if let Some(bad) = schema.iter().find(|s| !schema_statement_ok(s)) {
        return Err(PackError::Source {
            path: dir.join(&m.schema),
            message: format!(
                "only `CREATE CONSTRAINT|INDEX ... IF NOT EXISTS` belongs in a schema file, not: {}",
                bad.lines().next().unwrap_or(bad)
            ),
        });
    }
    let mut data = Vec::new();
    for f in &m.data {
        data.extend(read_statements(dir, f, true)?);
    }

    let tmp = tempfile::tempdir().map_err(io(dir))?;
    let store = tmp.path().join("store");
    let relate = Relate::new(bin, &store);
    let mut ddl = vec![PACK_CONSTRAINT.to_owned()];
    ddl.extend(schema.iter().cloned());
    relate.script(&ddl, &Params::new())?;
    if !data.is_empty() {
        relate.script(&data, &Params::new())?;
    }
    let info = PackInfo {
        key: format!("pack:{}", m.name),
        name: m.name.clone(),
        version: m.version.clone(),
        description: m.description.clone(),
        requires: m.requires.clone(),
        schema: ddl,
        built_with: relate.version()?,
        built_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        composed_of: Vec::new(),
    };
    relate.transaction(
        &[
            "MERGE (p:Pack {key: $pack.key}) SET p += $pack",
            "MATCH (n) WHERE NOT n:Pack AND n.key IS NOT NULL SET n.packs = [$name]",
        ],
        &params! { "pack" => info.to_props(), "name" => m.name },
    )?;
    let report = check(&relate)?;
    if !report.errors.is_empty() {
        return Err(PackError::Contract(report.errors));
    }
    write_bundle(bin, &store, out)?;
    Ok(Built {
        info,
        path: out.to_path_buf(),
        report,
    })
}

/// Write the store `src` (only read) as a pack bundle at `out`: a copy of
/// it gains `info` as a `:Pack` node, nodes without `packs` get
/// `[info.name]`, and the copy must pass [`check`] before it is written.
/// For a store that keeps the contract but was not built from sources,
/// such as a mission's memory (`monk mission pack`).
pub fn export_store(
    bin: &Path,
    src: &Path,
    out: &Path,
    info: &PackInfo,
    force: bool,
) -> Result<CheckReport, PackError> {
    if out.extension().and_then(|e| e.to_str()) != Some("rl") {
        return Err(PackError::Invalid(format!(
            "{}: a pack is written to a `.rl` file",
            out.display()
        )));
    }
    if out.exists() && !force {
        return Err(PackError::Exists(out.to_path_buf()));
    }
    let tmp = tempfile::tempdir().map_err(io(out))?;
    let store = tmp.path().join("store");
    clone_store(bin, src, &store)?;
    let relate = Relate::new(bin, &store);
    relate.transaction(&[PACK_CONSTRAINT], &Params::new())?;
    relate.transaction(
        &[
            "MERGE (p:Pack {key: $pack.key}) SET p += $pack",
            "MATCH (n) WHERE NOT n:Pack AND n.key IS NOT NULL AND n.packs IS NULL SET n.packs = [$name]",
        ],
        &params! { "pack" => info.to_props(), "name" => info.name },
    )?;
    let report = check(&relate)?;
    if !report.errors.is_empty() {
        return Err(PackError::Contract(report.errors));
    }
    write_bundle(bin, &store, out)?;
    Ok(report)
}

/// `relate clone` `store` to a file beside `out`, then move it over `out`.
fn write_bundle(bin: &Path, store: &Path, out: &Path) -> Result<(), PackError> {
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(io(dir))?;
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pack.rl".into());
    let staging = dir.join(format!(".{name}.{}.tmp.rl", std::process::id()));
    if staging.exists() {
        std::fs::remove_file(&staging).map_err(io(&staging))?;
    }
    clone_store(bin, store, &staging)?;
    std::fs::rename(&staging, out).map_err(io(out))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Check
// ---------------------------------------------------------------------------

/// What a store holds and how it keeps the contract.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CheckReport {
    /// Its `:Pack` nodes.
    pub packs: Vec<PackInfo>,
    /// Nodes by label (a node counts once per label), `:Pack` left out.
    pub labels: BTreeMap<String, usize>,
    /// Relationships by type.
    pub types: BTreeMap<String, usize>,
    /// Nodes, `:Pack` left out.
    pub nodes: usize,
    /// Relationships.
    pub edges: usize,
    /// Labels with a uniqueness constraint on `key`.
    pub keyed_labels: BTreeSet<String>,
    /// What breaks the contract: the store cannot be composed.
    pub errors: Vec<String>,
    /// What is odd but allowed.
    pub warnings: Vec<String>,
}

/// The labels with a uniqueness constraint on `key` alone.
pub fn keyed_labels(relate: &Relate) -> Result<BTreeSet<String>, GraphError> {
    let rows = relate.query("SHOW CONSTRAINTS", &Params::new())?;
    Ok(rows
        .iter()
        .filter(|r| {
            r.get("type").and_then(Value::as_str) == Some("NODE_PROPERTY_UNIQUENESS")
                && r.get("properties") == Some(&json!(["key"]))
        })
        .filter_map(|r| r.get("labelsOrTypes")?.as_array()?.first()?.as_str())
        .map(str::to_owned)
        .collect())
}

/// The store's `:Pack` nodes, by key.
pub fn read_packs(relate: &Relate) -> Result<Vec<PackInfo>, GraphError> {
    let rows = relate.query(
        "MATCH (p:Pack) RETURN properties(p) AS p ORDER BY p.key",
        &Params::new(),
    )?;
    Ok(rows
        .iter()
        .filter_map(|r| r.get("p")?.as_object())
        .map(PackInfo::from_props)
        .collect())
}

/// Check `relate` against the pack contract.
pub fn check(relate: &Relate) -> Result<CheckReport, GraphError> {
    let mut r = CheckReport {
        packs: read_packs(relate)?,
        keyed_labels: keyed_labels(relate)?,
        ..CheckReport::default()
    };
    if r.packs.is_empty() {
        r.errors
            .push("no :Pack node: build it with `monk pack build`".into());
    }
    let nodes = relate.query(
        "MATCH (n) WHERE NOT n:Pack RETURN labels(n) AS labels, n.key AS key",
        &Params::new(),
    )?;
    let mut keys: BTreeMap<String, usize> = BTreeMap::new();
    let (mut no_key, mut not_text, mut no_constraint, mut no_kind) =
        (Vec::new(), 0usize, Vec::new(), Vec::new());
    for row in &nodes {
        r.nodes += 1;
        let labels = strings(row.get("labels"));
        for l in &labels {
            *r.labels.entry(l.clone()).or_default() += 1;
        }
        let shown = format!(":{}", labels.join(":"));
        match row.get("key") {
            None | Some(Value::Null) => no_key.push(shown),
            Some(Value::String(k)) => {
                *keys.entry(k.clone()).or_default() += 1;
                if !labels.iter().any(|l| r.keyed_labels.contains(l)) {
                    no_constraint.push(format!("{shown} {{key: {k:?}}}"));
                }
                if !k
                    .split_once(':')
                    .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
                {
                    no_kind.push(k.clone());
                }
            }
            Some(_) => not_text += 1,
        }
    }
    listed(
        &mut r.errors,
        "nodes without a `key`",
        &no_key,
        "give every node a string `key`",
    );
    if not_text > 0 {
        r.errors
            .push(format!("{not_text} nodes have a `key` that is not text"));
    }
    listed(
        &mut r.errors,
        "nodes with no label constrained on `key`",
        &no_constraint,
        "add `CREATE CONSTRAINT ... IF NOT EXISTS FOR (n:Label) REQUIRE n.key IS UNIQUE`",
    );
    let dupes: Vec<String> = keys
        .iter()
        .filter(|(_, c)| **c > 1)
        .map(|(k, c)| format!("{k} ({c} nodes)"))
        .collect();
    listed(
        &mut r.errors,
        "keys used by more than one node",
        &dupes,
        "a key names one node across all labels",
    );
    listed(
        &mut r.warnings,
        "keys without a `<kind>:` prefix",
        &no_kind,
        "prefixes such as `concept:` keep packs from colliding by accident",
    );
    let types = relate.query(
        "MATCH ()-[e]->() RETURN type(e) AS t, count(*) AS c",
        &Params::new(),
    )?;
    for row in &types {
        let c = row.get("c").and_then(Value::as_u64).unwrap_or(0) as usize;
        r.edges += c;
        if let Some(t) = row.get("t").and_then(Value::as_str) {
            r.types.insert(t.to_owned(), c);
        }
    }
    Ok(r)
}

fn listed(out: &mut Vec<String>, what: &str, items: &[String], hint: &str) {
    if items.is_empty() {
        return;
    }
    let shown: Vec<&str> = items.iter().take(LIST_LIMIT).map(String::as_str).collect();
    let more = items.len().saturating_sub(LIST_LIMIT);
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    out.push(format!(
        "{} {what}: {}{more} ({hint})",
        items.len(),
        shown.join(", ")
    ));
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Export: what one input holds, with typed values kept typed
// ---------------------------------------------------------------------------

/// A property value. Relate prints dates, times, durations, points and
/// vectors as plain JSON; `t` says which constructor makes the value again
/// (`date`, `point`, `vector`, ...), so a composed store keeps its types.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// `DATE`, `ZONED DATETIME`, `LOCAL DATETIME`, `ZONED TIME`,
    /// `LOCAL TIME`, `DURATION`, `POINT`, `VECTOR32`, `VECTOR64`; `None` for
    /// a plain value.
    pub t: Option<String>,
    /// The value as JSON.
    pub v: Value,
}

type Props = BTreeMap<String, Prop>;

fn props_of(row: &Row, props: &str, types: &str) -> Props {
    let values = row.get(props).and_then(Value::as_object);
    let mut out = Props::new();
    let Some(values) = values else { return out };
    let types: BTreeMap<String, String> = row
        .get(types)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let p = p.as_array()?;
                    Some((
                        p.first()?.as_str()?.to_owned(),
                        p.get(1)?.as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    for (k, v) in values {
        let ty = types.get(k).map(|t| t.trim_end_matches(" NOT NULL").trim());
        out.insert(k.clone(), typed(ty, v.clone()));
    }
    out
}

fn typed(ty: Option<&str>, v: Value) -> Prop {
    let plain = |v| Prop { t: None, v };
    let Some(ty) = ty else { return plain(v) };
    let scalar = [
        "DATE",
        "ZONED DATETIME",
        "LOCAL DATETIME",
        "ZONED TIME",
        "LOCAL TIME",
        "DURATION",
    ];
    if scalar.contains(&ty) {
        return Prop {
            t: Some(ty.to_owned()),
            v,
        };
    }
    if ty == "POINT" {
        let mut v = v;
        if let Some(o) = v.as_object_mut() {
            o.remove("crs");
        }
        return Prop {
            t: Some("POINT".into()),
            v,
        };
    }
    if ty.starts_with("VECTOR") {
        let t = if ty.contains("FLOAT32") {
            "VECTOR32"
        } else {
            "VECTOR64"
        };
        let values = v.get("values").cloned().unwrap_or(Value::Array(Vec::new()));
        return Prop {
            t: Some(t.into()),
            v: values,
        };
    }
    plain(v)
}

#[derive(Debug, Clone)]
struct NodeRow {
    labels: Vec<String>,
    key: String,
    props: Props,
}

#[derive(Debug, Clone)]
struct EdgeRow {
    a: String,
    ty: String,
    b: String,
    rk: Option<String>,
    props: Props,
}

/// One store's contents.
#[derive(Debug, Clone)]
struct Export {
    packs: Vec<PackInfo>,
    keyed: BTreeSet<String>,
    nodes: Vec<NodeRow>,
    edges: Vec<EdgeRow>,
}

fn export(relate: &Relate) -> Result<Export, GraphError> {
    let nodes = relate.query(
        "MATCH (n) WHERE NOT n:Pack AND n.key IS NOT NULL \
         RETURN labels(n) AS labels, n.key AS key, properties(n) AS props, \
                [k IN keys(n) | [k, valueType(n[k])]] AS types ORDER BY key",
        &Params::new(),
    )?;
    let edges = relate.query(
        "MATCH (a)-[e]->(b) WHERE NOT a:Pack AND NOT b:Pack AND a.key IS NOT NULL AND b.key IS NOT NULL \
         RETURN a.key AS a, type(e) AS type, b.key AS b, properties(e) AS props, \
                [k IN keys(e) | [k, valueType(e[k])]] AS types ORDER BY a, type, b",
        &Params::new(),
    )?;
    Ok(Export {
        packs: read_packs(relate)?,
        keyed: keyed_labels(relate)?,
        nodes: nodes
            .iter()
            .filter_map(|r| {
                let mut props = props_of(r, "props", "types");
                props.remove("key");
                Some(NodeRow {
                    labels: strings(r.get("labels")),
                    key: r.get("key")?.as_str()?.to_owned(),
                    props,
                })
            })
            .collect(),
        edges: edges
            .iter()
            .filter_map(|r| {
                let mut props = props_of(r, "props", "types");
                let rk = props
                    .remove("key")
                    .and_then(|p| p.v.as_str().map(str::to_owned));
                Some(EdgeRow {
                    a: r.get("a")?.as_str()?.to_owned(),
                    ty: r.get("type")?.as_str()?.to_owned(),
                    b: r.get("b")?.as_str()?.to_owned(),
                    rk,
                    props,
                })
            })
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// Compose
// ---------------------------------------------------------------------------

/// Which value stays when two packs disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Prefer {
    /// The pack applied first keeps its value.
    First,
    /// The pack applied last wins (the default).
    #[default]
    Last,
}

/// One input to a composition.
#[derive(Debug, Clone)]
pub struct Input {
    /// The store or bundle.
    pub path: PathBuf,
    /// What its nodes are attributed to when they carry no `packs`.
    pub name: String,
    /// Its `:Pack` nodes.
    pub packs: Vec<PackInfo>,
}

/// Two packs gave one property different values.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// The node's key, or `a -[TYPE]-> b` for a relationship.
    pub target: String,
    /// The property.
    pub property: String,
    /// The pack whose value stays, and the value.
    pub kept: (String, Value),
    /// The pack whose value is dropped, and the value.
    pub dropped: (String, Value),
}

/// A node of the composed store.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedNode {
    /// Its key.
    pub key: String,
    /// The label it is merged on.
    pub label: String,
    /// All its labels.
    pub labels: BTreeSet<String>,
    /// Its properties, `key` and `packs` left out.
    pub props: Props,
    /// The packs it came from, sorted.
    pub packs: BTreeSet<String>,
}

/// A relationship of the composed store.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedEdge {
    /// Start key.
    pub a: String,
    /// Its type.
    pub ty: String,
    /// End key.
    pub b: String,
    /// `r.key`, when the pack names it.
    pub rk: Option<String>,
    /// Its properties, `key` left out.
    pub props: Props,
}

/// What composing the inputs would make: the dry run, and what
/// [`write_plan`] writes.
#[derive(Debug, Clone)]
pub struct ComposePlan {
    /// The inputs, in the order they are applied.
    pub inputs: Vec<Input>,
    /// Every `:Pack` node, one per name (the newest version).
    pub packs: Vec<PackInfo>,
    /// The union of the packs' schema statements, in order.
    pub schema: Vec<String>,
    /// The nodes, by key.
    pub nodes: BTreeMap<String, MergedNode>,
    /// The relationships, by `(a, type, b, key)`.
    pub edges: BTreeMap<(String, String, String, String), MergedEdge>,
    /// Properties the inputs disagree on.
    pub conflicts: Vec<Conflict>,
    /// Nodes found in more than one input.
    pub shared_nodes: usize,
    /// Relationships found in more than one input.
    pub shared_edges: usize,
}

impl ComposePlan {
    /// Nodes by label (one count per label).
    pub fn labels(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for n in self.nodes.values() {
            for l in &n.labels {
                *out.entry(l.clone()).or_default() += 1;
            }
        }
        out
    }

    /// Relationships by type.
    pub fn types(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for e in self.edges.values() {
            *out.entry(e.ty.clone()).or_default() += 1;
        }
        out
    }
}

/// Read the inputs (read-only), order them by what they require, and merge
/// them in memory: nothing is written. Fails when a requirement is missing
/// or the inputs require each other in a cycle.
pub fn plan_compose(
    bin: &Path,
    inputs: &[PathBuf],
    prefer: Prefer,
) -> Result<ComposePlan, PackError> {
    if inputs.is_empty() {
        return Err(PackError::Invalid(
            "name at least one pack to compose".into(),
        ));
    }
    let mut read = Vec::new();
    for path in inputs {
        if !path.exists() {
            return Err(PackError::Invalid(format!(
                "{}: no such store",
                path.display()
            )));
        }
        let relate = Relate::new(bin, path).read_only();
        let ex = export(&relate)?;
        if ex.packs.is_empty() {
            return Err(PackError::Invalid(format!(
                "{}: not a pack (no :Pack node); `monk pack check` says why",
                path.display()
            )));
        }
        read.push((path.clone(), ex));
    }
    let order = order_inputs(&read)?;
    let mut plan = ComposePlan {
        inputs: Vec::new(),
        packs: Vec::new(),
        schema: Vec::new(),
        nodes: BTreeMap::new(),
        edges: BTreeMap::new(),
        conflicts: Vec::new(),
        shared_nodes: 0,
        shared_edges: 0,
    };
    let keyed: BTreeSet<String> = read
        .iter()
        .flat_map(|(_, e)| e.keyed.iter().cloned())
        .collect();
    let mut packs: BTreeMap<String, PackInfo> = BTreeMap::new();
    for &i in &order {
        let (path, ex) = &read[i];
        let name = input_name(path, &ex.packs);
        for p in &ex.packs {
            for s in &p.schema {
                if !plan.schema.contains(s) {
                    plan.schema.push(s.clone());
                }
            }
            match packs.get(&p.key) {
                Some(old) if version_at_least(&old.version, &p.version) => {}
                _ => {
                    packs.insert(p.key.clone(), p.clone());
                }
            }
        }
        for n in &ex.nodes {
            merge_node(&mut plan, &keyed, &name, n, prefer)?;
        }
        for e in &ex.edges {
            merge_edge(&mut plan, &name, e, prefer)?;
        }
        plan.inputs.push(Input {
            path: path.clone(),
            name,
            packs: ex.packs.clone(),
        });
    }
    plan.packs = packs.into_values().collect();
    Ok(plan)
}

/// The name an input's nodes are attributed to: a composed pack's own
/// name, else its one pack's, else the file's stem.
fn input_name(path: &Path, packs: &[PackInfo]) -> String {
    if let Some(p) = packs.iter().find(|p| !p.composed_of.is_empty()) {
        return p.name.clone();
    }
    if let [p] = packs {
        return p.name.clone();
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Inputs in an order where each comes after the inputs it requires; ties
/// keep the order given.
fn order_inputs(read: &[(PathBuf, Export)]) -> Result<Vec<usize>, PackError> {
    let n = read.len();
    let mut deps: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (i, (_, ex)) in read.iter().enumerate() {
        for p in &ex.packs {
            for text in &p.requires {
                let req = Requirement::parse(text)?;
                if ex.packs.iter().any(|q| req.met_by(q)) {
                    continue; // a composed input carries what it needs
                }
                let providers: Vec<usize> = (0..n)
                    .filter(|&j| j != i && read[j].1.packs.iter().any(|q| req.met_by(q)))
                    .collect();
                if providers.is_empty() {
                    let offered: Vec<String> = read
                        .iter()
                        .flat_map(|(_, e)| e.packs.iter())
                        .filter(|q| q.name == req.name)
                        .map(PackInfo::label)
                        .collect();
                    let why = if offered.is_empty() {
                        "no input provides it: add that pack to the inputs".to_owned()
                    } else {
                        format!("the inputs offer only {}", offered.join(", "))
                    };
                    return Err(PackError::Missing {
                        pack: p.label(),
                        requires: req.to_string(),
                        why,
                    });
                }
                deps[i].extend(providers);
            }
        }
    }
    let mut done = vec![false; n];
    let mut order = Vec::with_capacity(n);
    while order.len() < n {
        let next = (0..n).find(|&i| !done[i] && deps[i].iter().all(|&d| done[d]));
        match next {
            Some(i) => {
                done[i] = true;
                order.push(i);
            }
            None => {
                let stuck = (0..n)
                    .filter(|&i| !done[i])
                    .map(|i| read[i].0.display().to_string())
                    .collect();
                return Err(PackError::Cycle(stuck));
            }
        }
    }
    Ok(order)
}

fn merge_props(
    target: &str,
    into: &mut Props,
    from: &Props,
    kept_by: &str,
    by: &str,
    prefer: Prefer,
    conflicts: &mut Vec<Conflict>,
) {
    for (k, v) in from {
        if k == "packs" {
            continue;
        }
        match into.get(k) {
            None => {
                into.insert(k.clone(), v.clone());
            }
            Some(old) if old == v => {}
            Some(old) => {
                let (kept, dropped) = match prefer {
                    Prefer::First => ((kept_by, old.v.clone()), (by, v.v.clone())),
                    Prefer::Last => ((by, v.v.clone()), (kept_by, old.v.clone())),
                };
                conflicts.push(Conflict {
                    target: target.to_owned(),
                    property: k.clone(),
                    kept: (kept.0.to_owned(), kept.1),
                    dropped: (dropped.0.to_owned(), dropped.1),
                });
                if prefer == Prefer::Last {
                    into.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

fn merge_node(
    plan: &mut ComposePlan,
    keyed: &BTreeSet<String>,
    name: &str,
    n: &NodeRow,
    prefer: Prefer,
) -> Result<(), PackError> {
    let packs: BTreeSet<String> = match n.props.get("packs").map(|p| &p.v) {
        Some(Value::Array(a)) if !a.is_empty() => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => BTreeSet::from([name.to_owned()]),
    };
    match plan.nodes.get_mut(&n.key) {
        Some(m) => {
            plan.shared_nodes += 1;
            let by = m.packs.iter().cloned().collect::<Vec<_>>().join("+");
            merge_props(
                &n.key,
                &mut m.props,
                &n.props,
                &by,
                name,
                prefer,
                &mut plan.conflicts,
            );
            m.labels.extend(n.labels.iter().cloned());
            m.packs.extend(packs);
        }
        None => {
            let label = n
                .labels
                .iter()
                .find(|l| keyed.contains(*l))
                .cloned()
                .ok_or_else(|| {
                    PackError::Contract(vec![format!(
                        "{} {{key: {:?}}} has no label constrained on `key` (from {name})",
                        n.labels.join(":"),
                        n.key
                    )])
                })?;
            let mut props = n.props.clone();
            props.remove("packs");
            plan.nodes.insert(
                n.key.clone(),
                MergedNode {
                    key: n.key.clone(),
                    label,
                    labels: n.labels.iter().cloned().collect(),
                    props,
                    packs,
                },
            );
        }
    }
    Ok(())
}

fn merge_edge(
    plan: &mut ComposePlan,
    name: &str,
    e: &EdgeRow,
    prefer: Prefer,
) -> Result<(), PackError> {
    for k in [&e.a, &e.b] {
        if !plan.nodes.contains_key(k) {
            return Err(PackError::Contract(vec![format!(
                "a {} relationship in {name} ends at {k:?}, which no node has as its key",
                e.ty
            )]));
        }
    }
    let id = (
        e.a.clone(),
        e.ty.clone(),
        e.b.clone(),
        e.rk.clone().unwrap_or_default(),
    );
    match plan.edges.get_mut(&id) {
        Some(m) => {
            plan.shared_edges += 1;
            let target = format!("{} -[{}]-> {}", e.a, e.ty, e.b);
            merge_props(
                &target,
                &mut m.props,
                &e.props,
                "an earlier pack",
                name,
                prefer,
                &mut plan.conflicts,
            );
        }
        None => {
            plan.edges.insert(
                id,
                MergedEdge {
                    a: e.a.clone(),
                    ty: e.ty.clone(),
                    b: e.b.clone(),
                    rk: e.rk.clone(),
                    props: e.props.clone(),
                },
            );
        }
    }
    Ok(())
}

fn split(props: &Props) -> (Value, Value) {
    let mut plain = Map::new();
    let mut typed = Vec::new();
    for (k, p) in props {
        match &p.t {
            None => {
                plain.insert(k.clone(), p.v.clone());
            }
            Some(t) => typed.push(json!({"k": k, "t": t, "v": p.v})),
        }
    }
    (Value::Object(plain), Value::Array(typed))
}

const WRITE_NODES: &str = concat!(
    "UNWIND $nodes AS n MERGE (x:$(n.label) {key: n.key}) ",
    "SET x:$(n.labels), x += n.props ",
    "FOREACH (p IN n.typed | SET x[p.k] = ",
    "CASE p.t WHEN 'DATE' THEN date(p.v) WHEN 'ZONED DATETIME' THEN datetime(p.v) ",
    "WHEN 'LOCAL DATETIME' THEN localdatetime(p.v) WHEN 'ZONED TIME' THEN time(p.v) ",
    "WHEN 'LOCAL TIME' THEN localtime(p.v) WHEN 'DURATION' THEN duration(p.v) ",
    "WHEN 'POINT' THEN point(p.v) WHEN 'VECTOR32' THEN vector(p.v, size(p.v), FLOAT32) ",
    "WHEN 'VECTOR64' THEN vector(p.v, size(p.v), FLOAT64) ELSE p.v END)"
);

const EDGE_TAIL: &str = concat!(
    " SET r += e.props FOREACH (p IN e.typed | SET r[p.k] = ",
    "CASE p.t WHEN 'DATE' THEN date(p.v) WHEN 'ZONED DATETIME' THEN datetime(p.v) ",
    "WHEN 'LOCAL DATETIME' THEN localdatetime(p.v) WHEN 'ZONED TIME' THEN time(p.v) ",
    "WHEN 'LOCAL TIME' THEN localtime(p.v) WHEN 'DURATION' THEN duration(p.v) ",
    "WHEN 'POINT' THEN point(p.v) WHEN 'VECTOR32' THEN vector(p.v, size(p.v), FLOAT32) ",
    "WHEN 'VECTOR64' THEN vector(p.v, size(p.v), FLOAT64) ELSE p.v END)"
);

/// Write `plan` into `relate`: the schema in one transaction, then every
/// node, relationship and `:Pack` node (with `extra`, such as a composed
/// pack's own) in another. Idempotent: writing a plan twice changes
/// nothing. `relate` may be a store that already holds data (a mission
/// store being seeded); nodes merge on their keys.
pub fn write_plan(
    relate: &Relate,
    plan: &ComposePlan,
    extra: &[PackInfo],
) -> Result<(), GraphError> {
    let mut schema: Vec<&str> = vec![PACK_CONSTRAINT];
    schema.extend(
        plan.schema
            .iter()
            .map(String::as_str)
            .filter(|s| *s != PACK_CONSTRAINT),
    );
    relate.transaction(&schema, &Params::new())?;

    let nodes: Vec<Value> = plan
        .nodes
        .values()
        .map(|n| {
            let (mut props, typed) = split(&n.props);
            props["packs"] = json!(n.packs);
            json!({"key": n.key, "label": n.label, "labels": n.labels, "props": props, "typed": typed})
        })
        .collect();
    let edge = |e: &MergedEdge| {
        let (props, typed) = split(&e.props);
        let la = &plan.nodes[&e.a].label;
        let lb = &plan.nodes[&e.b].label;
        json!({"a": e.a, "la": la, "type": e.ty, "b": e.b, "lb": lb, "rk": e.rk, "props": props, "typed": typed})
    };
    let plain: Vec<Value> = plan
        .edges
        .values()
        .filter(|e| e.rk.is_none())
        .map(edge)
        .collect();
    let keyed: Vec<Value> = plan
        .edges
        .values()
        .filter(|e| e.rk.is_some())
        .map(edge)
        .collect();
    let packs: Vec<Value> = plan
        .packs
        .iter()
        .chain(extra)
        .map(PackInfo::to_props)
        .collect();
    let plain_stmt = format!(
        "UNWIND $plain AS e MATCH (a:$(e.la) {{key: e.a}}) MATCH (b:$(e.lb) {{key: e.b}}) \
         MERGE (a)-[r:$(e.type)]->(b){EDGE_TAIL}"
    );
    let keyed_stmt = format!(
        "UNWIND $keyed AS e MATCH (a:$(e.la) {{key: e.a}}) MATCH (b:$(e.lb) {{key: e.b}}) \
         MERGE (a)-[r:$(e.type) {{key: e.rk}}]->(b){EDGE_TAIL}"
    );
    relate.transaction(
        &[
            WRITE_NODES,
            &plain_stmt,
            &keyed_stmt,
            "UNWIND $packs AS p MERGE (x:Pack {key: p.key}) SET x += p",
        ],
        &params! { "nodes" => nodes, "plain" => plain, "keyed" => keyed, "packs" => packs },
    )
}

/// What the composed pack is called.
#[derive(Debug, Clone)]
pub struct ComposeOptions {
    /// Its name (`pack:<name>`).
    pub name: String,
    /// Its version.
    pub version: String,
    /// One line about it.
    pub description: String,
    /// Replace `out` if it exists.
    pub force: bool,
}

/// Write `plan` as a new pack bundle at `out`, with a `:Pack` node of its
/// own listing what it was composed of; checked before it is written.
pub fn compose_bundle(
    bin: &Path,
    plan: &ComposePlan,
    out: &Path,
    opts: &ComposeOptions,
) -> Result<PackInfo, PackError> {
    if !valid_name(&opts.name) {
        return Err(PackError::Invalid(format!(
            "pack name {:?}: use lower-case letters, digits and `-`",
            opts.name
        )));
    }
    if parse_version(&opts.version).is_none() {
        return Err(PackError::Invalid(format!(
            "version {:?}: use numbers separated by dots",
            opts.version
        )));
    }
    if out.extension().and_then(|e| e.to_str()) != Some("rl") {
        return Err(PackError::Invalid(format!(
            "{}: a pack is written to a `.rl` file",
            out.display()
        )));
    }
    if out.exists() && !opts.force {
        return Err(PackError::Exists(out.to_path_buf()));
    }
    if plan.packs.iter().any(|p| p.name == opts.name) {
        return Err(PackError::Invalid(format!(
            "an input is already named {:?}: give the composed pack another --name",
            opts.name
        )));
    }
    let tmp = tempfile::tempdir().map_err(io(out))?;
    let store = tmp.path().join("store");
    let relate = Relate::new(bin, &store);
    let own = PackInfo {
        key: format!("pack:{}", opts.name),
        name: opts.name.clone(),
        version: opts.version.clone(),
        description: opts.description.clone(),
        requires: Vec::new(),
        schema: plan.schema.clone(),
        built_with: relate.version()?,
        built_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        composed_of: plan.packs.iter().map(PackInfo::label).collect(),
    };
    write_plan(&relate, plan, std::slice::from_ref(&own))?;
    let report = check(&relate)?;
    if !report.errors.is_empty() {
        return Err(PackError::Contract(report.errors));
    }
    write_bundle(bin, &store, out)?;
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_top_level_semicolons_only() {
        let src = "// a comment; with a semicolon\n\
                   CREATE (a:X {key: 'x;y', t: \"two  spaces\"});\n\
                   /* block; comment */ MATCH (n)\n  RETURN n;\n\n";
        let s = split_statements(src).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], "CREATE (a:X {key: 'x;y', t: \"two  spaces\"})");
        assert!(s[1].starts_with("MATCH (n)"));
        assert!(s[1].ends_with("RETURN n"));
    }

    #[test]
    fn escaped_quotes_stay_inside_the_string() {
        let s = split_statements(r"CREATE (:X {t: 'it\'s; fine'}); RETURN 1").unwrap();
        assert_eq!(s, vec![r"CREATE (:X {t: 'it\'s; fine'})", "RETURN 1"]);
    }

    #[test]
    fn dot_commands_are_refused() {
        let e = split_statements("CREATE (:X);\n.commit\n").unwrap_err();
        assert!(e.contains("line 2"), "{e}");
        assert!(e.contains(".commit"), "{e}");
    }

    #[test]
    fn requirements_and_versions() {
        let r = Requirement::parse("math-foundations@>=1.2").unwrap();
        assert_eq!(r.name, "math-foundations");
        assert_eq!(r.min.as_deref(), Some("1.2"));
        assert_eq!(r.to_string(), "math-foundations@>=1.2");
        assert_eq!(Requirement::parse("x@2").unwrap().min.as_deref(), Some("2"));
        assert!(Requirement::parse("Bad Name").is_err());
        assert!(Requirement::parse("x@>=one").is_err());
        assert!(version_at_least("1.10", "1.9"));
        assert!(version_at_least("2", "1.9.9"));
        assert!(version_at_least("1.2", "1.2.0"));
        assert!(!version_at_least("1.1.9", "1.2"));
        let info = PackInfo {
            name: "x".into(),
            version: "1.0".into(),
            ..PackInfo::default()
        };
        assert!(Requirement::parse("x@>=1").unwrap().met_by(&info));
        assert!(!Requirement::parse("x@>=1.1").unwrap().met_by(&info));
    }

    #[test]
    fn schema_statements_must_be_idempotent_ddl() {
        assert!(schema_statement_ok(
            "CREATE CONSTRAINT c IF NOT EXISTS FOR (n:X) REQUIRE n.key IS UNIQUE"
        ));
        assert!(schema_statement_ok(
            "CREATE FULLTEXT INDEX f IF NOT EXISTS FOR (n:X) ON EACH [n.name]"
        ));
        assert!(!schema_statement_ok(
            "CREATE CONSTRAINT c FOR (n:X) REQUIRE n.key IS UNIQUE"
        ));
        assert!(!schema_statement_ok("MERGE (n:X {key: 'a'})"));
    }

    #[test]
    fn typed_values_keep_their_constructor() {
        assert_eq!(
            typed(Some("DATE"), json!("2026-01-02")).t.as_deref(),
            Some("DATE")
        );
        let p = typed(
            Some("POINT"),
            json!({"srid": 7203, "crs": "cartesian", "x": 1.0, "y": 2.0}),
        );
        assert_eq!(p.v, json!({"srid": 7203, "x": 1.0, "y": 2.0}));
        let v = typed(
            Some("VECTOR<FLOAT32 NOT NULL>(2)"),
            json!({"type": "FLOAT32", "dim": 2, "values": [0.5, 0.5]}),
        );
        assert_eq!(v.t.as_deref(), Some("VECTOR32"));
        assert_eq!(v.v, json!([0.5, 0.5]));
        assert_eq!(typed(Some("STRING"), json!("s")).t, None);
        assert_eq!(
            typed(Some("LIST<DATE NOT NULL>"), json!(["2026-01-01"])).t,
            None
        );
    }
}
