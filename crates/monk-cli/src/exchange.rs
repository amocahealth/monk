//! `monk canvas`, `monk import` and `monk export --bundle/--json`: Monk's
//! boundary with other formats and apps.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use monk_core::MONK_DIR;
use monk_vault::Vault;
use monk_vault::canvas::{self, Points};

use super::{open_in_browser, slug};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum CanvasFormat {
    Text,
    Html,
    Json,
}

pub(crate) fn canvas(
    root: &Path,
    file: &str,
    format: CanvasFormat,
    out: Option<PathBuf>,
    open: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let rel = file.trim_start_matches("./");
    let path = if rel.to_ascii_lowercase().ends_with(".canvas") {
        rel.to_owned()
    } else {
        format!("{rel}.canvas")
    };
    let Some(path) = scan.files.iter().find(|f| {
        f.eq_ignore_ascii_case(&path)
            || f.rsplit('/')
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case(&path))
    }) else {
        bail!("no canvas {path} in the vault");
    };
    let text = fs::read_to_string(root.join(path))?;
    let parsed =
        canvas::Canvas::parse(&text).with_context(|| format!("{path} is not a JSON Canvas"))?;
    let files = monk_vault::FileIndex::new(scan.files.iter().cloned());
    let ix = canvas::index(path, parsed, &scan.notes, &files);
    let page = match format {
        CanvasFormat::Text => {
            print_canvas(&ix);
            return Ok(());
        }
        CanvasFormat::Json => serde_json::to_string_pretty(&ix)?,
        CanvasFormat::Html => monk_view::canvas_html(&ix, &scan.notes),
    };
    let dest = match out {
        Some(p) if p.as_os_str() == "-" => None,
        Some(p) => Some(p),
        None if format == CanvasFormat::Html => Some(
            root.join(MONK_DIR)
                .join("views")
                .join(format!("canvas-{}.html", slug(&ix.name))),
        ),
        None => None,
    };
    match &dest {
        None => println!("{page}"),
        Some(p) => {
            if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            fs::write(p, &page).with_context(|| format!("cannot write {}", p.display()))?;
            println!("wrote {}", p.display());
        }
    }
    if open {
        match (&dest, format) {
            (Some(p), CanvasFormat::Html) => open_in_browser(p),
            _ => eprintln!("note: --open needs an HTML page written to a file"),
        }
    }
    Ok(())
}

