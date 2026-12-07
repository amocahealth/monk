//! `monk`: the command-line front door to a Monk vault.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use monk_core::{Config, MONK_DIR, find_vault_root};
use monk_graph::{Params, Relate, queries, sync_vault};
use monk_vault::Vault;

#[derive(Parser)]
#[command(
    name = "monk",
    version,
    about = "A local-first, AI-assisted second brain"
)]
struct Cli {
    /// Vault root. Defaults to the nearest ancestor of the current directory
    /// that holds a `.monk/` folder.
    #[arg(long, global = true, env = "MONK_VAULT")]
    vault: Option<PathBuf>,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Turn a folder of Markdown (new or existing, e.g. an Obsidian vault)
    /// into a Monk vault.
    Init {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Scan the vault and bring the harness graph up to date.
    Index,
    /// Show what a note links to and what links back to it.
    Links { note: String },
    /// Full-text search over note titles and bodies.
    Search {
        text: String,
        #[arg(short, long, default_value_t = 10)]
        limit: u32,
    },
    /// Node and edge counts of the harness graph.
    Stats,
    /// Run a Cypher statement against the harness graph, print JSON rows.
    /// Read-only unless --write is given.
    Query {
        cypher: String,
        /// Allow the statement to change the graph. `monk index` rebuilds
        /// vault-derived data, so hand edits to it do not last.
        #[arg(long)]
        write: bool,
    },
    /// Check the toolchain, the vault and the optional Neo4j server.
    Doctor,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Init { path } => init(&path),
        Cmd::Doctor => doctor(cli.vault),
        cmd => {
            let (root, cfg) = open_vault(cli.vault)?;
            let relate = Relate::new(&cfg.graph.relate_bin, cfg.graph_path(&root));
            run(cmd, &root, &relate)
        }
    }
}

fn run(cmd: Cmd, root: &Path, relate: &Relate) -> Result<()> {
    match cmd {
        Cmd::Index => {
            let scan = Vault::open(root)?.scan()?;
            for issue in &scan.issues {
                eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
            }
            let r = sync_vault(relate, &scan.notes)?;
            println!(
                "indexed {} notes: {} added, {} updated, {} unchanged, {} removed",
                scan.notes.len(),
                r.added,
                r.updated,
                r.unchanged,
                r.removed
            );
            println!(
                "{} links ({} to missing notes), {} tag uses",
                r.links + r.missing_links,
                r.missing_links,
                r.tags
            );
        }
        Cmd::Links { note } => {
            let id = queries::find_note(relate, &note)?
                .with_context(|| format!("no note named {note:?}; run `monk index` first?"))?;
            let l = queries::links(relate, &id)?;
            println!("{id}");
            println!("  links to ({}):", l.outgoing.len());
            for (target, exists) in &l.outgoing {
                println!("    {target}{}", if *exists { "" } else { "  (missing)" });
            }
            println!("  linked from ({}):", l.backlinks.len());
            for source in &l.backlinks {
                println!("    {source}");
            }
        }
        Cmd::Search { text, limit } => {
            for (id, score) in queries::search(relate, &text, limit)? {
                println!("{score:>6.2}  {id}");
            }
        }
        Cmd::Stats => println!(
            "{}",
            serde_json::to_string_pretty(&queries::stats(relate)?)?
        ),
        Cmd::Query { cypher, write } => {
            let relate = if write {
                relate.clone()
            } else {
                relate.clone().read_only()
            };
            for row in relate.query(&cypher, &Params::new())? {
                println!("{}", serde_json::to_string(&row)?);
            }
        }
        Cmd::Init { .. } | Cmd::Doctor => unreachable!("handled in main"),
    }
    Ok(())
}

fn open_vault(flag: Option<PathBuf>) -> Result<(PathBuf, Config)> {
    let root = match flag {
        Some(p) => p,
        None => find_vault_root(&env::current_dir()?)
            .context("not inside a Monk vault: run `monk init` or pass --vault")?,
    };
    if !root.join(MONK_DIR).is_dir() {
        bail!(
            "{} is not a Monk vault (no {MONK_DIR}/): run `monk init` there",
            root.display()
        );
    }
    let cfg = Config::load(&root)?;
    Ok((root, cfg))
}

