//! Research commands (docs/research.md): `monk import bib`, `monk cite`,
//! `monk map --cites`, `monk contradictions`, `monk provenance`,
//! `monk bridges` and `monk concepts`. The plans come from `monk_app::research`, the
//! same ones the app reviews; this file only prints them.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use monk_app::App;
use monk_app::research::model::bridges::Bridge;
use monk_app::research::model::discourse::{Contradiction, Step};
use monk_app::research::{ImportFrom, Plan};
use monk_core::MONK_DIR;
use monk_graph::Relate;
use monk_vault::Vault;
use monk_view::HtmlOptions;

use crate::cli::{CiteMode, MapFormat};
use crate::files::reindex;
use crate::os::open_in_browser;
use crate::print::print_hunks;
use crate::types::ReportFormat;

/// `monk import bib FILE [--into FOLDER] [--apply]`.
pub(crate) fn import_bib(
    root: &Path,
    relate: &Relate,
    file: &Path,
    into: Option<&str>,
    apply: bool,
) -> Result<()> {
    let app = App::open(root)?;
    // A file import never touches the network: the fetcher is for Zotero.
    let fetch = app.fetcher()?;
    let plan = app.plan_import_into(&ImportFrom::File(file.to_owned()), &fetch, into)?;
    finish(root, relate, &app, &plan, apply)
}

/// `monk cite ID [--apply]`: look the work up and plan its Source note.
pub(crate) fn cite(root: &Path, relate: &Relate, id: &str, apply: bool) -> Result<()> {
    let app = App::open(root)?;
    let fetch = app.fetcher()?;
    let plan = app.plan_lookup(id, &fetch)?;
    finish(root, relate, &app, &plan, apply)
}

/// Print `plan`; write it with `apply`.
fn finish(root: &Path, relate: &Relate, app: &App, plan: &Plan, apply: bool) -> Result<()> {
    show(plan);
    if plan.is_empty() {
        println!("nothing to change");
        return Ok(());
    }
    if !apply {
        println!("nothing written; run again with --apply to write it");
        return Ok(());
    }
    let done = app.apply_plan(plan)?;
    for (path, why) in &done.skipped {
        eprintln!("warning: {path} not written: {why}");
    }
    println!(
        "wrote {} of {} file(s)",
        done.written.len(),
        plan.files.len()
    );
    reindex(&Vault::open(root)?, relate);
    Ok(())
}

fn show(plan: &Plan) {
    println!("{}: {}", plan.title, plan.summary);
    for f in &plan.files {
        println!("{} {}", if f.new { "create" } else { "update" }, f.path);
        print_hunks(&f.hunks);
    }
    for n in &plan.notes {
        eprintln!("note: {n}");
    }
}

