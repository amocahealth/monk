//! `monk`: the command-line front door to a Monk vault.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use monk_core::{Config, MONK_DIR, find_vault_root};
use monk_graph::map::{self, MapOptions};
use monk_graph::{IndexOutcome, Params, Relate, index_vault, queries};
use monk_vault::{Debounce, Vault, VaultWatcher};
use monk_view::HtmlOptions;

/// How often an index retries when another process holds the graph store.
const LOCK_RETRIES: u32 = 3;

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
    /// Index, then keep the graph up to date as notes change (Ctrl-C stops).
    Watch {
        /// Wait this long after the last change before re-indexing (ms).
        #[arg(long, default_value_t = 500, value_name = "MS")]
        debounce: u64,
    },
    /// Show what a note links to and what links back to it.
    Links { note: String },
    /// Draw a mind map / graph of a note's neighbourhood or the whole vault.
    Map {
        /// Note to center on (id, title or file name). Omit for the most
        /// connected notes of the whole vault.
        note: Option<String>,
        /// How many links away from the note to go (1-5).
        #[arg(short, long, default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..=5))]
        depth: u32,
        /// Maximum number of notes in the map.
        #[arg(long, default_value_t = 300)]
        limit: usize,
        /// Also show tags as nodes.
        #[arg(long)]
        tags: bool,
        #[arg(short, long, value_enum, default_value_t = MapFormat::Html)]
        format: MapFormat,
        /// Where to write it; `-` for stdout. Default: html goes to
        /// `.monk/views/<note>.html`, the others to stdout.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Open the HTML map in the default browser.
        #[arg(long)]
        open: bool,
    },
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

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum MapFormat {
    /// Interactive page: mind map and graph views, works offline.
    Html,
    /// Mermaid `mindmap` block to paste into a note.
    Mermaid,
    /// Nodes and edges as JSON.
    Json,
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
            let outcome = index_vault(&Vault::open(root)?, relate, LOCK_RETRIES)?;
            print_outcome(&outcome);
            let r = &outcome.report;
            println!(
                "{} links ({} to missing notes), {} tag uses",
                r.links + r.missing_links,
                r.missing_links,
                r.tags
            );
        }
        Cmd::Watch { debounce } => watch(root, relate, debounce)?,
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
        Cmd::Map {
            note,
            depth,
            limit,
            tags,
            format,
            out,
            open,
        } => {
            let opts = MapOptions { depth, limit, tags };
            let ro = relate.clone().read_only();
            let (graph, title, slug) = match &note {
                Some(name) => {
                    let id = queries::find_note(&ro, name)?.with_context(|| {
                        format!("no note named {name:?}; run `monk index` first?")
                    })?;
                    let g = map::neighborhood(&ro, &id, opts)?
                        .with_context(|| format!("note {id:?} vanished from the graph"))?;
                    let title = g.nodes[0].label.clone();
                    (g, title, slug(&id))
                }
                None => {
                    let name = root
                        .canonicalize()
                        .ok()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| "vault".into());
                    (map::whole_vault(&ro, opts)?, name, "vault".to_owned())
                }
            };
            if graph.truncated {
                eprintln!("note: map cut at {limit} notes; raise --limit to see more");
            }
            let text = match format {
                MapFormat::Html => monk_view::html(
                    &graph,
                    &HtmlOptions {
                        title,
                        vault_root: root.canonicalize().ok().map(|p| p.display().to_string()),
                    },
                ),
                MapFormat::Mermaid => monk_view::mermaid(&graph, &title),
                MapFormat::Json => monk_view::json(&graph),
            };
            let dest = match (out, format) {
                (Some(p), _) if p.as_os_str() == "-" => None,
                (Some(p), _) => Some(p),
                (None, MapFormat::Html) => Some(
                    root.join(MONK_DIR)
                        .join("views")
                        .join(format!("{slug}.html")),
                ),
                (None, _) => None,
            };
            match &dest {
                None => print!("{text}"),
                Some(path) => {
                    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                        fs::create_dir_all(dir)?;
                    }
                    fs::write(path, &text)
                        .with_context(|| format!("cannot write {}", path.display()))?;
                    println!(
                        "wrote {} ({} nodes, {} links)",
                        path.display(),
                        graph.nodes.len(),
                        graph.edges.len()
                    );
                }
            }
            if open {
                match (&dest, format) {
                    (Some(path), MapFormat::Html) => open_in_browser(path),
                    _ => eprintln!("note: --open needs an HTML map written to a file"),
                }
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

/// A file-name-safe version of a note id: `Projects/My Note` -> `projects-my-note`.
fn slug(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() { "note".into() } else { s }
}

fn open_in_browser(path: &Path) {
    let (cmd, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("cmd", &["/C", "start", ""])
    } else {
        ("xdg-open", &[])
    };
    let spawned = std::process::Command::new(cmd)
        .args(args)
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = spawned {
        eprintln!(
            "note: could not open a browser ({cmd}: {e}); open {} yourself",
            path.display()
        );
    }
}

fn print_outcome(o: &IndexOutcome) {
    for issue in &o.issues {
        eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
    }
    let r = &o.report;
    println!(
        "indexed {} notes: {} added, {} updated, {} unchanged, {} removed",
        o.notes, r.added, r.updated, r.unchanged, r.removed
    );
}

fn watch(root: &Path, relate: &Relate, debounce_ms: u64) -> Result<()> {
    let vault = Vault::open(root)?;
    // Start watching before the first index, so a save made while it runs
    // is not lost.
    let watcher = VaultWatcher::new(root)?;
    let debounce = Debounce {
        quiet: Duration::from_millis(debounce_ms),
        ..Debounce::default()
    };
    print_outcome(&index_vault(&vault, relate, LOCK_RETRIES)?);
    println!(
        "watching {} (debounce {debounce_ms} ms, Ctrl-C to stop)",
        root.display()
    );

    while let Some(batch) = watcher.next_batch(debounce, None)? {
        let started = Instant::now();
        // A failed sync is rolled back by Relate; report it and keep
        // watching, so one bad moment (or a long-held lock) is not fatal.
        let outcome = match index_vault(&vault, relate, LOCK_RETRIES) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("error: re-index failed, will retry on the next change: {e}");
                continue;
            }
        };
        for issue in &outcome.issues {
            eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
        }
        let r = &outcome.report;
        if r.added + r.updated + r.removed == 0 {
            continue; // saved without changing content, or a non-note path
        }
        let what = match batch.paths.len() {
            _ if batch.rescan => "rescan".to_owned(),
            1..=3 => batch
                .paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            n => format!("{n} paths"),
        };
        println!(
            "{what}: {} added, {} updated, {} removed ({} notes, {} ms)",
            r.added,
            r.updated,
            r.removed,
            outcome.notes,
            started.elapsed().as_millis()
        );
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
    fs::write(monk_dir.join(".gitignore"), "graph/\nviews/\n*.env\n")?;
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
