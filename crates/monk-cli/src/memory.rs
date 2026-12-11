//! `monk promote`, `monk recall`, `monk memory status`: long-term memory
//! in Neo4j (docs/memory.md).

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use monk_core::{Config, ScopeConfig};
use monk_graph::{Relate, map};
use monk_memory::{Neo4jEnv, QueryApi, promote, recall};
use monk_vault::Vault;
use serde_json::{Map, Value};

/// The scope flags of `monk promote`.
pub(crate) struct ScopeArgs {
    pub scope: Option<String>,
    pub tags: Vec<String>,
    pub folders: Vec<String>,
    pub ids: Vec<String>,
    pub queries: Vec<String>,
    pub with_body: bool,
}

/// Neo4j's env and a Query API client, refusing a remote server unless
/// `[memory] allow_remote`.
fn connect(root: &Path, cfg: &Config, timeout: Duration) -> Result<(Neo4jEnv, QueryApi)> {
    if !cfg.neo4j.enabled {
        bail!(
            "long-term memory is off: set [neo4j] enabled = true in .monk/config.toml (see docs/memory.md)"
        );
    }
    let env = Neo4jEnv::load(&cfg.neo4j_env_path(root))?;
    env.check_local(cfg.memory.allow_remote)?;
    let api = QueryApi::new(&env, timeout)?;
    Ok((env, api))
}

/// This vault's name in long-term memory.
fn vault_name(root: &Path, cfg: &Config) -> String {
    let name = cfg.memory.vault.trim();
    if !name.is_empty() {
        return name.to_owned();
    }
    root.canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "vault".into())
}

