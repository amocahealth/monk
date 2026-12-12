//! References into the vault, as a plan the user reviews (docs/adr/0005,
//! 0030): a `Source` note per new work, an `Author` note per new person,
//! and for a work the vault already has (same citekey, DOI, arXiv id,
//! PubMed id or ISBN) a merge that only fills properties the note leaves
//! empty. A value that differs from the note's is reported, never
//! overwritten. Re-importing the same file changes nothing.

use std::collections::{HashMap, HashSet};

use monk_core::Note;
use monk_core::ident::IdKind;
use monk_vault::{FileOp, Resolver, Target, file_stem_for, frontmatter};
use serde_json::{Value, json};

use crate::corpus::prop_text;
use crate::reference::{Person, Reference};

/// Where and how imported notes are written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOptions {
    /// Folder of new `Source` notes (the type's folder).
    pub source_folder: String,
    /// Folder of new `Author` notes.
    pub author_folder: String,
    /// `status` of new sources (`to-read`); empty: none.
    pub status: String,
    /// Make an `Author` note for each author no note names yet.
    pub authors: bool,
}

impl Default for ImportOptions {
    fn default() -> ImportOptions {
        ImportOptions {
            source_folder: "Sources".into(),
            author_folder: "People".into(),
            status: "to-read".into(),
            authors: true,
        }
    }
}

/// What the import does with one reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A new `Source` note.
    New,
    /// The note already there gets these properties, which it left empty.
    Update {
        /// Property names filled in.
        fields: Vec<String>,
    },
    /// The note already there says all of it.
    Unchanged,
    /// The same work came earlier in the same import.
    Duplicate {
        /// The citekey of the earlier one.
        of: String,
    },
}

/// A property whose value in the vault differs from the import's: kept as
/// it is, and shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// Property name.
    pub field: String,
    /// The note's value.
    pub ours: String,
    /// The import's value.
    pub theirs: String,
}

/// One reference in the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The work's title.
    pub title: String,
    /// The citekey it has, or will have.
    pub citekey: String,
    /// The note it goes to (new or already there).
    pub path: String,
    /// What happens.
    pub action: Action,
    /// Values left as the vault has them.
    pub conflicts: Vec<Conflict>,
}

/// An import, ready for review.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportPlan {
    /// One per reference, in order.
    pub items: Vec<Item>,
    /// Paths of new `Author` notes.
    pub authors: Vec<String>,
    /// The writes: new notes refuse to replace a file, merges are
    /// hash-checked against the version read.
    pub ops: Vec<FileOp>,
    /// Entries the reader left out, and why.
    pub problems: Vec<String>,
}

impl ImportPlan {
    /// How many references are new, updated, unchanged and duplicates, and
    /// how many values conflict.
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for i in &self.items {
            match i.action {
                Action::New => c.new += 1,
                Action::Update { .. } => c.updated += 1,
                Action::Unchanged => c.unchanged += 1,
                Action::Duplicate { .. } => c.duplicates += 1,
            }
            c.conflicts += i.conflicts.len();
        }
        c.authors = self.authors.len();
        c
    }

    /// `12 new, 3 updated, 40 unchanged, 2 new authors`: for a summary line.
    pub fn summary(&self) -> String {
        let c = self.counts();
        let mut parts = vec![format!("{} new", c.new)];
        if c.updated > 0 {
            parts.push(format!("{} updated", c.updated));
        }
        if c.unchanged > 0 {
            parts.push(format!("{} unchanged", c.unchanged));
        }
        if c.duplicates > 0 {
            parts.push(format!("{} duplicates", c.duplicates));
        }
        if c.authors > 0 {
            parts.push(format!(
                "{} new {}",
                c.authors,
                if c.authors == 1 { "author" } else { "authors" }
            ));
        }
        if c.conflicts > 0 {
            parts.push(format!(
                "{} {} kept as they are",
                c.conflicts,
                if c.conflicts == 1 { "value" } else { "values" }
            ));
        }
        parts.join(", ")
    }
}

