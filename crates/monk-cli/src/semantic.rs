//! `monk model`, `monk search --semantic` and `monk suggest-links`
//! (docs/adr/0012), and the chunk sync that `monk index` runs.

use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use monk_core::{Config, Note};
use monk_embed::{EmbedError, Embedder, MODEL};
use monk_graph::semantic::{self, ChunkReport};
use monk_graph::{Relate, index_vault};
use monk_vault::{Applied, Patch, Resolver, Target, Vault};

use crate::LOCK_RETRIES;
use crate::types::ReportFormat;

/// The configured embedder, or why there is none.
pub(crate) fn open(root: &Path, cfg: &Config) -> Result<Box<dyn Embedder>, EmbedError> {
    monk_embed::open(&cfg.embed, root)
}

/// Embed what changed in `notes`. Skipped quietly when semantic search is
/// off or the model is not downloaded; other problems are warnings, so an
/// index never fails because of embeddings.
pub(crate) fn sync_quietly(
    root: &Path,
    cfg: &Config,
    relate: &Relate,
    notes: &[Note],
) -> Option<ChunkReport> {
    let embedder = match open(root, cfg) {
        Ok(e) => e,
        Err(EmbedError::Off | EmbedError::NotFetched(_)) => return None,
        Err(e) => {
            eprintln!("warning: semantic search: {e}");
            return None;
        }
    };
    match sync(root, cfg, relate, notes, embedder.as_ref()) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("warning: embedding notes failed: {e:#}");
            None
        }
    }
}

