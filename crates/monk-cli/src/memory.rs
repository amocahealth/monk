//! `monk promote`, `monk recall`, `monk memory`: long-term memory in the
//! memory store, a Relate store shared by the user's vaults, and its
//! optional Neo4j backup (docs/memory.md, docs/adr/0029).

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use monk_core::{Config, ScopeConfig};
use monk_graph::{Relate, map};
use monk_memory::{MemoryStore, Neo4jEnv, QueryApi, backup, promote, recall, restore, schedule};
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
    Ok(schedule::connect(root, cfg, timeout)?)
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
    promote::vault_name(root, cfg)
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

/// `monk promote --suggest`: rank the notes not promoted yet; with
/// `--pick`, promote those (a dry run without `--apply`); with
/// `--dismiss`, keep them off later lists.
pub(crate) fn suggest_cmd(
    root: &Path,
    relate: &Relate,
    limit: usize,
    pick: &[usize],
    dismiss: &[usize],
    with_body: bool,
    apply: bool,
) -> Result<()> {
    use monk_memory::suggest;
    let cfg = Config::load(root)?;
    let name = vault_name(root, &cfg);
    let store = cfg.memory_store_path();
    let notes = Vault::open(root)?.scan()?.notes;
    let mut skip = suggest::dismissed(&store, &name);
    if let Some(ro) = MemoryStore::reader(&cfg.graph.relate_bin, &store, cfg.memory.timeout_secs) {
        skip.extend(suggest::promoted(&ro, &name)?);
    }
    let now = chrono::Utc::now().timestamp_millis();
    let ranked = suggest::suggest(&notes, &cfg.memory.suggest, &skip, now);
    let shown = &ranked[..ranked.len().min(limit)];
    let chosen = |numbers: &[usize]| -> Result<Vec<String>> {
        numbers
            .iter()
            .map(|&n| {
                n.checked_sub(1)
                    .and_then(|i| shown.get(i))
                    .map(|c| c.id.clone())
                    .with_context(|| format!("no suggestion {n}: the list has {}", shown.len()))
            })
            .collect()
    };
    if !dismiss.is_empty() {
        let ids = chosen(dismiss)?;
        suggest::dismiss(&store, &name, &ids)?;
        for id in &ids {
            println!("dismissed {id}");
        }
        return Ok(());
    }
    if !pick.is_empty() {
        let ids = chosen(pick)?;
        return promote_cmd(
            root,
            relate,
            ScopeArgs {
                scope: None,
                tags: Vec::new(),
                folders: Vec::new(),
                ids,
                queries: Vec::new(),
                with_body,
            },
            apply,
        );
    }
    if shown.is_empty() {
        println!("no suggestions: every note with a signal is promoted or dismissed");
        return Ok(());
    }
    for (i, c) in shown.iter().enumerate() {
        println!(
            "{:>3}. {} ({:.1}): {}",
            i + 1,
            c.id,
            c.score,
            c.reasons.join(", ")
        );
    }
    println!(
        "{} of {} shown. Promote some with --pick 1,3 (add --apply to write); hide some with --dismiss 2.",
        shown.len(),
        ranked.len()
    );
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
        match Neo4jEnv::load(&cfg.neo4j_env_path(root)) {
            Ok(env) => println!("its password comes from {}", env.password_from.label()),
            Err(e) => println!("the backup cannot sign in: {e}"),
        }
    } else {
        println!("no Neo4j backup set up (optional, see docs/memory.md)");
    }
    let every = cfg.memory.backup_every_hours;
    match schedule::next(&path, every) {
        None => println!("scheduled backups off ([memory] backup_every_hours = 0)"),
        Some(at) => println!(
            "scheduled every {every} h ({}); next {}",
            if cfg.neo4j.enabled {
                "to Neo4j"
            } else {
                "as a snapshot"
            },
            at.format("%Y-%m-%d %H:%M UTC")
        ),
    }
    let snaps = schedule::snapshots(&schedule::snapshots_dir(&path));
    if let Some(newest) = snaps.first() {
        println!(
            "{} snapshot(s), newest {} (keeping {})",
            snaps.len(),
            newest.display(),
            cfg.memory.keep_snapshots
        );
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

pub(crate) fn restore_cmd(root: &Path, from_snapshot: Option<&Path>, apply: bool) -> Result<()> {
    let cfg = Config::load(root)?;
    let path = cfg.memory_store_path();
    let bin = &cfg.graph.relate_bin;
    let parent = path
        .parent()
        .context("the memory store's path has no parent folder")?;
    std::fs::create_dir_all(parent)?;
    let scratch = tempfile::Builder::new()
        .prefix("restore-")
        .tempdir_in(parent)?;
    let pulled = scratch.path().join("graph");
    let (got, source) = match from_snapshot {
        Some(file) => {
            println!("copy long-term memory from the snapshot {}", file.display());
            (restore::from_snapshot(bin, file, &pulled)?, "the snapshot")
        }
        None => {
            let (env, api) = connect(root, &cfg, Duration::from_secs(cfg.memory.timeout_secs))?;
            api.health()?;
            println!(
                "pull long-term memory from Neo4j at {} (database {})",
                env.query_api_origin()?,
                env.database
            );
            (restore::pull(bin, &env, &pulled)?, "Neo4j")
        }
    };
    println!(
        "{source} holds {} note(s), {} entit(ies), {} tag(s), {} relationship(s)",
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
    let dir = schedule::snapshots_dir(&path);
    let file = restore::snapshot(
        &cfg.graph.relate_bin,
        &path,
        &dir,
        &schedule::stamp(chrono::Utc::now()),
    )?;
    println!("{}", file.display());
    let pruned = schedule::prune(&dir, cfg.memory.keep_snapshots)?;
    if !pruned.is_empty() {
        println!(
            "{} older snapshot(s) removed ([memory] keep_snapshots = {})",
            pruned.len(),
            cfg.memory.keep_snapshots
        );
    }
    Ok(())
}

/// `monk memory login`: the backup's password into the OS keychain, its
/// address and user into the env file (never the password).
pub(crate) fn login_cmd(root: &Path, uri: Option<String>, user: Option<String>) -> Result<()> {
    let cfg = Config::load(root)?;
    let current = cfg.neo4j_env_path(root);
    // A new env file goes beside the memory store, for every vault.
    let file = if current.is_file() {
        current
    } else {
        monk_core::paths::memory_dir().join("neo4j.env")
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let value = |key: &str| {
        text.lines().find_map(|l| {
            let l = l.trim();
            let l = l.strip_prefix("export ").unwrap_or(l);
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches(['"', '\'']).to_owned())
        })
    };
    let uri = uri
        .or_else(|| value("NEO4J_URI"))
        .context("give the server with --uri (neo4j+s://host for another machine)")?;
    let user = user
        .or_else(|| value("NEO4J_USERNAME"))
        .unwrap_or_else(|| "neo4j".into());
    let account = monk_memory::keychain_account(&uri);
    eprint!("Password for {user} at {uri}: ");
    let password = read_secret()?;
    if password.is_empty() {
        bail!("no password given; nothing saved");
    }
    monk_core::keychain::set(&account, &password)?;
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| {
            let k = l
                .trim()
                .trim_start_matches("export ")
                .split('=')
                .next()
                .unwrap_or("")
                .trim();
            !matches!(k, "NEO4J_URI" | "NEO4J_USERNAME" | "NEO4J_PASSWORD")
        })
        .map(str::to_owned)
        .collect();
    let dropped = value("NEO4J_PASSWORD").is_some();
    lines.insert(0, format!("NEO4J_USERNAME={user}"));
    lines.insert(0, format!("NEO4J_URI={uri}"));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&file, lines.join("\n") + "\n")?;
    println!("saved the password in the keychain ({account})");
    println!("wrote NEO4J_URI and NEO4J_USERNAME to {}", file.display());
    if dropped {
        println!("removed the password that was in that file");
    }
    if !cfg.neo4j.enabled {
        println!("set [neo4j] enabled = true in .monk/config.toml to use the backup");
    }
    let env = Neo4jEnv::load(&file)?;
    if let Err(e) = env.check_transport(cfg.memory.allow_remote) {
        println!("note: {e}");
    }
    Ok(())
}

/// One line from standard input, not echoed at a Unix terminal.
fn read_secret() -> Result<String> {
    use std::io::{BufRead, IsTerminal};
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal() && cfg!(unix);
    // stty acts on the terminal it inherits as its standard input.
    let stty = |arg: &str| std::process::Command::new("stty").arg(arg).status();
    if tty {
        let _ = stty("-echo");
    }
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line);
    if tty {
        let _ = stty("echo");
        eprintln!();
    }
    read?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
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
                Ok(()) => (
                    true,
                    format!(
                        "{origin} answers (password from {}); {last}",
                        env.password_from.label()
                    ),
                ),
                Err(e) => (false, e.to_string()),
            }
        }
        Err(e) => (false, e.to_string()),
    }
}