/// See [`ImportPlan::counts`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// New source notes.
    pub new: usize,
    /// Notes that get properties.
    pub updated: usize,
    /// Notes that already say it all.
    pub unchanged: usize,
    /// References that came twice.
    pub duplicates: usize,
    /// New author notes.
    pub authors: usize,
    /// Values kept as the vault has them.
    pub conflicts: usize,
}

/// Plan the import of `refs` into a vault holding `notes`. `read` gives a
/// note's text and hash by path, for merges.
pub fn plan_import(
    refs: &[Reference],
    notes: &[Note],
    read: &dyn Fn(&str) -> Option<(String, String)>,
    opts: &ImportOptions,
) -> ImportPlan {
    // The works the vault has, by citekey and by each identifier.
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut by_id: HashMap<(IdKind, String), usize> = HashMap::new();
    let mut taken_keys: HashSet<String> = HashSet::new();
    for (i, n) in notes.iter().enumerate() {
        let is_source = n
            .note_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("Source"));
        let has_key = prop_text(n, "citekey").is_some();
        if !is_source && !has_key && prop_text(n, "doi").is_none() {
            continue;
        }
        let r = Reference::from_note(n);
        if let Some(k) = &r.citekey {
            taken_keys.insert(k.to_lowercase());
            by_key.entry(k.to_lowercase()).or_insert(i);
        }
        for (kind, id) in r.ids {
            by_id.entry((kind, id)).or_insert(i);
        }
    }
    let mut taken_paths: HashSet<String> = notes.iter().map(|n| n.path.to_lowercase()).collect();
    let resolver = Resolver::new(notes);

    let mut plan = ImportPlan::default();
    // This import's own works, to catch one listed twice.
    let mut seen_keys: HashMap<String, String> = HashMap::new();
    let mut seen_ids: HashMap<(IdKind, String), String> = HashMap::new();
    let mut new_authors: HashSet<String> = HashSet::new();

    for r in refs {
        let given_key = r.citekey.as_deref().map(str::to_lowercase);
        let earlier = given_key
            .as_ref()
            .and_then(|k| seen_keys.get(k))
            .or_else(|| r.ids.iter().find_map(|id| seen_ids.get(id)))
            .cloned();
        if let Some(of) = earlier {
            plan.items.push(Item {
                title: r.title.clone(),
                citekey: r.citekey.clone().unwrap_or_else(|| of.clone()),
                path: String::new(),
                action: Action::Duplicate { of },
                conflicts: Vec::new(),
            });
            continue;
        }
        let existing = given_key
            .as_ref()
            .and_then(|k| by_key.get(k))
            .or_else(|| r.ids.iter().find_map(|id| by_id.get(id)))
            .copied();
        let item = match existing {
            Some(i) => merge(r, &notes[i], read, &mut plan.ops),
            None => {
                let key = unique_key(r, &mut taken_keys);
                let path = unique_path(&opts.source_folder, r, &mut taken_paths);
                let mut author_links = Vec::new();
                for p in &r.authors {
                    let (link, new_path) = author_link(p, &resolver, opts, &mut taken_paths);
                    author_links.push(link);
                    if let Some(new_path) = new_path
                        && opts.authors
                        && new_authors.insert(new_path.to_lowercase())
                    {
                        plan.ops.push(FileOp::Put {
                            path: new_path.clone(),
                            base_hash: None,
                            content: author_text(p).into_bytes(),
                        });
                        plan.authors.push(new_path);
                    }
                }
                plan.ops.push(FileOp::Put {
                    path: path.clone(),
                    base_hash: None,
                    content: source_text(r, &key, &author_links, opts).into_bytes(),
                });
                Item {
                    title: r.title.clone(),
                    citekey: key,
                    path,
                    action: Action::New,
                    conflicts: Vec::new(),
                }
            }
        };
        seen_keys.insert(item.citekey.to_lowercase(), item.citekey.clone());
        if let Some(k) = &given_key {
            seen_keys.insert(k.clone(), item.citekey.clone());
        }
        for id in &r.ids {
            seen_ids.insert(id.clone(), item.citekey.clone());
        }
        plan.items.push(item);
    }
    plan
}

