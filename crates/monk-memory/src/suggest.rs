//! Promotion suggestions (`monk promote --suggest`): notes that look ready
//! for long-term memory, scored from what the scan already knows. Nothing
//! is promoted by default: a suggestion is promoted only when the user
//! picks it and passes `--apply`; a dismissed one stays off later lists.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use monk_core::{Note, SuggestConfig};
use monk_graph::{Relate, params};
use monk_vault::{Resolver, Target};
use serde_json::Value;

use crate::MemoryError;
use crate::promote::note_key;

/// A note worth promoting, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// Note id.
    pub id: String,
    /// Its title.
    pub title: String,
    /// The sum of its signals' weights.
    pub score: f64,
    /// The signals, in words: "12 backlinks", "unchanged for 90 days".
    pub reasons: Vec<String>,
}

/// Score every note not in `skip` (note ids), highest first, ties by id.
/// Notes with no signal are left out. `now_ms` is the time to measure
/// stability from, in milliseconds since the Unix epoch.
pub fn suggest(
    notes: &[Note],
    cfg: &SuggestConfig,
    skip: &BTreeSet<String>,
    now_ms: i64,
) -> Vec<Candidate> {
    let resolver = Resolver::new(notes);
    // Target id -> the notes linking to it, by id, and their top folders.
    let mut from: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut folders: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for n in notes {
        for link in &n.links {
            let Target::Note(id) = resolver.resolve(&link.target) else {
                continue;
            };
            if id == n.id {
                continue;
            }
            from.entry(id.as_str().to_owned())
                .or_default()
                .insert(n.id.as_str());
            let top = n.path.split_once('/').map_or("", |(f, _)| f);
            folders
                .entry(id.as_str().to_owned())
                .or_default()
                .insert(top);
        }
    }
    let day_ms = 24 * 3600 * 1000;
    let mut out: Vec<Candidate> = notes
        .iter()
        .filter(|n| !skip.contains(n.id.as_str()))
        .filter_map(|n| {
            let id = n.id.as_str();
            let mut score = 0.0;
            let mut reasons = Vec::new();
            let backlinks = from.get(id).map_or(0, BTreeSet::len);
            if backlinks > 0 && cfg.backlink > 0.0 {
                score += cfg.backlink * backlinks.min(cfg.max_backlinks) as f64;
                reasons.push(format!("{backlinks} backlink(s)"));
            }
            let spread = folders.get(id).map_or(0, BTreeSet::len);
            if spread > 1 && cfg.folders > 0.0 {
                score += cfg.folders;
                reasons.push(format!("linked from {spread} folders"));
            }
            if let Some(mtime) = n.mtime
                && cfg.stable > 0.0
            {
                let days = (now_ms - mtime).max(0) / day_ms;
                if days >= cfg.stable_days as i64 {
                    score += cfg.stable;
                    reasons.push(format!("unchanged for {days} days"));
                }
            }
            if n.word_count >= cfg.min_words && cfg.long > 0.0 {
                score += cfg.long;
                reasons.push(format!("{} words", n.word_count));
            }
            if let Some(t) = n.note_type.as_deref().filter(|t| !t.trim().is_empty())
                && cfg.typed > 0.0
            {
                score += cfg.typed;
                reasons.push(format!("type {t}"));
            }
            (score > 0.0).then(|| Candidate {
                id: id.to_owned(),
                title: n.title.clone(),
                score,
                reasons,
            })
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    out
}

/// The ids of `vault`'s notes in the memory store and not archived.
pub fn promoted(relate: &Relate, vault: &str) -> Result<BTreeSet<String>, MemoryError> {
    let rows = relate.query(
        "MATCH (n:Note) WHERE n.vault = $vault AND n.archived_at IS NULL RETURN n.key AS key",
        &params! { "vault" => vault },
    )?;
    let prefix = format!("{vault}:");
    Ok(rows
        .iter()
        .filter_map(|r| r.get("key").and_then(Value::as_str))
        .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
        .collect())
}

/// Where dismissed suggestions are kept: `dismissed.json` beside the
/// store, since memory is shared by every vault.
pub fn dismissed_path(store: &Path) -> PathBuf {
    store.parent().map_or_else(
        || PathBuf::from("dismissed.json"),
        |p| p.join("dismissed.json"),
    )
}

/// The note ids of `vault` dismissed from suggestions.
pub fn dismissed(store: &Path, vault: &str) -> BTreeSet<String> {
    let prefix = format!("{vault}:");
    read_keys(&dismissed_path(store))
        .into_iter()
        .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

/// Keep `ids` (of `vault`) off later suggestion lists.
pub fn dismiss(store: &Path, vault: &str, ids: &[String]) -> Result<(), MemoryError> {
    let path = dismissed_path(store);
    let mut keys = read_keys(&path);
    keys.extend(ids.iter().map(|id| note_key(vault, id)));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|source| MemoryError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    }
    let text = serde_json::to_string_pretty(&keys).unwrap_or_else(|_| "[]".into());
    std::fs::write(&path, text + "\n").map_err(|source| MemoryError::Io { path, source })
}

fn read_keys(path: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(path: &str, body: &str) -> Note {
        monk_vault::parse_note(Path::new(path), body)
    }

    #[test]
    fn notes_are_ranked_by_their_signals() {
        let day = 24 * 3600 * 1000;
        let mut notes = vec![
            note("Hub.md", "# Hub\n"),
            note("A/One.md", "[[Hub]] [[Leaf]]"),
            note("B/Two.md", "[[Hub]]"),
            note("Leaf.md", "---\ntype: Concept\n---\n# Leaf\n"),
            note("Lonely.md", "# Lonely\n"),
        ];
        notes[0].mtime = Some(0);
        notes[4].mtime = Some(100 * day);
        let cfg = SuggestConfig::default();
        let got = suggest(&notes, &cfg, &BTreeSet::new(), 100 * day);
        let ids: Vec<&str> = got.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["Hub", "Leaf"]);
        assert_eq!(got[0].score, 2.0 + 2.0 + 2.0);
        assert_eq!(
            got[0].reasons,
            [
                "2 backlink(s)",
                "linked from 2 folders",
                "unchanged for 100 days"
            ]
        );
        assert_eq!(got[1].reasons, ["1 backlink(s)", "type Concept"]);
        let skip = BTreeSet::from(["Hub".to_owned()]);
        let got = suggest(&notes, &cfg, &skip, 100 * day);
        assert_eq!(got.len(), 1);
    }

    #[test]
    fn dismissals_are_kept_per_vault() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("memory/graph");
        assert!(dismissed(&store, "work").is_empty());
        dismiss(&store, "work", &["Notes/A".into()]).unwrap();
        dismiss(&store, "home", &["Notes/A".into()]).unwrap();
        dismiss(&store, "work", &["Notes/B".into()]).unwrap();
        assert_eq!(
            dismissed(&store, "work").into_iter().collect::<Vec<_>>(),
            ["Notes/A", "Notes/B"]
        );
        assert_eq!(dismissed(&store, "home").len(), 1);
    }
}