pub(crate) fn promote_cmd(
    root: &Path,
    relate: &Relate,
    args: ScopeArgs,
    apply: bool,
) -> Result<()> {
    let cfg = Config::load(root)?;
    let mut scope = match &args.scope {
        None => ScopeConfig::default(),
        Some(name) => cfg.memory.scopes.get(name).cloned().with_context(|| {
            let names: Vec<&str> = cfg.memory.scopes.keys().map(String::as_str).collect();
            format!(
                "no scope {name:?} in [memory.scopes]; defined: {}",
                if names.is_empty() {
                    "none".into()
                } else {
                    names.join(", ")
                }
            )
        })?,
    };
    scope.tags.extend(args.tags);
    scope.folders.extend(args.folders);
    scope.ids.extend(args.ids);
    scope.queries.extend(args.queries);
    if scope.tags.is_empty()
        && scope.folders.is_empty()
        && scope.ids.is_empty()
        && scope.queries.is_empty()
    {
        bail!(
            "name a scope from [memory.scopes] or pass --tag, --folder, --id or --query (--folder / takes every note)"
        );
    }
    let bodies = args.with_body || scope.bodies.unwrap_or(cfg.memory.bodies);

    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let mut query_ids = BTreeSet::new();
    if !scope.queries.is_empty() {
        let ro = relate.clone().read_only();
        for name in &scope.queries {
            let cypher = cfg
                .queries
                .get(name)
                .with_context(|| format!("no saved query {name:?} in [queries]"))?;
            let filter = map::MapFilter {
                query: Some(cypher.clone()),
                ..Default::default()
            };
            query_ids.extend(map::scope(&ro, &filter)?.unwrap_or_default());
        }
    }
    let selected = promote::select(&notes, &scope, &query_ids);
    if selected.is_empty() {
        println!("no notes in that scope");
        return Ok(());
    }
    let name = vault_name(root, &cfg);
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let staged = promote::stage(&notes, &selected, &name, bodies, &now);
    println!(
        "promote {} note(s) from vault {name:?} ({}):",
        selected.len(),
        if bodies {
            "with bodies"
        } else {
            "titles, tags, properties and links; no bodies"
        }
    );
    for id in &selected {
        println!("  {id}");
    }
    println!(
        "{} entit(ies), {} tag(s), {} link(s), {} mention(s)",
        staged.entities.len(),
        staged.tags.len(),
        staged.links.len(),
        staged.mentions.len()
    );

    let (env, api) = connect(root, &cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
    let ids: Vec<String> = notes.iter().map(|n| n.id.as_str().to_owned()).collect();
    let out = promote::execute(
        &cfg.graph.relate_bin,
        root,
        &env,
        &api,
        &name,
        &staged,
        &ids,
        &now,
        !apply,
    )?;
    if !apply {
        println!("relate push plan: {}", summarize(&out.report));
        println!("dry run: nothing written. Run again with --apply to promote.");
        return Ok(());
    }
    println!("pushed: {}", summarize(&out.report));
    println!(
        "{} stale link(s) removed, {} note(s) no longer in the vault archived",
        out.dropped, out.archived
    );
    Ok(())
}

/// relate push's JSON report, one line per label and relationship type:
/// `Note: 7 (7 new, 0 updated)`.
fn summarize(report: &Value) -> String {
    let Some(items) = report.get("entities").and_then(Value::as_array) else {
        return report.to_string();
    };
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let lines: Vec<String> = items
        .iter()
        .map(|e| {
            let skipped: u64 = e
                .get("skipped")
                .and_then(Value::as_object)
                .map(|m| m.values().filter_map(Value::as_u64).sum())
                .unwrap_or(0);
            format!(
                "\n  {}: {} ({} new, {} updated{})",
                e.get("entity").and_then(Value::as_str).unwrap_or("?"),
                n(e, "total"),
                n(e, "created"),
                n(e, "updated"),
                if skipped > 0 {
                    format!(", {skipped} skipped")
                } else {
                    String::new()
                }
            )
        })
        .collect();
    lines.concat()
}

pub(crate) fn recall_cmd(
    root: &Path,
    cypher: &str,
    params: &[String],
    limit: Option<usize>,
) -> Result<()> {
    let cfg = Config::load(root)?;
    let mut p = Map::new();
    for kv in params {
        let (k, v) = kv
            .split_once('=')
            .with_context(|| format!("--param {kv:?}: expected name=value"))?;
        let v = serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.to_owned()));
        p.insert(k.trim().to_owned(), v);
    }
    let (_, api) = connect(root, &cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
    let limit = limit.unwrap_or(cfg.memory.row_limit);
    let out = recall::recall(&api, cypher, &Value::Object(p), limit)?;
    for row in &out.rows.values {
        let obj: Map<String, Value> = out
            .rows
            .fields
            .iter()
            .cloned()
            .zip(row.iter().cloned())
            .collect();
        println!("{}", serde_json::to_string(&obj)?);
    }
    if out.truncated {
        eprintln!("(stopped at {limit} rows; raise with --limit or [memory] row_limit)");
    }
    Ok(())
}

pub(crate) fn status_cmd(root: &Path) -> Result<()> {
    let cfg = Config::load(root)?;
    let (env, api) = connect(root, &cfg, Duration::from_secs(10))?;
    api.health()?;
    println!(
        "Neo4j at {} (database {}), this vault is {:?}",
        env.query_api_origin()?,
        env.database,
        vault_name(root, &cfg)
    );
    let rows = promote::status(&api)?;
    if rows.values.is_empty() {
        println!("nothing promoted yet");
    }
    for r in &rows.values {
        let s = |i: usize| {
            r.get(i).map_or(String::new(), |v| {
                v.as_str().map_or(v.to_string(), str::to_owned)
            })
        };
        println!(
            "  {}: {} note(s), {} archived, last promoted {}",
            s(0),
            s(1),
            s(2),
            s(3)
        );
    }
    Ok(())
}

/// `monk doctor`'s Neo4j line: reachable, and the credentials work.
pub(crate) fn doctor_line(root: &Path, cfg: &Config) -> (bool, String) {
    match connect(root, cfg, Duration::from_secs(5)) {
        Ok((env, api)) => {
            let origin = env.query_api_origin().unwrap_or_default();
            match api.health() {
                Ok(()) => (true, format!("{origin} answers")),
                Err(e) => (false, e.to_string()),
            }
        }
        Err(e) => (false, e.to_string()),
    }
}