/// The citekey a new note gets: the record's, else a made one, unique in
/// the vault (`doe2020sleep`, then `doe2020sleepa`, `doe2020sleepb`, …).
fn unique_key(r: &Reference, taken: &mut HashSet<String>) -> String {
    let base = r
        .citekey
        .clone()
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| r.make_citekey());
    let mut key = base.clone();
    let mut n = 0u32;
    while taken.contains(&key.to_lowercase()) {
        key = format!("{base}{}", suffix(n));
        n += 1;
    }
    taken.insert(key.to_lowercase());
    key
}

fn suffix(n: u32) -> String {
    let mut n = n as usize;
    let mut s = String::new();
    loop {
        s.insert(0, (b'a' + (n % 26) as u8) as char);
        if n < 26 {
            return s;
        }
        n = n / 26 - 1;
    }
}

fn unique_path(folder: &str, r: &Reference, taken: &mut HashSet<String>) -> String {
    let folder = folder.trim_matches('/');
    let stem = file_stem_for(&r.title);
    let stem = if stem.is_empty() {
        "Untitled".to_owned()
    } else {
        stem
    };
    let at = |s: &str| {
        if folder.is_empty() {
            format!("{s}.md")
        } else {
            format!("{folder}/{s}.md")
        }
    };
    let mut candidates = vec![at(&stem)];
    if let Some(y) = r.year {
        candidates.push(at(&format!("{stem} ({y})")));
    }
    for n in 2.. {
        if let Some(c) = candidates
            .iter()
            .find(|c| !taken.contains(&c.to_lowercase()))
        {
            let c = c.clone();
            taken.insert(c.to_lowercase());
            return c;
        }
        candidates = vec![at(&format!("{stem} ({n})"))];
    }
    unreachable!("some numbered name is free")
}

/// A link to the person's note, and that note's path if it must be made.
fn author_link(
    p: &Person,
    resolver: &Resolver<'_>,
    opts: &ImportOptions,
    taken: &mut HashSet<String>,
) -> (String, Option<String>) {
    let name = p.display();
    let stem = file_stem_for(&name);
    let link = if stem == name {
        format!("[[{name}]]")
    } else {
        format!("[[{stem}|{name}]]")
    };
    if matches!(resolver.resolve(&stem), Target::Note(_)) {
        return (link, None);
    }
    let folder = opts.author_folder.trim_matches('/');
    let path = if folder.is_empty() {
        format!("{stem}.md")
    } else {
        format!("{folder}/{stem}.md")
    };
    // Planned in this import already, by another work.
    if taken.contains(&path.to_lowercase()) {
        return (link, Some(path));
    }
    taken.insert(path.to_lowercase());
    (link, Some(path))
}

fn author_text(p: &Person) -> String {
    let mut text = format!("# {}\n", p.display());
    text = frontmatter::set_property(&text, "type", &json!("Author"));
    if let Some(o) = &p.orcid {
        text = frontmatter::set_property(&text, "orcid", &json!(o));
    }
    text
}

