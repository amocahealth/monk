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

/// For a process that runs for long (`monk watch`, `monk mcp`): reopen the
/// embedder when `[embed]` changed since it was loaded. With the old model
/// it would rebuild every chunk each time another command used the new one.
pub(crate) fn reload(root: &Path, cfg: &mut Config, embedder: &mut Option<Box<dyn Embedder>>) {
    let Ok(fresh) = Config::load(root) else {
        return;
    };
    if fresh.embed != cfg.embed {
        *embedder = open(root, &fresh).ok();
        cfg.embed = fresh.embed;
    }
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
    for s in list.iter().take(a.limit) {
        println!(
            "{:>3}. {:.2}  {} → {}",
            s.rank, s.score, s.from_title, s.to_title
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

/// `--pick` and `--dismiss` act on the numbers of the last listing. They
/// keep naming the same pairs until `monk suggest-links` lists again.
fn settle(root: &Path, relate: &Relate, a: &SuggestArgs) -> Result<()> {
    let get = |n: usize| -> Result<semantic::Suggestion> {
        let s = semantic::suggestion(relate, n)?
            .with_context(|| format!("no suggestion {n}: run `monk suggest-links` to list them"))?;
        if s.status != "open" {
            bail!(
                "suggestion {n} ({} → {}) is already {}",
                s.from_title,
                s.to_title,
                s.status
            );
        }
        Ok(s)
    };
    let unique = |v: &[usize]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        v.dedup();
        v
    };
    if let Some(n) = a.pick.iter().find(|n| a.dismiss.contains(n)) {
        bail!("suggestion {n} is both picked and dismissed");
    }
    if !a.dismiss.is_empty() {
        let pairs = unique(&a.dismiss)
            .into_iter()
            .map(|n| get(n).map(|s| (s.from, s.to)))
            .collect::<Result<Vec<_>>>()?;
        semantic::settle_suggestions(relate, &pairs, "dismissed")?;
        println!("dismissed {} suggestion(s)", pairs.len());
    }
    if a.pick.is_empty() {
        return Ok(());
    }
    let picked = unique(&a.pick)
        .into_iter()
        .map(get)
        .collect::<Result<Vec<_>>>()?;
    let vault = Vault::open(root)?;
    let notes = vault.scan()?.notes;
    let resolver = Resolver::new(&notes);
    // One patch per note, however many links it gains, and the pairs that
    // patch settles.
    struct Edit {
        path: String,
        old: String,
        new: String,
        pairs: Vec<(String, String)>,
    }
    let mut edits: Vec<Edit> = Vec::new();
    for s in picked {
        let pair = (s.from.clone(), s.to.clone());
        let note = notes.iter().find(|n| n.id.as_str() == s.from);
        // Linked since the listing: nothing to add, nothing left to suggest.
        if note.is_some_and(|n| {
            n.links.iter().any(
                |l| matches!(resolver.resolve(&l.target), Target::Note(t) if t.as_str() == s.to),
            )
        }) {
            println!("{} already links to {}", s.from_title, s.to_title);
            semantic::settle_suggestions(relate, &[pair], "applied")?;
            continue;
        }
        let link = link_text(&resolver, &s.to, &s.to_title, &s.to_path);
        let i = match edits.iter().position(|e| e.path == s.from_path) {
            Some(i) => i,
            None => {
                let (old, _) = vault.read_text(&s.from_path)?;
                edits.push(Edit {
                    path: s.from_path.clone(),
                    new: old.clone(),
                    old,
                    pairs: Vec::new(),
                });
                edits.len() - 1
            }
        };
        edits[i].new = monk_vault::content::add_related_link(&edits[i].new, &link);
        edits[i].pairs.push(pair);
    }
    if edits.is_empty() {
        return Ok(());
    }
    let patches: Vec<Patch> = edits
        .iter()
        .map(|e| Patch::new(&e.path, &e.old, e.new.clone()))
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
    for (p, e) in patches.iter().zip(&edits) {
        match vault.apply_patch(p)? {
            Applied::Written => {
                written += 1;
                semantic::settle_suggestions(relate, &e.pairs, "applied")?;
            }
            // Still open: the next listing offers it again.
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", p.path),
        }
    }
    index_vault(&vault, relate, LOCK_RETRIES)?;
    println!("linked {written} note(s)");
    Ok(())
}

/// How to link to note `id`: `[[name]]` with the shortest name that
/// resolves to it, or a Markdown link when its name holds a character a
/// wikilink cannot (`#`, `|`, `^`, `[`, `]`).
fn link_text(resolver: &Resolver<'_>, id: &str, title: &str, path: &str) -> String {
    if id.contains(['#', '|', '^', '[', ']']) {
        let text: String = title.chars().filter(|c| !matches!(c, '[' | ']')).collect();
        return format!("[{text}]({})", monk_vault::percent_encode_path(path));
    }
    let stem = id.rsplit('/').next().unwrap_or(id);
    let name = match resolver.resolve(stem) {
        Target::Note(n) if n.as_str() == id => stem,
        _ => id,
    };
    format!("[[{name}]]")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn links_use_the_shortest_name_or_markdown() {
        let notes: Vec<Note> = [
            ("A/Dune.md", "# Dune\n"),
            ("B/Dune.md", "x"),
            ("C# tips.md", "x"),
        ]
        .iter()
        .map(|(p, t)| monk_vault::parse_note(Path::new(p), t))
        .collect();
        let r = Resolver::new(&notes);
        let link = |i: usize| {
            let n = &notes[i];
            link_text(&r, n.id.as_str(), &n.title, &n.path)
        };
        assert!(link(0).starts_with("[[") && link(0).contains("Dune"));
        assert_eq!(link(2), "[C# tips](C%23%20tips.md)");
        // The vault reads it back as a link to that note.
        let from = monk_vault::parse_note(Path::new("X.md"), &link(2));
        assert!(
            matches!(r.resolve(&from.links[0].target), Target::Note(n) if n.as_str() == "C# tips"),
            "{:?}",
            from.links
        );
    }
}
