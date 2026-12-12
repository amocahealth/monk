//! `monk promote`, `monk recall`, `monk memory`: long-term memory in the
//! memory store, a Relate store shared by the user's vaults, and its
//! optional Neo4j backup (docs/memory.md, docs/adr/0029).

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use monk_core::{Config, ScopeConfig};
use monk_graph::{Relate, map};
use monk_memory::{MemoryStore, Neo4jEnv, QueryApi, backup, promote, recall, restore};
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

/// The Neo4j backup's env and a Query API client. Refuses when no backup
/// is set up, and a server Monk must not reach (plaintext off this
/// machine, or remote when `[memory] allow_remote` is off).
fn connect(root: &Path, cfg: &Config, timeout: Duration) -> Result<(Neo4jEnv, QueryApi)> {
    if !cfg.neo4j.enabled {
        bail!(
            "no Neo4j backup is set up: set [neo4j] enabled = true and put the server in {} (see docs/memory.md)",
            cfg.neo4j_env_path(root).display()
        );
    }
    let env = Neo4jEnv::load(&cfg.neo4j_env_path(root))?;
    env.check_transport(cfg.memory.allow_remote)?;
    let api = QueryApi::new(&env, timeout)?;
    Ok((env, api))
}

/// A read-only handle on the memory store, or why there is none.
fn reader(cfg: &Config) -> Result<Relate> {
    let path = cfg.memory_store_path();
    MemoryStore::reader(&cfg.graph.relate_bin, &path, cfg.memory.timeout_secs).with_context(|| {
        format!(
            "long-term memory is empty: nothing promoted yet ({} does not exist)",
            path.display()
        )
    })
}