fn print_canvas(ix: &canvas::CanvasIndex) {
    let show = |p: &Points| match p {
        Points::Note(id) => id.clone(),
        Points::File(f) => f.clone(),
        Points::Missing(m) => format!("{m}  (missing)"),
    };
    println!("{}", ix.path);
    for n in &ix.canvas.nodes {
        let what = match n.kind.as_str() {
            "file" => ix
                .files
                .iter()
                .find(|(id, _)| *id == n.id)
                .map_or_else(String::new, |(_, p)| show(p)),
            "text" => n
                .text
                .as_deref()
                .unwrap_or_default()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect(),
            "link" => n.url.clone().unwrap_or_default(),
            "group" => n.label.clone().unwrap_or_default(),
            _ => String::new(),
        };
        println!("  {:<6} {:<8} {what}", n.kind, n.id);
    }
    for (_, p) in ix.links.iter() {
        println!("  link   -> {}", show(p));
    }
    for e in &ix.canvas.edges {
        let label = e
            .label
            .as_deref()
            .map(|l| format!("  ({l})"))
            .unwrap_or_default();
        println!("  edge   {} -> {}{label}", e.from_node, e.to_node);
    }
    println!(
        "{} node(s), {} edge(s)",
        ix.canvas.nodes.len(),
        ix.canvas.edges.len()
    );
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ImportFrom {
    Notion,
    Logseq,
    Anytype,
    /// A BibTeX, BibLaTeX or CSL-JSON bibliography.
    Bib,
    /// The vault's own ```dataview blocks, rewritten as ```base blocks.
    Dataview,
}

/// `monk import dataview`: show each block's rewrite; write with `--apply`.
pub(crate) fn import_dataview(
    root: &Path,
    relate: &monk_graph::Relate,
    folder: Option<&str>,
    keep: bool,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let plan = vault.plan_dataview(&notes, folder, keep)?;
    for s in &plan.skipped {
        println!("  - {}:{}: left as it is: {}", s.path, s.line, s.reason);
    }
    if plan.patches.is_empty() {
        println!(
            "no ```dataview block to convert ({} left as they are)",
            plan.skipped.len()
        );
        return Ok(());
    }
    let lines = crate::print::print_patches(&plan.patches);
    println!(
        "{} block(s) in {} note(s) become ```base blocks ({lines}); {} left as they are",
        plan.converted,
        plan.patches.len(),
        plan.skipped.len()
    );
    if !apply {
        println!("nothing written; run again with --apply to write them");
        return Ok(());
    }
    let mut written = 0;
    for patch in &plan.patches {
        match vault.apply_patch(patch)? {
            monk_vault::Applied::Written => written += 1,
            monk_vault::Applied::Skipped(why) => {
                eprintln!("warning: skipped {}: {why}", patch.path)
            }
        }
    }
    println!(
        "rewrote {written} of {} note(s); the old versions are in history",
        plan.patches.len()
    );
    crate::files::reindex(&vault, relate);
    Ok(())
}

pub(crate) fn import(
    root: &Path,
    relate: &monk_graph::Relate,
    from: ImportFrom,
    src: &Path,
    into: Option<&str>,
    apply: bool,
) -> Result<()> {
    use monk_vault::import::{Source, plan};
    let source = match from {
        ImportFrom::Notion => Source::Notion,
        ImportFrom::Logseq => Source::Logseq,
        ImportFrom::Anytype => Source::AnyType,
        ImportFrom::Bib => return super::research::import_bib(root, relate, src, into, apply),
        ImportFrom::Dataview => {
            return import_dataview(root, relate, src.to_str(), false, apply);
        }
    };
    let into = into.unwrap_or(source.default_folder());
    let vault = Vault::open(root)?;
    let plan = plan(&vault, source, src, into)?;
    for op in &plan.ops {
        if let monk_vault::FileOp::Put { path, content, .. } = op {
            println!("  + {path}  ({} bytes)", content.len());
        }
    }
    for (path, why) in &plan.skipped {
        println!("  - {path}: {why}");
    }
    for w in &plan.warnings {
        eprintln!("warning: {w}");
    }
    println!(
        "{} note(s), {} file(s), {} type(s); {} skipped",
        plan.notes,
        plan.files,
        plan.types.len(),
        plan.skipped.len()
    );
    if !apply {
        println!("nothing written; run again with --apply to create them");
        return Ok(());
    }
    let mut written = 0;
    for op in &plan.ops {
        match vault.apply_op(op)? {
            monk_vault::Applied::Written => written += 1,
            monk_vault::Applied::Skipped(why) => eprintln!("warning: {why}"),
        }
    }
    println!("created {written} of {} file(s)", plan.ops.len());
    super::reindex(&vault, relate);
    Ok(())
}

/// `monk export --bundle DIR` / `--json FILE`.
pub(crate) fn export_all(
    root: &Path,
    bundle: Option<&Path>,
    json: Option<&Path>,
    folder: Option<&str>,
    tag: Option<&str>,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let chosen = monk_publish::bundle::select(&notes, folder, tag);
    if chosen.is_empty() {
        bail!("no notes match");
    }
    if let Some(dest) = bundle {
        let r = monk_publish::bundle::bundle(&vault, &notes, &chosen, dest)?;
        for (note, link) in &r.outside {
            println!("  outside the bundle: {note} -> {link}");
        }
        for (note, link) in &r.broken {
            eprintln!("warning: broken in the bundle: {note} -> {link}");
        }
        println!(
            "wrote {}: {} note(s), {} attachment(s); {} link(s) leave the bundle, {} broken",
            dest.display(),
            r.notes,
            r.files,
            r.outside.len(),
            r.broken.len()
        );
        if !r.broken.is_empty() {
            bail!("some links no longer resolve in the bundle");
        }
    }
    if let Some(out) = json {
        let text = serde_json::to_string_pretty(&monk_publish::bundle::json(&notes, &chosen))?;
        if out.as_os_str() == "-" {
            println!("{text}");
        } else {
            if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            fs::write(out, text).with_context(|| format!("cannot write {}", out.display()))?;
            println!("wrote {} ({} notes)", out.display(), chosen.len());
        }
    }
    Ok(())
}