/// The properties a record gives a `Source` note, in order.
fn properties(r: &Reference, key: &str, authors: &[String]) -> Vec<(&'static str, Value)> {
    let mut props: Vec<(&'static str, Value)> = vec![("kind", json!(r.kind))];
    if !authors.is_empty() {
        props.push(("authors", json!(authors)));
    }
    if let Some(y) = r.year {
        props.push(("year", json!(y)));
    }
    for (name, v) in [
        ("venue", &r.venue),
        ("volume", &r.volume),
        ("issue", &r.issue),
        ("pages", &r.pages),
        ("publisher", &r.publisher),
    ] {
        if let Some(v) = v {
            props.push((name, json!(v)));
        }
    }
    props.push(("citekey", json!(key)));
    for (kind, id) in &r.ids {
        if matches!(
            kind,
            IdKind::Doi | IdKind::Arxiv | IdKind::Pmid | IdKind::Isbn
        ) {
            props.push((kind.as_str(), json!(id)));
        }
    }
    if let Some(u) = &r.url {
        props.push(("url", json!(u)));
    }
    if !r.keywords.is_empty() {
        props.push(("keywords", json!(r.keywords)));
    }
    props
}

/// Where the body starts: after a leading `---` frontmatter block.
fn body_start(text: &str) -> usize {
    let Some(rest) = text.strip_prefix("---\n") else {
        return 0;
    };
    let mut at = 4;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        if line.trim_end() == "---" {
            return at;
        }
    }
    0
}

/// `abstract` as a callout.
fn abstract_callout(a: &str) -> String {
    let mut out = String::from("> [!abstract]\n");
    for line in a.lines() {
        out.push_str(&format!("> {line}\n"));
    }
    out
}

/// `text` with an abstract callout after its first heading (or at the
/// top of the body when it has none).
fn with_abstract(text: &str, a: &str) -> String {
    let body_at = body_start(text);
    let body = &text[body_at..];
    let at = match body
        .find("# ")
        .filter(|&i| i == 0 || body[..i].ends_with('\n'))
    {
        Some(i) => body_at + body[i..].find('\n').map_or(body.len() - i, |n| n + 1) + i,
        None => body_at,
    };
    let (head, tail) = text.split_at(at);
    let head = if head.ends_with('\n') || head.is_empty() {
        head.to_owned()
    } else {
        format!("{head}\n")
    };
    format!(
        "{head}\n{}\n{}",
        abstract_callout(a),
        tail.trim_start_matches('\n')
    )
}

fn source_text(r: &Reference, key: &str, authors: &[String], opts: &ImportOptions) -> String {
    let mut text = format!("# {}\n", r.title);
    if let Some(a) = &r.abstract_text {
        text.push('\n');
        text.push_str(&abstract_callout(a));
    }
    text.push_str("\n## Notes\n\n");
    text = frontmatter::set_property(&text, "type", &json!("Source"));
    for (k, v) in properties(r, key, authors) {
        text = frontmatter::set_property(&text, k, &v);
    }
    if !opts.status.is_empty() {
        text = frontmatter::set_property(&text, "status", &json!(opts.status));
    }
    text
}