/// `monk map --cites [MODE]`: the citation graph, from the vault itself.
pub(crate) fn cite_map(
    root: &Path,
    mode: CiteMode,
    min_weight: usize,
    format: MapFormat,
    out: Option<PathBuf>,
    open: bool,
) -> Result<()> {
    let app = App::open(root)?;
    let graph = app.cite_map(mode.mode(), min_weight.max(1));
    let (title, slug) = match mode {
        CiteMode::Cites => ("Citations", "cites"),
        CiteMode::CoCitation => ("Co-citation", "co-citation"),
        CiteMode::Coupling => ("Bibliographic coupling", "coupling"),
    };
    let text = match format {
        MapFormat::Html => monk_view::html(
            &graph,
            &HtmlOptions {
                title: title.to_owned(),
                vault_root: root.canonicalize().ok().map(|p| p.display().to_string()),
                pages: None,
            },
        ),
        MapFormat::Mermaid => monk_view::mermaid(&graph, title),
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
            fs::write(path, &text).with_context(|| format!("cannot write {}", path.display()))?;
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
    Ok(())
}

/// `monk contradictions [--all]`.
pub(crate) fn contradictions(root: &Path, all: bool, format: ReportFormat) -> Result<()> {
    let app = App::open(root)?;
    let found = app.contradictions();
    let dismissed = found.dismissed.len();
    let mut list: Vec<(&Contradiction, bool)> = found.open.iter().map(|c| (c, false)).collect();
    if all {
        list.extend(found.dismissed.iter().map(|c| (c, true)));
    }
    if format == ReportFormat::Json {
        let rows: Vec<serde_json::Value> = list
            .iter()
            .map(|(c, gone)| {
                serde_json::json!({
                    "kind": c.kind.as_str(),
                    "target": c.target.path,
                    "why": c.why,
                    "severity": (c.severity * 100.0).round() / 100.0,
                    "for": c.weights.0,
                    "against": c.weights.1,
                    "notes": c.notes.iter().map(|n| &n.path).collect::<Vec<_>>(),
                    "key": c.key(),
                    "dismissed": gone,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    for (c, gone) in &list {
        println!(
            "{:.2}  {}{}: {}",
            c.severity,
            c.kind.label(),
            if *gone { " (dismissed)" } else { "" },
            c.target.title
        );
        println!("      {}", c.why);
        for n in &c.notes {
            println!("      - {}", n.path);
        }
    }
    match (list.is_empty(), dismissed, all) {
        (true, 0, _) => println!("no contradictions"),
        (_, n, false) if n > 0 => println!("{n} dismissed (show them with --all)"),
        _ => {}
    }
    Ok(())
}

/// `monk provenance NOTE`.
pub(crate) fn provenance(root: &Path, name: &str, format: ReportFormat) -> Result<()> {
    let app = App::open(root)?;
    let path = find_note(&app, name)?;
    let b = app
        .balance_of(&path)
        .with_context(|| format!("{path} is not in the vault"))?;
    let tree = app
        .provenance(&path)
        .with_context(|| format!("{path} is not in the vault"))?;
    if format == ReportFormat::Json {
        let out = serde_json::json!({
            "note": path,
            "for": b.for_weight(),
            "against": b.against_weight(),
            "flags": b.flags.iter().map(|f| f.label()).collect::<Vec<_>>(),
            "provenance": step_json(&tree),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    let what = b.note.note_type.as_deref().unwrap_or("note");
    println!("{} ({what})", b.note.title);
    println!(
        "  for {}, against {}, net {:+}{}",
        b.for_weight(),
        b.against_weight(),
        b.net(),
        if b.flags.is_empty() {
            String::new()
        } else {
            let f: Vec<&str> = b.flags.iter().map(|f| f.label()).collect();
            format!("  [{}]", f.join(", "))
        }
    );
    print_step(&tree, 0);
    if tree.children.is_empty() {
        println!("  nothing supports, opposes or sources it yet");
    }
    Ok(())
}

fn print_step(step: &Step, depth: usize) {
    if depth > 0 {
        let kind = step.note.note_type.as_deref().unwrap_or("note");
        println!(
            "{}{} {} ({kind}){}",
            "  ".repeat(depth),
            step.how,
            step.note.title,
            if step.repeat { ", above" } else { "" }
        );
    }
    for c in &step.children {
        print_step(c, depth + 1);
    }
}

fn step_json(step: &Step) -> serde_json::Value {
    serde_json::json!({
        "path": step.note.path,
        "type": step.note.note_type,
        "how": step.how,
        "repeat": step.repeat,
        "children": step.children.iter().map(step_json).collect::<Vec<_>>(),
    })
}

/// The vault path of the note `name` names: a path, a file name or a
/// title, case ignored.
fn find_note(app: &App, name: &str) -> Result<String> {
    let want = name.trim().trim_end_matches(".md").to_lowercase();
    let hit = app.with_corpus(|c| {
        c.notes
            .iter()
            .find(|n| {
                let path = n.path.trim_end_matches(".md").to_lowercase();
                let stem = path.rsplit('/').next().unwrap_or(&path).to_owned();
                path == want || stem == want || n.title.to_lowercase() == want
            })
            .map(|n| n.path.clone())
    });
    hit.with_context(|| format!("no note named {name:?}"))
}

/// `monk bridges [--min X] [--link N [--apply]] [--dismiss N]`.
pub(crate) fn bridges(
    root: &Path,
    relate: &Relate,
    min: f32,
    link: Option<usize>,
    apply: bool,
    dismiss: Option<usize>,
    format: ReportFormat,
) -> Result<()> {
    let app = App::open(root)?;
    let view = app.bridges(min.clamp(0.0, 1.0), false)?;
    let all: Vec<&Bridge> = view.matches.iter().chain(view.suggestions.iter()).collect();
    let pick = |n: usize| -> Result<&Bridge> {
        all.get(n.wrapping_sub(1))
            .copied()
            .with_context(|| format!("there is no suggestion {n} (1 to {})", all.len()))
    };
    if let Some(n) = dismiss {
        let b = pick(n)?;
        app.dismiss_bridge(&b.key, true)?;
        println!("dismissed {} <-> {}", b.a.title, b.b.title);
        return Ok(());
    }
    if let Some(n) = link {
        let b = pick(n)?;
        let plan = app.plan_bridge(&b.a.path, &b.b.path, monk_app::bridges::Accept::SameAs)?;
        return finish(root, relate, &app, &plan, apply);
    }
    if format == ReportFormat::Json {
        let rows: Vec<serde_json::Value> = all
            .iter()
            .enumerate()
            .map(|(i, b)| {
                serde_json::json!({
                    "n": i + 1,
                    "a": b.a.path,
                    "b": b.b.path,
                    "clusters": [b.clusters.0, b.clusters.1],
                    "similarity": (b.similarity * 100.0).round() / 100.0,
                    "hops": b.hops,
                    "shared_id": b.shared_id,
                    "why": b.why.as_ref().map(|(x, y)| [x, y]),
                    "key": b.key,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    println!(
        "compared {} concepts, claims and hypotheses with {}",
        view.compared, view.model
    );
    for (i, b) in all.iter().enumerate() {
        let distance = match (&b.shared_id, b.hops) {
            (Some(id), _) => format!("both {id}"),
            (None, Some(h)) => format!("{h} links apart"),
            (None, None) => "not linked".to_owned(),
        };
        println!(
            "{:>3}. {} ({}) <-> {} ({})  {:.2}, {distance}",
            i + 1,
            b.a.title,
            b.clusters.0,
            b.b.title,
            b.clusters.1,
            b.similarity
        );
        if let Some((x, y)) = &b.why {
            println!("       \"{x}\"\n       \"{y}\"");
        }
    }
    if all.is_empty() {
        println!("nothing to bridge at similarity {min:.2}; try a lower --min");
    } else {
        println!("link one with --link N (then --apply), or --dismiss N");
    }
    Ok(())
}

/// `monk concepts`.
pub(crate) fn concepts(root: &Path) -> Result<()> {
    let app = App::open(root)?;
    for c in app.concepts() {
        let mut ids = Vec::new();
        if let Some(w) = &c.wikidata {
            ids.push(format!("wikidata {w}"));
        }
        if let Some(m) = &c.mesh {
            ids.push(format!("mesh {m}"));
        }
        let fields = if c.fields.is_empty() {
            format!("({})", c.cluster)
        } else {
            c.fields.join(", ")
        };
        println!(
            "{}  [{}]  {}{}",
            c.note.title,
            fields,
            if ids.is_empty() {
                "no ids".to_owned()
            } else {
                ids.join(", ")
            },
            if c.same_as.is_empty() {
                String::new()
            } else {
                let s: Vec<&str> = c.same_as.iter().map(|n| n.title.as_str()).collect();
                format!("  same as {}", s.join(", "))
            }
        );
    }
    Ok(())
}

/// `monk concepts lookup NOTE [--pick N [--apply]]`.
pub(crate) fn concept_lookup(
    root: &Path,
    relate: &Relate,
    name: &str,
    pick: Option<usize>,
    apply: bool,
) -> Result<()> {
    let app = App::open(root)?;
    let path = find_note(&app, name)?;
    let fetch = app.fetcher()?;
    let found = app.lookup_concept(&path, &fetch)?;
    if let Some(n) = pick {
        let c = found
            .get(n.wrapping_sub(1))
            .with_context(|| format!("there is no candidate {n} (1 to {})", found.len()))?;
        let plan = app.plan_concept_ids(&path, c)?;
        return finish(root, relate, &app, &plan, apply);
    }
    for (i, c) in found.iter().enumerate() {
        let ids: Vec<String> = [
            c.wikidata.as_ref().map(|w| format!("wikidata {w}")),
            c.mesh.as_ref().map(|m| format!("mesh {m}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        println!(
            "{:>3}. {}{}  [{}]",
            i + 1,
            c.label,
            c.description
                .as_ref()
                .map(|d| format!(": {d}"))
                .unwrap_or_default(),
            ids.join(", ")
        );
    }
    if found.is_empty() {
        println!("nothing found");
    } else {
        println!("set the ids with --pick N (then --apply)");
    }
    Ok(())
}