/// Now, as an ISO-8601 UTC time.
fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Now, for file names: `20261212T080000Z`.
fn stamp() -> String {
    chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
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
    let now = now();
    let staged = promote::stage(&notes, &selected, &name, bodies, &now);
    let path = cfg.memory_store_path();
    println!(
        "promote {} note(s) from vault {name:?} into {} ({}):",
        selected.len(),
        path.display(),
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

    let ids: Vec<String> = notes.iter().map(|n| n.id.as_str().to_owned()).collect();
    let bin = &cfg.graph.relate_bin;
    if !apply {
        let ro = MemoryStore::reader(bin, &path, cfg.memory.timeout_secs);
        let plan = promote::plan(ro.as_ref(), &staged, &name, &ids)?;
        println!("{}", describe(&plan, false));
        println!("dry run: nothing written. Run again with --apply to promote.");
        return Ok(());
    }
    let store = MemoryStore::open(bin, &path)?;
    let plan = promote::apply(&store, &staged, &name, &ids, &now)?;
    println!("{}", describe(&plan, true));
    if cfg.neo4j.enabled {
        println!("`monk memory backup` copies it to the Neo4j backup.");
    }
    Ok(())
}

/// One line on what a promotion does or did.
fn describe(plan: &promote::Plan, done: bool) -> String {
    let mut out = format!(
        "{} new, {} updated, {} kept (the stored copy is newer); {} stale link(s) {}, {} note(s) no longer in the vault {}",
        plan.new.len(),
        plan.updated.len(),
        plan.kept_newer.len(),
        plan.dropped,
        if done { "removed" } else { "to remove" },
        plan.archive.len(),
        if done { "archived" } else { "to archive" },
    );
    for id in &plan.archive {
        out.push_str(&format!("\n  archive {id}"));
    }
    out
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
    neo4j: bool,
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
    let limit = limit.unwrap_or(cfg.memory.row_limit);
    let out = if neo4j {
        let (_, api) = connect(root, &cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
        recall::recall_remote(&api, cypher, &Value::Object(p), limit)?
    } else {
        recall::recall(&reader(&cfg)?, cypher, &p, limit)?
    };
    for row in &out.rows {
        println!("{}", serde_json::to_string(row)?);
    }
    if out.truncated {
        eprintln!("(stopped at {limit} rows; raise with --limit or [memory] row_limit)");
    }
    Ok(())
}

pub(crate) fn status_cmd(root: &Path) -> Result<()> {
    let cfg = Config::load(root)?;
    let path = cfg.memory_store_path();
    println!(
        "memory store {}, this vault is {:?}",
        path.display(),
        vault_name(root, &cfg)
    );
    match MemoryStore::reader(&cfg.graph.relate_bin, &path, cfg.memory.timeout_secs) {
        None => println!("nothing promoted yet"),
        Some(ro) => {
            let rows = monk_memory::status(&ro)?;
            if rows.is_empty() {
                println!("nothing promoted yet");
            }
            for r in &rows {
                println!(
                    "  {}: {} note(s), {} archived, last promoted {}",
                    r.vault, r.notes, r.archived, r.last_promoted
                );
            }
        }
    }
    if cfg.neo4j.enabled {
        match backup::last(&path) {
            Some(b) => println!(
                "last backup {} to {} (database {})",
                b["at"].as_str().unwrap_or("?"),
                b["origin"].as_str().unwrap_or("?"),
                b["database"].as_str().unwrap_or("?"),
            ),
            None => println!("not backed up yet: `monk memory backup --apply`"),
        }
    } else {
        println!("no Neo4j backup set up (optional, see docs/memory.md)");
    }
    Ok(())
}

pub(crate) fn path_cmd(root: &Path) -> Result<()> {
    let cfg = Config::load(root)?;
    println!("{}", cfg.memory_store_path().display());
    Ok(())
}

pub(crate) fn backup_cmd(root: &Path, apply: bool) -> Result<()> {
    let cfg = Config::load(root)?;
    let path = cfg.memory_store_path();
    if !path.exists() {
        bail!("long-term memory is empty: nothing to back up (promote notes first)");
    }
    let (env, api) = connect(root, &cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
    let origin = env.query_api_origin()?;
    println!(
        "back up {} to Neo4j at {origin} (database {})",
        path.display(),
        env.database
    );
    let out = backup::backup(&cfg.graph.relate_bin, &path, &env, &api, !apply)?;
    if !apply {
        println!("relate push plan: {}", summarize(&out.report));
        println!("dry run: nothing written. Run again with --apply to back up.");
        return Ok(());
    }
    println!("pushed: {}", summarize(&out.report));
    println!("{} stale link(s) removed from Neo4j", out.dropped);
    backup::record(&path, &origin, &env.database, &now())?;
    Ok(())
}

pub(crate) fn restore_cmd(root: &Path, apply: bool) -> Result<()> {
    let cfg = Config::load(root)?;
    let path = cfg.memory_store_path();
    let (env, api) = connect(root, &cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
    api.health()?;
    let bin = &cfg.graph.relate_bin;
    let parent = path
        .parent()
        .context("the memory store's path has no parent folder")?;
    std::fs::create_dir_all(parent)?;
    let scratch = tempfile::Builder::new()
        .prefix("restore-")
        .tempdir_in(parent)?;
    let pulled = scratch.path().join("graph");
    println!(
        "pull long-term memory from Neo4j at {} (database {})",
        env.query_api_origin()?,
        env.database
    );
    let got = restore::pull(bin, &env, &pulled)?;
    println!(
        "Neo4j holds {} note(s), {} entit(ies), {} tag(s), {} relationship(s)",
        got.notes, got.entities, got.tags, got.relationships
    );
    if path.exists() {
        let have = restore::counts(bin, &path)?;
        println!(
            "the memory store holds {} note(s), {} entit(ies), {} tag(s), {} relationship(s)",
            have.notes, have.entities, have.tags, have.relationships
        );
    }
    if !apply {
        println!(
            "dry run: the memory store is unchanged. Run again with --apply to replace it (it is kept beside it)."
        );
        return Ok(());
    }
    match restore::swap(&path, &pulled, &stamp())? {
        Some(kept) => println!("restored; the previous store is kept at {}", kept.display()),
        None => println!("restored into {}", path.display()),
    }
    Ok(())
}

pub(crate) fn snapshot_cmd(root: &Path) -> Result<()> {
    let cfg = Config::load(root)?;
    let path = cfg.memory_store_path();
    if !path.exists() {
        bail!("long-term memory is empty: nothing to snapshot");
    }
    let dir = path
        .parent()
        .map(|p| p.join("snapshots"))
        .context("the memory store's path has no parent folder")?;
    let file = restore::snapshot(&cfg.graph.relate_bin, &path, &dir, &stamp())?;
    println!("{}", file.display());
    Ok(())
}

/// `monk doctor`'s memory line: where the store is and what it holds.
pub(crate) fn doctor_memory(cfg: &Config) -> (bool, String) {
    let path = cfg.memory_store_path();
    match MemoryStore::reader(&cfg.graph.relate_bin, &path, 10) {
        None => (
            true,
            format!("{} (empty: nothing promoted yet)", path.display()),
        ),
        Some(ro) => match monk_memory::status(&ro) {
            Ok(rows) => {
                let notes: u64 = rows.iter().map(|r| r.notes).sum();
                (
                    true,
                    format!(
                        "{}: {notes} note(s) from {} vault(s)",
                        path.display(),
                        rows.len()
                    ),
                )
            }
            Err(e) => (false, format!("{}: {e}", path.display())),
        },
    }
}

/// `monk doctor`'s Neo4j backup line: reachable over an allowed transport,
/// and the credentials work.
pub(crate) fn doctor_line(root: &Path, cfg: &Config) -> (bool, String) {
    match connect(root, cfg, Duration::from_secs(5)) {
        Ok((env, api)) => {
            let origin = env.query_api_origin().unwrap_or_default();
            let last = backup::last(&cfg.memory_store_path())
                .and_then(|b| b["at"].as_str().map(str::to_owned))
                .map_or_else(
                    || "never backed up".to_owned(),
                    |at| format!("last backup {at}"),
                );
            match api.health() {
                Ok(()) => (true, format!("{origin} answers; {last}")),
                Err(e) => (false, e.to_string()),
            }
        }
        Err(e) => (false, e.to_string()),
    }
}