/// Fill what the note leaves empty; report what differs.
fn merge(
    r: &Reference,
    note: &Note,
    read: &dyn Fn(&str) -> Option<(String, String)>,
    ops: &mut Vec<FileOp>,
) -> Item {
    let ours = Reference::from_note(note);
    let key = ours
        .citekey
        .clone()
        .or_else(|| r.citekey.clone())
        .unwrap_or_else(|| r.make_citekey());
    let mut item = Item {
        title: note.title.clone(),
        citekey: key.clone(),
        path: note.path.clone(),
        action: Action::Unchanged,
        conflicts: Vec::new(),
    };
    let Some((mut text, hash)) = read(&note.path) else {
        return item;
    };
    let author_links: Vec<String> = if ours.authors.is_empty() {
        r.authors
            .iter()
            .map(|p| {
                let name = p.display();
                let stem = file_stem_for(&name);
                if stem == name {
                    format!("[[{name}]]")
                } else {
                    format!("[[{stem}|{name}]]")
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut filled = Vec::new();
    for (name, value) in properties(r, &key, &author_links) {
        if name == "kind" {
            continue;
        }
        let have = prop_text(note, name);
        let theirs = match &value {
            Value::String(s) => s.clone(),
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            other => other.to_string(),
        };
        match have {
            None if name == "authors" && !ours.authors.is_empty() => {}
            None => {
                text = frontmatter::set_property(&text, name, &value);
                filled.push(name.to_owned());
            }
            Some(have) => {
                let same = match IdKind::from_property(name) {
                    Some(kind) => kind.normalize(&have).as_deref() == Some(theirs.as_str()),
                    None => have.trim().eq_ignore_ascii_case(theirs.trim()),
                };
                if !same && name != "authors" && name != "keywords" {
                    item.conflicts.push(Conflict {
                        field: name.to_owned(),
                        ours: have,
                        theirs,
                    });
                }
            }
        }
    }
    if ours.abstract_text.is_none()
        && let Some(a) = r.abstract_text.as_deref().filter(|a| !a.trim().is_empty())
    {
        text = with_abstract(&text, a);
        filled.push("abstract".to_owned());
    }
    if !filled.is_empty() {
        ops.push(FileOp::Put {
            path: note.path.clone(),
            base_hash: Some(hash),
            content: text.into_bytes(),
        });
        item.action = Action::Update { fields: filled };
    }
    item
}

/// The library (or `refs`) as one BibTeX file, each entry keyed by its
/// citekey (made when missing), in the order given.
pub fn to_bibtex(refs: &[Reference]) -> String {
    let mut taken = HashSet::new();
    let mut out = String::from("% Exported by Monk from the vault's Source notes.\n\n");
    for r in refs {
        let key = unique_key(r, &mut taken);
        out.push_str(&r.to_bibtex(&key));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bib::parse_bibtex;
    use crate::corpus::tests::notes;

    const BIB: &str = r#"
@article{walker2017, title = {Why We Sleep}, author = {Walker, Matthew}, year = 2017,
  journal = {Nature}, doi = {10.1/WS}}
@article{other, title = {Same work again}, author = {Walker, Matthew}, doi = {10.1/ws}}
@article{fresh, title = {A Fresh Paper}, author = {Doe, Jane and Walker, Matthew}, year = 2020,
  abstract = {We did things.}}
@article{fresh2, title = {Untitled Key}, author = {Roe, Rick}, year = 2021}
"#;

    #[test]
    fn new_merged_and_duplicate_works() {
        let vault = notes(&[
            (
                "Sources/Why We Sleep.md",
                "---\ntype: Source\nkind: book\ndoi: 10.1/ws\nyear: 2018\n---\n# Why We Sleep\n",
            ),
            (
                "People/Matthew Walker.md",
                "---\ntype: Author\n---\n# Matthew Walker\n",
            ),
            ("Sources/A Fresh Paper.md", "# Taken by a plain note\n"),
        ]);
        let texts: HashMap<String, String> = [(
            "Sources/Why We Sleep.md".to_owned(),
            "---\ntype: Source\nkind: book\ndoi: 10.1/ws\nyear: 2018\n---\n# Why We Sleep\n"
                .to_owned(),
        )]
        .into();
        let read = |p: &str| texts.get(p).map(|t| (t.clone(), "h0".to_owned()));
        let refs = parse_bibtex(BIB).references;
        let plan = plan_import(&refs, &vault, &read, &ImportOptions::default());

        let actions: Vec<_> = plan
            .items
            .iter()
            .map(|i| (i.citekey.as_str(), &i.action))
            .collect();
        assert!(
            matches!(actions[0], ("walker2017", Action::Update { fields }) if fields.contains(&"venue".to_owned()) && fields.contains(&"citekey".to_owned()))
        );
        assert!(matches!(actions[1], (_, Action::Duplicate { of }) if of == "walker2017"));
        assert!(matches!(actions[2], ("fresh", Action::New)));
        assert_eq!(plan.items[0].conflicts.len(), 1);
        assert_eq!(plan.items[0].conflicts[0].field, "year");
        // A plain note holds the title's name: the year tells them apart.
        assert_eq!(plan.items[2].path, "Sources/A Fresh Paper (2020).md");
        assert_eq!(plan.authors, ["People/Jane Doe.md", "People/Rick Roe.md"]);
        assert_eq!(
            plan.summary(),
            "2 new, 1 updated, 1 duplicates, 2 new authors, 1 value kept as they are"
        );

        let FileOp::Put {
            content, base_hash, ..
        } = &plan.ops[0]
        else {
            panic!()
        };
        assert_eq!(base_hash.as_deref(), Some("h0"));
        let merged = String::from_utf8(content.clone()).unwrap();
        assert!(merged.contains("year: 2018"), "ours is kept:\n{merged}");
        assert!(merged.contains("venue: Nature"), "{merged}");
        assert!(merged.contains("authors:"), "{merged}");

        let new = plan
            .ops
            .iter()
            .find_map(|op| match op {
                FileOp::Put { path, content, .. } if path.ends_with("(2020).md") => {
                    Some(String::from_utf8(content.clone()).unwrap())
                }
                _ => None,
            })
            .unwrap();
        let note = monk_vault::parse_note(std::path::Path::new("Sources/x.md"), &new);
        assert_eq!(note.note_type.as_deref(), Some("Source"));
        assert_eq!(note.title, "A Fresh Paper");
        assert_eq!(prop_text(&note, "citekey").as_deref(), Some("fresh"));
        assert_eq!(prop_text(&note, "status").as_deref(), Some("to-read"));
        assert!(new.contains("> We did things."), "{new}");
        let authors: Vec<_> = note
            .links
            .iter()
            .filter(|l| l.via.as_deref() == Some("authors"))
            .map(|l| l.target.as_str())
            .collect();
        assert_eq!(authors, ["Jane Doe", "Matthew Walker"]);
    }

    #[test]
    fn a_merge_adds_a_missing_abstract() {
        let text = "---\ntype: Source\n---\n# Title\n\n## Notes\n";
        let out = with_abstract(text, "Line one.\nLine two.");
        assert_eq!(
            out,
            "---\ntype: Source\n---\n# Title\n\n> [!abstract]\n> Line one.\n> Line two.\n\n## Notes\n"
        );
        assert_eq!(
            crate::reference::abstract_of(&out[body_start(&out)..]).as_deref(),
            Some("Line one.\nLine two.")
        );
        assert_eq!(
            with_abstract("No heading.\n", "A."),
            "\n> [!abstract]\n> A.\n\nNo heading.\n"
        );
    }

    #[test]
    fn importing_twice_changes_nothing() {
        let refs = parse_bibtex(BIB).references;
        let first = plan_import(&refs, &[], &|_| None, &ImportOptions::default());
        let written: Vec<(String, String)> = first
            .ops
            .iter()
            .filter_map(|op| match op {
                FileOp::Put { path, content, .. } => {
                    Some((path.clone(), String::from_utf8(content.clone()).unwrap()))
                }
                _ => None,
            })
            .collect();
        let pairs: Vec<(&str, &str)> = written
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        let vault = notes(&pairs);
        let texts: HashMap<_, _> = written.into_iter().collect();
        let read = |p: &str| texts.get(p).map(|t| (t.clone(), "h".to_owned()));
        let again = plan_import(&refs, &vault, &read, &ImportOptions::default());
        assert!(again.ops.is_empty(), "{:#?}", again.items);
        assert_eq!(again.counts().new, 0);
    }

    #[test]
    fn citekeys_are_made_unique() {
        let mut taken: HashSet<String> = ["doe2020sleep".to_owned()].into();
        let r = Reference {
            title: "Sleep".into(),
            year: Some(2020),
            authors: vec![Person::parse("Jane Doe")],
            ..Reference::default()
        };
        assert_eq!(unique_key(&r, &mut taken), "doe2020sleepa");
        assert_eq!(unique_key(&r, &mut taken), "doe2020sleepb");
        assert_eq!(suffix(26), "aa");
        let bib = to_bibtex(&[r.clone(), r]);
        assert!(bib.contains("@article{doe2020sleep,") && bib.contains("@article{doe2020sleepa,"));
    }
}