pub(crate) fn sync(
    root: &Path,
    cfg: &Config,
    relate: &Relate,
    notes: &[Note],
    embedder: &dyn Embedder,
) -> Result<ChunkReport> {
    // Templates are scaffolding, not content: never a match or a suggestion.
    let templates = format!(
        "{}/",
        cfg.app.templates.to_string_lossy().trim_end_matches('/')
    );
    let notes: Vec<Note> = notes
        .iter()
        .filter(|n| templates == "/" || !n.path.starts_with(&templates))
        .cloned()
        .collect();
    let mut attempt = 0;
    loop {
        let lock = monk_graph::sync_lock(root);
        match semantic::sync_chunks(relate, &notes, embedder, cfg.embed.chunk_chars) {
            Ok(r) => return Ok(r),
            Err(e) if e.is_retryable() && attempt < LOCK_RETRIES => {
                drop(lock);
                attempt += 1;
                thread::sleep(Duration::from_millis(250 * u64::from(attempt)));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

pub(crate) fn print_report(r: &ChunkReport) {
    if r.rebuilt || r.embedded + r.removed > 0 {
        println!(
            "embeddings: {} chunk(s) embedded, {} kept, {} removed{}",
            r.embedded,
            r.kept,
            r.removed,
            if r.rebuilt { " (new model)" } else { "" }
        );
    }
}

/// Index, embed, and hand back the embedder: what every semantic command
/// starts with, so it never reads a stale graph.
fn ready(root: &Path, relate: &Relate) -> Result<(Config, Box<dyn Embedder>)> {
    let cfg = Config::load(root)?;
    let embedder = open(root, &cfg)?;
    let vault = Vault::open(root)?;
    let outcome = index_vault(&vault, relate, LOCK_RETRIES)?;
    sync(root, &cfg, relate, &outcome.notes, embedder.as_ref())?;
    Ok((cfg, embedder))
}

pub(crate) fn search(
    root: &Path,
    relate: &Relate,
    query: &str,
    limit: usize,
    format: ReportFormat,
) -> Result<()> {
    let (_, embedder) = ready(root, relate)?;
    let hits = semantic::search(&relate.clone().read_only(), embedder.as_ref(), query, limit)?;
    if format == ReportFormat::Json {
        let rows: Vec<_> = hits
            .iter()
            .map(|h| {
                serde_json::json!({
                    "id": h.id, "path": h.path, "title": h.title, "heading": h.heading,
                    "line": h.line, "score": h.score, "text": h.text,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    for h in &hits {
        let at = match h.heading.as_str() {
            "" => String::new(),
            s if s == h.title => String::new(),
            s => format!(" › {s}"),
        };
        println!("{:.2}  {}  {}{at}", h.score, h.path, h.title);
        let snippet: String = h
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(160)
            .collect();
        println!("      {snippet}");
    }
    if hits.is_empty() {
        println!("no notes match");
    }
    Ok(())
}

pub(crate) fn model_fetch(root: Option<&Path>, cfg: &Config) -> Result<()> {
    if cfg.embed.model != MODEL.name {
        bail!(
            "[embed] model is {:?}; set it to {:?} to use the local model",
            cfg.embed.model,
            MODEL.name
        );
    }
    let dir = monk_embed::model_dir(&cfg.embed, root.unwrap_or(Path::new(".")));
    {
        println!(
            "fetching {} (revision {}) into {}",
            MODEL.name,
            &MODEL.revision[..12],
            dir.display()
        );
        let n = monk_embed::fetch(&dir, &mut |name, size| {
            println!("  {name} ({:.1} MB)", size as f64 / 1e6);
        })?;
        match n {
            0 => println!("already there and intact"),
            n => println!("{n} file(s) downloaded and checked"),
        }
        monk_embed::open(&cfg.embed, root.unwrap_or(Path::new(".")))
            .context("the files were downloaded but the model does not load")?;
        println!("ok: run `monk index` to embed your notes");
        Ok(())
    }
}

pub(crate) fn model_status(root: Option<&Path>, cfg: &Config, relate: Option<&Relate>) {
    let (_, line) = doctor_line(root.unwrap_or(Path::new(".")), cfg);
    println!("model: {line}");
    if let Some(r) = relate {
        match semantic::embedded_with(r) {
            Ok(Some((m, d))) => println!("graph: chunks embedded with {m} ({d} dimensions)"),
            Ok(None) => println!("graph: no chunks yet"),
            Err(e) => println!("graph: {e}"),
        }
    }
}

/// `(ok, detail)` for `monk doctor`.
pub(crate) fn doctor_line(root: &Path, cfg: &Config) -> (bool, String) {
    match monk_embed::open(&cfg.embed, root) {
        Ok(e) => (true, format!("{} ({} dimensions)", e.name(), e.dim())),
        Err(EmbedError::Off) => (true, "off".into()),
        Err(e) => (false, e.to_string()),
    }
}

pub(crate) struct SuggestArgs {
    pub min_score: Option<f64>,
    pub per_note: usize,
    pub limit: usize,
    pub pick: Vec<usize>,
    pub dismiss: Vec<usize>,
    pub apply: bool,
}

pub(crate) fn suggest_links(root: &Path, relate: &Relate, a: SuggestArgs) -> Result<()> {
    if !a.pick.is_empty() || !a.dismiss.is_empty() {
        return settle(root, relate, &a);
    }
    let (cfg, _) = ready(root, relate)?;
    let min = a.min_score.unwrap_or(cfg.embed.suggest_min_score);
    let n = semantic::suggest_links(relate, min, a.per_note)?;
    let list = semantic::suggestions(relate)?;
    for (i, s) in list.iter().take(a.limit).enumerate() {
        println!(
            "{:>3}. {:.2}  {} → {}",
            i + 1,
            s.score,
            s.from_title,
            s.to_title
        );
    }
    match n {
        0 => println!("no suggestions at score ≥ {min}"),
        n => {
            if n > a.limit {
                println!("{} of {n} shown; -l {n} shows all", a.limit);
            }
            println!(
                "review: monk suggest-links --pick 1,3 (add the links)  --dismiss 2 (never suggest again)"
            );
        }
    }
    Ok(())
}

/// `--pick` and `--dismiss` act on the numbers of the last listing.
fn settle(root: &Path, relate: &Relate, a: &SuggestArgs) -> Result<()> {
    let list = semantic::suggestions(relate)?;
    let get = |n: usize| {
        n.checked_sub(1)
            .and_then(|i| list.get(i))
            .with_context(|| format!("no suggestion {n}: run `monk suggest-links` to list them"))
    };
    if !a.dismiss.is_empty() {
        let pairs = a
            .dismiss
            .iter()
            .map(|&n| get(n).map(|s| (s.from.clone(), s.to.clone())))
            .collect::<Result<Vec<_>>>()?;
        semantic::settle_suggestions(relate, &pairs, "dismissed")?;
        println!("dismissed {} suggestion(s)", pairs.len());
    }
    if a.pick.is_empty() {
        return Ok(());
    }
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let resolver = Resolver::new(&notes);
    // One patch per note, however many links it gains.
    let mut texts: Vec<(String, String, String)> = Vec::new(); // path, old, new
    let mut pairs = Vec::new();
    for &n in &a.pick {
        let s = get(n)?;
        let link = link_text(&resolver, &s.to);
        let (old, _) = vault.read_text(&s.from_path)?;
        match texts.iter_mut().find(|t| t.0 == s.from_path) {
            Some(t) => t.2 = monk_vault::content::add_related_link(&t.2, &link),
            None => {
                let new = monk_vault::content::add_related_link(&old, &link);
                texts.push((s.from_path.clone(), old, new));
            }
        }
        pairs.push((s.from.clone(), s.to.clone()));
    }
    let patches: Vec<Patch> = texts
        .into_iter()
        .map(|(path, old, new)| Patch::new(&path, &old, new))
        .collect();
    let lines = crate::print_patches(&patches);
    if !a.apply {
        println!(
            "{lines} in {} note(s) would change; add --apply to write them",
            patches.len()
        );
        return Ok(());
    }
    let mut written = 0;
    for p in &patches {
        match vault.apply_patch(p)? {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", p.path),
        }
    }
    semantic::settle_suggestions(relate, &pairs, "applied")?;
    index_vault(&vault, relate, LOCK_RETRIES)?;
    println!("linked {written} note(s)");
    Ok(())
}

/// The shortest name that resolves to `id`: the file name, else the path.
fn link_text(resolver: &Resolver, id: &str) -> String {
    let stem = id.rsplit('/').next().unwrap_or(id);
    match resolver.resolve(stem) {
        Target::Note(n) if n.as_str() == id => stem.to_owned(),
        _ => id.to_owned(),
    }
}
