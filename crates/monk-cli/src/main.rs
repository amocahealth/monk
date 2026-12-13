//! `monk`: the command-line front door to a Monk vault.

// Doc comments on the subcommands are clap's `--help` text, written for
// people at a terminal: `[memory]` there is a config section, not a link.
#![allow(rustdoc::broken_intra_doc_links)]

mod agent;
mod cli;
mod compose;
mod days;
mod exchange;
mod files;
mod github;
mod memory;
mod mission;
mod os;
mod pack;
mod print;
mod report;
mod research;
mod semantic;
mod setup;
mod share;
mod types;
mod watch;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use clap::Parser;
use monk_core::{Config, MONK_DIR};
use monk_graph::map::{self, MapFilter, MapOptions};
use monk_graph::{Relate, index_vault, index_vault_full, queries};
use monk_vault::Vault;
use monk_view::HtmlOptions;
use share::{conflicts_list, conflicts_resolve, export, git_cmd, publish};

use cli::{
    Cmd, ConflictsCmd, GitCmd, KeepSide, MapFormat, MemoryCmd, ModelCmd, TrashCmd, TypesCmd,
};
use files::{
    fix_links, history_list, move_note, named_note, old_name_hint, prune_history, reindex,
    restore_file, restore_version, trash_file, trash_list,
};
use os::{launch_app, open_in_browser};
use print::{print_base, print_hunks, print_outcome, print_patches, slug, when};
use setup::{doctor, init, open_vault};
use watch::watch;

/// `monk --version`: the version, then who makes Monk.
static LONG_VERSION: LazyLock<String> = LazyLock::new(|| {
    use monk_core::brand::{BYLINE, COPYRIGHT, VERSION};
    format!("{VERSION}\n{BYLINE}\n{COPYRIGHT}")
});

/// How often an index retries when another process holds the graph store.
const LOCK_RETRIES: u32 = 3;

#[derive(Parser)]
#[command(
    name = "monk",
    version,
    long_version = LONG_VERSION.as_str(),
    author = monk_core::brand::COMPANY,
    about = "A local-first, AI-assisted second brain",
    after_help = monk_core::brand::COPYRIGHT,
)]
struct Cli {
    /// Vault root. Defaults to the nearest ancestor of the current directory
    /// that holds a `.monk/` folder.
    #[arg(long, global = true, env = "MONK_VAULT")]
    vault: Option<PathBuf>,

    #[command(subcommand)]
    command: Cmd,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Init { path, preset } => init(&path, preset.as_deref()),
        Cmd::Doctor => doctor(cli.vault),
        Cmd::Types {
            action: Some(TypesCmd::Packs),
            ..
        } => {
            types::packs();
            Ok(())
        }
        Cmd::Model { action } => {
            let vault = open_vault(cli.vault).ok();
            let cfg = vault.as_ref().map(|v| v.1.clone()).unwrap_or_default();
            let root = vault.as_ref().map(|v| v.0.as_path());
            match action {
                ModelCmd::Fetch => semantic::model_fetch(root, &cfg),
                ModelCmd::Status => {
                    let relate =
                        root.map(|r| Relate::new(&cfg.graph.relate_bin, cfg.graph_path(r)));
                    semantic::model_status(root, &cfg, relate.as_ref());
                    Ok(())
                }
            }
        }
        Cmd::Github { folder, action } => github::run(cli.vault, folder, action),
        Cmd::Pack { action } => {
            // A vault's `[graph] relate_bin` when there is one; packs
            // themselves need no vault.
            let cfg = open_vault(cli.vault).map(|v| v.1).unwrap_or_default();
            pack::run(&cfg.graph.relate_bin, action)
        }
        cmd => {
            let (root, cfg) = open_vault(cli.vault)?;
            let relate = Relate::new(&cfg.graph.relate_bin, cfg.graph_path(&root));
            run(cmd, &root, &relate)
        }
    }
}