fn init(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    let monk_dir = path.join(MONK_DIR);
    if monk_dir.is_dir() {
        println!("{} is already a Monk vault", path.display());
        return Ok(());
    }
    fs::create_dir_all(&monk_dir)?;
    Config::default().save(path)?;
    // The graph is derived and the env file holds secrets: never commit them.
    fs::write(monk_dir.join(".gitignore"), "graph/\n*.env\n")?;
    let has_notes = fs::read_dir(path)?
        .flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "md"));
    if !has_notes {
        fs::write(
            path.join("Welcome.md"),
            "# Welcome\n\nThis is your Monk vault. Write Markdown, link notes with \
             [[Wikilinks]], tag them with #tags, then run `monk index`.\n",
        )?;
    }
    println!("initialized Monk vault at {}", path.display());
    println!("next: `monk index` (needs `relate` on PATH), then `monk stats`");
    Ok(())
}

fn doctor(flag: Option<PathBuf>) -> Result<()> {
    let mut problems = 0;
    let mut check = |ok: bool, what: &str, detail: String| {
        println!("[{}] {what}: {detail}", if ok { " ok " } else { "FAIL" });
        if !ok {
            problems += 1;
        }
    };

    let vault = open_vault(flag);
    let (root, cfg) = match &vault {
        Ok((root, cfg)) => (Some(root.clone()), cfg.clone()),
        Err(_) => (None, Config::default()),
    };
    match &vault {
        Ok((root, _)) => check(true, "vault", root.display().to_string()),
        Err(e) => check(false, "vault", e.to_string()),
    }

    let relate = Relate::new(
        &cfg.graph.relate_bin,
        root.as_deref()
            .map(|r| cfg.graph_path(r))
            .unwrap_or_default(),
    );
    match relate.version() {
        Ok(v) => check(true, "relate", v),
        Err(e) => check(false, "relate", e.to_string()),
    }

    match &root {
        Some(root) if cfg.neo4j.enabled => {
            let env_file = cfg.neo4j_env_path(root);
            match neo4j_uri(&env_file) {
                Ok(uri) => {
                    let reachable = bolt_reachable(&uri);
                    check(
                        reachable,
                        "neo4j",
                        format!(
                            "{uri} {}",
                            if reachable {
                                "reachable"
                            } else {
                                "unreachable"
                            }
                        ),
                    );
                }
                Err(e) => check(false, "neo4j", e.to_string()),
            }
        }
        _ => println!("[skip] neo4j: disabled (set neo4j.enabled = true in .monk/config.toml)"),
    }

    let key = env::var_os("ANTHROPIC_API_KEY").is_some();
    println!(
        "[{}] claude: {}",
        if key { " ok " } else { "info" },
        if key {
            "ANTHROPIC_API_KEY set"
        } else {
            "no ANTHROPIC_API_KEY (agent is phase 3)"
        }
    );

    if problems > 0 {
        bail!("{problems} problem(s) found");
    }
    Ok(())
}

fn neo4j_uri(env_file: &Path) -> Result<String> {
    let text = fs::read_to_string(env_file)
        .with_context(|| format!("cannot read {} (copy .env.example)", env_file.display()))?;
    text.lines()
        .find_map(|l| l.trim().strip_prefix("NEO4J_URI="))
        .map(|v| v.trim().trim_matches('"').to_owned())
        .with_context(|| format!("NEO4J_URI missing in {}", env_file.display()))
}

/// A TCP connect to the Bolt port; enough to tell "not running" apart from
/// "running". Authentication is checked by the tools that use it.
fn bolt_reachable(uri: &str) -> bool {
    let host_port = uri
        .split("://")
        .nth(1)
        .unwrap_or(uri)
        .split('/')
        .next()
        .unwrap_or_default();
    let host_port = if host_port.contains(':') {
        host_port.to_owned()
    } else {
        format!("{host_port}:7687")
    };
    host_port
        .to_socket_addrs()
        .ok()
        .and_then(|mut addrs| addrs.next())
        .is_some_and(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok())
}
