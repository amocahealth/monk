//! Obsidian-compatible link resolution.

use std::collections::HashMap;

use monk_core::{Link, Note, NoteId};

/// Where a link points once resolved against the whole vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Note(NoteId),
    /// No note matches. Kept so the graph can show "wanted" notes.
    Missing(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLink<'a> {
    pub from: &'a NoteId,
    pub link: &'a Link,
    pub target: Target,
}

/// Lookup tables over every note in a vault.
///
/// Resolution order for `[[target]]`, case-insensitive:
/// 1. a note whose full id equals the target (`[[Projects/Monk]]`);
/// 2. a note whose path ends with the target: its file name (`[[Monk]]`) or
///    its last folders and file name (`[[Projects/Monk]]` for
///    `Work/Projects/Monk.md`), as Obsidian matches partial paths;
/// 3. a note that lists the target in its `aliases`.
///
/// An ambiguous name resolves to the shortest id, as Obsidian does for
/// files closest to the vault root.
pub struct Resolver<'a> {
    by_id: HashMap<String, &'a NoteId>,
    by_suffix: HashMap<String, Vec<&'a NoteId>>,
    by_alias: HashMap<String, Vec<&'a NoteId>>,
}

/// Every link key (see [`link_key`]) that can resolve to a note with this
/// id and these aliases: its id, each trailing part of its path down to the
/// file name, and its aliases. A link whose key is not among them never
/// resolves to the note.
pub fn name_keys<'a>(id: &str, aliases: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    // The resolver's tables hold the plain lower-cased names, and a link's
    // key drops one `.md`: give both forms (`notes.md` for a note named
    // `notes.md.md`, `spec.md` and `spec` for an alias `spec.md`).
    let mut keys = Vec::new();
    let mut add = |name: String| {
        for k in [link_key(&name), name] {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    };
    let id = id.to_lowercase();
    for (i, _) in id.match_indices('/') {
        add(id[i + 1..].to_owned());
    }
    add(id);
    for a in aliases {
        add(a.to_lowercase());
    }
    keys
}

impl<'a> Resolver<'a> {
    pub fn new(notes: &'a [Note]) -> Self {
        let mut r = Resolver {
            by_id: HashMap::new(),
            by_suffix: HashMap::new(),
            by_alias: HashMap::new(),
        };
        for n in notes {
            let id = n.id.as_str().to_lowercase();
            for (i, _) in id.match_indices('/') {
                r.by_suffix
                    .entry(id[i + 1..].to_owned())
                    .or_default()
                    .push(&n.id);
            }
            if !id.contains('/') {
                r.by_suffix.entry(id.clone()).or_default().push(&n.id);
            }
            r.by_id.insert(id, &n.id);
            for a in &n.aliases {
                r.by_alias.entry(a.to_lowercase()).or_default().push(&n.id);
            }
        }
        for ids in r.by_suffix.values_mut().chain(r.by_alias.values_mut()) {
            ids.sort_by_key(|id| (id.as_str().len(), id.as_str().to_owned()));
        }
        r
    }

    pub fn resolve(&self, target: &str) -> Target {
        let key = link_key(target);
        let key = key.as_str();
        if let Some(id) = self.by_id.get(key) {
            return Target::Note((*id).clone());
        }
        for table in [&self.by_suffix, &self.by_alias] {
            if let Some(id) = table.get(key).and_then(|ids| ids.first()) {
                return Target::Note((*id).clone());
            }
        }
        Target::Missing(target.trim().to_owned())
    }

    /// Resolve every link of every note. Embeds of non-Markdown files
    /// (`![[image.png]]`) are attachments, not notes, and are dropped.
    pub fn resolve_all(&self, notes: &'a [Note]) -> Vec<ResolvedLink<'a>> {
        notes
            .iter()
            .flat_map(|n| n.links.iter().map(move |l| (n, l)))
            .filter(|(_, l)| !is_attachment(&l.target))
            .map(|(n, l)| ResolvedLink {
                from: &n.id,
                link: l,
                target: self.resolve(&l.target),
            })
            .collect()
    }
}

/// The normalized form of a link target used for matching: trimmed,
/// without a leading `/` or a `.md` suffix, lower-cased.
pub fn link_key(target: &str) -> String {
    let key = target.trim().trim_start_matches('/').to_lowercase();
    match key.strip_suffix(".md") {
        Some(k) => k.to_owned(),
        None => key,
    }
}

pub(crate) fn is_attachment(target: &str) -> bool {
    target.rsplit_once('.').is_some_and(|(_, ext)| {
        !ext.eq_ignore_ascii_case("md") && !ext.contains('/') && ext.len() <= 5
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::parse_note;

    fn vault() -> Vec<Note> {
        vec![
            parse_note(Path::new("Monk.md"), "---\naliases: [The Monk]\n---\n"),
            parse_note(Path::new("Projects/Monk.md"), ""),
            parse_note(
                Path::new("Projects/Graph.md"),
                "[[monk]] [[Projects/Monk]] [[The Monk]] [[Nowhere]] ![[x.png]]",
            ),
        ]
    }

    #[test]
    fn partial_paths_resolve_like_obsidian() {
        let notes = vec![
            parse_note(Path::new("it/Obsidian Sync/Sicurezza.md"), ""),
            parse_note(Path::new("pt/Web/Modelos.md"), ""),
            parse_note(Path::new("pt-br/Web/Modelos.md"), ""),
        ];
        let r = Resolver::new(&notes);
        assert_eq!(
            r.resolve("Obsidian Sync/Sicurezza"),
            Target::Note("it/Obsidian Sync/Sicurezza".into())
        );
        assert_eq!(
            r.resolve("sicurezza.md"),
            Target::Note("it/Obsidian Sync/Sicurezza".into())
        );
        // Ambiguous: the shortest path wins.
        assert_eq!(
            r.resolve("Web/Modelos"),
            Target::Note("pt/Web/Modelos".into())
        );
        // A suffix must end at a folder boundary.
        assert!(matches!(r.resolve("ync/Sicurezza"), Target::Missing(_)));
        assert_eq!(
            name_keys("it/Obsidian Sync/Sicurezza", &["Safe".to_owned()]),
            [
                "obsidian sync/sicurezza",
                "sicurezza",
                "it/obsidian sync/sicurezza",
                "safe"
            ]
        );
    }

    #[test]
    fn resolution_order() {
        let notes = vault();
        let r = Resolver::new(&notes);
        let links: Vec<_> = r
            .resolve_all(&notes)
            .into_iter()
            .map(|l| l.target)
            .collect();
        assert_eq!(
            links,
            [
                Target::Note("Monk".into()),
                Target::Note("Projects/Monk".into()),
                Target::Note("Monk".into()),
                Target::Missing("Nowhere".into()),
            ]
        );
    }

    #[test]
    fn dotted_names_are_not_attachments() {
        assert!(is_attachment("image.png"));
        assert!(!is_attachment("Note.md"));
        assert!(!is_attachment("v1.2 release notes"));
    }
}