fn run(cmd: Cmd, root: &Path, relate: &Relate) -> Result<()> {
    match cmd {
        Cmd::Index { full } => {
            let vault = Vault::open(root)?;
            let outcome = if full {
                index_vault_full(&vault, relate, LOCK_RETRIES)?
            } else {
                index_vault(&vault, relate, LOCK_RETRIES)?
            };
            print_outcome(&outcome);
            prune_history(&vault, root);
            if let Some(r) =
                semantic::sync_quietly(root, &Config::load(root)?, relate, &outcome.notes)
            {
                semantic::print_report(&r);
            }
            let r = &outcome.report;
            println!(
                "{} links ({} to missing notes), {} tag uses",
                r.links + r.missing_links,
                r.missing_links,
                r.tags
            );
            old_name_hint(&vault, relate, &outcome.notes)?;
        }
        Cmd::FixLinks { apply } => fix_links(root, relate, apply)?,
        Cmd::Mv { note, to, apply } => move_note(root, relate, &note, &to, apply)?,
        Cmd::Rm { path, apply } => trash_file(root, relate, &path, apply)?,
        Cmd::History { note } => history_list(root, &note)?,
        Cmd::Restore {
            note,
            version,
            apply,
        } => restore_version(root, relate, &note, &version, apply)?,
        Cmd::Trash { action } => match action {
            TrashCmd::List => trash_list(root)?,
            TrashCmd::Restore { path, to, apply } => {
                restore_file(root, relate, &path, to.as_deref(), apply)?;
            }
        },
        Cmd::Capture { text } => {
            let text = if text.is_empty() {
                let mut buf = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)?;
                buf
            } else {
                text.join(" ")
            };
            let out = monk_app::App::open(root)?.capture(&text)?;
            let verb = if out.created { "created" } else { "added to" };
            println!("{verb} {}", out.path);
        }
        Cmd::Types { action, format } => match action {
            None => types::types(root, format)?,
            Some(TypesCmd::Packs) => unreachable!("handled in main"),
            Some(TypesCmd::Add { pack, apply }) => types::add_pack(root, relate, &pack, apply)?,
        },
        Cmd::New {
            words,
            zettel,
            vars,
            apply,
        } => types::new_note(root, relate, &words, zettel, &vars, apply)?,
        Cmd::Check { format } => types::check(root, format)?,
        Cmd::Today => days::periodic(root, monk_app::Period::Day, None)?,
        Cmd::Daily { date } => days::periodic(root, monk_app::Period::Day, date.as_deref())?,
        Cmd::Week { date } => days::periodic(root, monk_app::Period::Week, date.as_deref())?,
        Cmd::Month { date } => days::periodic(root, monk_app::Period::Month, date.as_deref())?,
        Cmd::Day { date, format } => days::day(root, date.as_deref(), format)?,
        Cmd::Tasks { query, format } => days::tasks(root, &query.join(" "), format)?,
        Cmd::Done { task, apply } => days::done(root, relate, &task.join(" "), apply)?,
        Cmd::Base {
            file,
            view,
            block,
            format,
        } => {
            let app = monk_app::App::open(root)?;
            let is_note = file.to_ascii_lowercase().ends_with(".md");
            let r = match (is_note, block) {
                (false, Some(_)) => {
                    bail!("--block is for a note's ```base blocks, not a .base file")
                }
                (false, None) => app.base(&file, view.as_deref())?,
                (true, Some(0)) => bail!("blocks count from 1"),
                (true, n) => app.base_block(&file, n.unwrap_or(1) - 1, view.as_deref())?,
            };
            print_base(&r, format)?;
        }
        Cmd::Chart {
            note,
            block,
            format,
            out,
            dark,
        } => {
            if block == Some(0) {
                bail!("blocks count from 1");
            }
            let app = monk_app::App::open(root)?;
            let chart = app.chart_in_note(&note, block.unwrap_or(1) - 1, Some(dark))?;
            print::print_chart(&chart, format, out.as_deref())?;
        }
        Cmd::Attachments { orphans, format } => compose::attachments(root, orphans, format)?,
        Cmd::Mentions { note, link, apply } => {
            compose::mentions(root, relate, &note, link.as_deref(), apply)?;
        }
        Cmd::Merge { into, from, apply } => compose::merge(root, relate, &into, &from, apply)?,
        Cmd::Extract {
            note,
            heading,
            title,
            apply,
        } => compose::extract(root, relate, &note, &heading, title.as_deref(), apply)?,
        Cmd::Canvas {
            file,
            format,
            out,
            open,
        } => exchange::canvas(root, &file, format, out, open)?,
        Cmd::Outline { note, format } => compose::outline(root, &note, format)?,
        Cmd::Random { open } => compose::random(root, open)?,
        Cmd::App => launch_app(root)?,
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
            if !l.by_property.is_empty() {
                println!("  by property:");
                for p in &l.by_property {
                    let at = p.order.map(|o| format!("{}. ", o + 1)).unwrap_or_default();
                    let missing = if p.exists { "" } else { "  (missing)" };
                    println!("    {}: {at}{}{missing}", p.via, p.target);
                }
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
            only_tags,
            folders,
            query,
            format,
            out,
            open,
            cites,
            min_weight,
        } => {
            if let Some(mode) = cites {
                return research::cite_map(root, mode, min_weight, format, out, open);
            }
            let ro = relate.clone().read_only();
            let config = Config::load(root)?;
            let query = match query {
                None => None,
                Some(name) => Some(config.queries.get(&name).cloned().with_context(|| {
                    let names: Vec<&str> = config.queries.keys().map(String::as_str).collect();
                    format!(
                        "no saved query {name:?} in [queries]; saved: {}",
                        if names.is_empty() {
                            "none".into()
                        } else {
                            names.join(", ")
                        }
                    )
                })?),
            };
            let filter = MapFilter {
                tags: only_tags,
                folders,
                query,
            };
            let opts = MapOptions {
                depth,
                limit,
                tags,
                scope: map::scope(&ro, &filter)?,
            };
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
                        pages: None,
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
        Cmd::Search {
            query,
            limit,
            format,
            semantic: true,
        } => semantic::search(root, relate, &query.join(" "), limit, format)?,
        Cmd::Search {
            query,
            limit,
            format,
            semantic: false,
        } => compose::search(root, &query.join(" "), limit, format)?,
        Cmd::SuggestLinks {
            min_score,
            per_note,
            limit,
            pick,
            dismiss,
            apply,
        } => semantic::suggest_links(
            root,
            relate,
            semantic::SuggestArgs {
                min_score,
                per_note,
                limit,
                pick,
                dismiss,
                apply,
            },
        )?,
        Cmd::Stats => println!(
            "{}",
            serde_json::to_string_pretty(&queries::stats(relate)?)?
        ),
        Cmd::Query {
            cypher,
            write,
            apply,
            params,
        } => {
            let params = files::query_params(&params)?;
            if write {
                files::query_write(root, relate, &cypher, &params, apply)?;
            } else {
                for row in relate.clone().read_only().query(&cypher, &params)? {
                    println!("{}", serde_json::to_string(&row)?);
                }
            }
        }
        Cmd::Git { action } => git_cmd(root, relate, action)?,
        Cmd::Conflicts { action } => match action {
            None => conflicts_list(root)?,
            Some(ConflictsCmd::Resolve { copy, keep, apply }) => {
                conflicts_resolve(root, relate, &copy, keep, apply)?;
            }
        },
        Cmd::Publish { out, all, open } => publish(root, out, all, open)?,
        Cmd::Export {
            note,
            out,
            pdf,
            open,
            infographic,
            bundle,
            json,
            folder,
            tag,
        } => match note {
            Some(note) => export(root, relate, &note, out, pdf, open, infographic)?,
            None => exchange::export_all(
                root,
                bundle.as_deref(),
                json.as_deref(),
                folder.as_deref(),
                tag.as_deref(),
            )?,
        },
        Cmd::Import {
            from,
            path,
            keep_original,
            into,
            apply,
        } => match from {
            exchange::ImportFrom::Dataview => {
                let folder = path.as_deref().map(|p| p.to_string_lossy().into_owned());
                exchange::import_dataview(root, relate, folder.as_deref(), keep_original, apply)?
            }
            from => {
                let path = path.context("name the export to import (a folder or a file)")?;
                exchange::import(root, relate, from, &path, into.as_deref(), apply)?
            }
        },
        Cmd::Cite { id, apply } => research::cite(root, relate, &id, apply)?,
        Cmd::Contradictions { all, format } => research::contradictions(root, all, format)?,
        Cmd::Provenance { note, format } => research::provenance(root, &note, format)?,
        Cmd::Bridges {
            min,
            link,
            apply,
            dismiss,
            format,
        } => research::bridges(root, relate, min, link, apply, dismiss, format)?,
        Cmd::Concepts { cmd } => match cmd.unwrap_or(cli::ConceptsCmd::List) {
            cli::ConceptsCmd::List => research::concepts(root)?,
            cli::ConceptsCmd::Lookup { note, pick, apply } => {
                research::concept_lookup(root, relate, &note, pick, apply)?
            }
        },
        Cmd::Promote {
            with_body,
            suggest: true,
            limit,
            pick,
            dismiss,
            apply,
            ..
        } => memory::suggest_cmd(root, relate, limit, &pick, &dismiss, with_body, apply)?,
        Cmd::Promote {
            scope,
            tags,
            folders,
            ids,
            queries,
            with_body,
            apply,
            ..
        } => memory::promote_cmd(
            root,
            relate,
            memory::ScopeArgs {
                scope,
                tags,
                folders,
                ids,
                queries,
                with_body,
            },
            apply,
        )?,
        Cmd::Recall {
            cypher,
            params,
            limit,
            neo4j,
        } => memory::recall_cmd(root, &cypher, &params, limit, neo4j)?,
        Cmd::Memory { action } => match action {
            MemoryCmd::Status => memory::status_cmd(root)?,
            MemoryCmd::Path => memory::path_cmd(root)?,
            MemoryCmd::Backup { apply } => memory::backup_cmd(root, apply)?,
            MemoryCmd::Restore {
                apply,
                from_snapshot,
                ..
            } => memory::restore_cmd(root, from_snapshot.as_deref(), apply)?,
            MemoryCmd::Snapshot => memory::snapshot_cmd(root)?,
            MemoryCmd::Login { uri, user } => memory::login_cmd(root, uri, user)?,
        },
        Cmd::Ask { question, thinking } => {
            let question = question.join(" ");
            anyhow::ensure!(
                !question.trim().is_empty(),
                "ask a question: monk ask \"…\""
            );
            agent::ask(root, relate, &question, thinking)?;
        }
        Cmd::Report { action } => report::run(root, relate, action)?,
        Cmd::Chat { thinking } => agent::chat(root, relate, thinking)?,
        Cmd::Mcp => agent::mcp(root, relate)?,
        Cmd::Eval { set, only } => agent::eval(root, relate, set.as_deref(), only.as_deref())?,
        Cmd::Proposals { action } => agent::proposals(root, relate, action.is_some())?,
        Cmd::Mission { action } => mission::run(root, relate, action)?,
        Cmd::Init { .. }
        | Cmd::Doctor
        | Cmd::Model { .. }
        | Cmd::Pack { .. }
        | Cmd::Github { .. } => {
            unreachable!("handled in main")
        }
    }
    Ok(())
}
