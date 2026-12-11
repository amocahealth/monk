//! The research views behind the window (docs/research.md, docs/adr/0030):
//! the library of `Source` notes, citations and the citation graph,
//! imports from BibTeX, CSL-JSON and Zotero, lookups by DOI, arXiv id,
//! PubMed id or ISBN, and `.bib` export.
//!
//! Every write is a [`Plan`]: the files it creates or changes, each with
//! its diff, shown before anything is written. [`App::apply_plan`] writes
//! them through `Vault::apply_op` (new files never replace one, changed
//! ones are hash-checked and their old version kept in the history).
//!
//! The network is used only by the methods that say so, called from a
//! button; answers are cached in `.monk/cache/lookup/`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use monk_vault::diff::{Hunk, line_diff};
use monk_vault::{Applied, FileOp};

pub use monk_research as model;
use monk_research::citegraph::{self, CiteGraph, Mode};
use monk_research::fetch::{Cached, Fetch, Http};
use monk_research::import::{self, ImportOptions, ImportPlan};
use monk_research::library::{self, Library};
use monk_research::{Corpus, Reference, ResearchError, bib, lookup, zotero};

use crate::graph::Laid;
use crate::{App, AppError};

impl From<ResearchError> for AppError {
    fn from(e: ResearchError) -> AppError {
        AppError::Invalid(e.to_string())
    }
}

/// How long a lookup may take.
const LOOKUP_TIME: Duration = Duration::from_secs(20);

/// One file a plan writes.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedFile {
    /// Vault path.
    pub path: String,
    /// A new file (else a change to one that is there).
    pub new: bool,
    /// The change, line by line.
    pub hunks: Vec<Hunk>,
    /// The write.
    pub op: FileOp,
}

/// Writes for the user to review: nothing happens until
/// [`App::apply_plan`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// What it does, as a heading: `Import refs.bib`.
    pub title: String,
    /// One line: `12 new, 3 updated, 2 new authors`.
    pub summary: String,
    /// The files, in the order they are written.
    pub files: Vec<PlannedFile>,
    /// Things left out, and why (entries a reader could not read, values
    /// kept as the vault has them).
    pub notes: Vec<String>,
}

impl Plan {
    /// Whether there is nothing to write.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// What [`App::apply_plan`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    /// Paths written.
    pub written: Vec<String>,
    /// Paths left alone, with why (changed since the review, say).
    pub skipped: Vec<(String, String)>,
}

/// A citekey, for `[@` completion and citation chips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteKey {
    /// The key, without `@`.
    pub key: String,
    /// `Walker 2017`.
    pub short: String,
    /// The source's title.
    pub title: String,
    /// Its vault path.
    pub path: String,
}

/// The citation graph, laid out, with the weights the layout leaves out.
#[derive(Debug, Clone)]
pub struct CiteView {
    /// Nodes and edges, as computed.
    pub graph: CiteGraph,
    /// Positions, for drawing.
    pub laid: Laid,
}

/// Where an import comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportFrom {
    /// A `.bib`, `.json` or CSL-JSON file on this machine.
    File(PathBuf),
    /// Text pasted in, with a name that tells its format (`x.bib`).
    Text {
        /// A file name for the format.
        name: String,
        /// The bibliography.
        text: String,
    },
    /// Zotero on this machine: the library, or a collection by path.
    Zotero {
        /// `None`: the whole library.
        collection: Option<String>,
    },
}

fn op_path(op: &FileOp) -> &str {
    match op {
        FileOp::Put { path, .. } | FileOp::Trash { path, .. } => path,
        FileOp::Move { to, .. } | FileOp::Restore { to, .. } => to,
    }
}

impl App {
    /// Run `f` over the research view of the vault: notes outside the
    /// templates folder, relations resolved.
    pub fn with_corpus<R>(&self, f: impl FnOnce(&Corpus<'_>) -> R) -> R {
        let notes = self.notes();
        let schema = self.vault.schema();
        let templates = crate::slash_path(&self.config.app.templates);
        let corpus = Corpus::new(&notes, Some(&templates), Some(&schema));
        f(&corpus)
    }

    /// The library: every `Source` note, who cites it, and its health.
    pub fn library(&self) -> Library {
        self.with_corpus(library::library)
    }

    /// Every citekey in the vault, by key.
    pub fn citekeys(&self) -> Vec<CiteKey> {
        let mut keys: Vec<CiteKey> = self
            .notes()
            .iter()
            .filter_map(|n| {
                let key = monk_research::corpus::prop_text(n, "citekey")?;
                let r = Reference::from_note(n);
                Some(CiteKey {
                    key: key.trim_start_matches('@').to_owned(),
                    short: r.short(),
                    title: n.title.clone(),
                    path: n.path.clone(),
                })
            })
            .collect();
        keys.sort_by_cached_key(|k| k.key.to_lowercase());
        keys
    }

    /// The citation graph of `mode`, edges lighter than `min_weight` left
    /// out, laid out for drawing.
    pub fn cite_view(&self, mode: Mode, min_weight: usize) -> CiteView {
        let graph = self.with_corpus(|c| citegraph::cite_graph(c, mode, min_weight));
        let laid = monk_view::layout::lay_out(&cite_subgraph(&graph));
        CiteView { graph, laid }
    }

    /// The citation graph of `mode` as a map subgraph, for `monk map --cites`.
    pub fn cite_map(&self, mode: Mode, min_weight: usize) -> monk_graph::map::Subgraph {
        cite_subgraph(&self.with_corpus(|c| citegraph::cite_graph(c, mode, min_weight)))
    }

    // ------------------------------------------------------------ plans

    fn import_options(&self) -> ImportOptions {
        let schema = self.vault.schema();
        let folder = |ty: &str, default: &str| {
            schema
                .type_def(ty)
                .and_then(|d| d.folder.clone())
                .unwrap_or_else(|| default.to_owned())
        };
        ImportOptions {
            source_folder: folder("Source", "Sources"),
            author_folder: folder("Author", "People"),
            ..ImportOptions::default()
        }
    }

    /// The plan for `ops`, each with its diff against the file now.
    pub(crate) fn plan_of(
        &self,
        title: String,
        summary: String,
        ops: Vec<FileOp>,
        notes: Vec<String>,
    ) -> Plan {
        let files = ops
            .into_iter()
            .map(|op| {
                let path = op_path(&op).to_owned();
                let before = self.vault.read_text(&path).ok().map(|(t, _)| t);
                let after = match &op {
                    FileOp::Put { content, .. } => String::from_utf8_lossy(content).into_owned(),
                    _ => String::new(),
                };
                PlannedFile {
                    new: before.is_none(),
                    hunks: line_diff(before.as_deref().unwrap_or(""), &after),
                    path,
                    op,
                }
            })
            .collect();
        Plan {
            title,
            summary,
            files,
            notes,
        }
    }

    fn plan_of_import(&self, title: String, p: ImportPlan) -> Plan {
        let mut notes = p.problems.clone();
        for item in &p.items {
            for c in &item.conflicts {
                notes.push(format!(
                    "{}: {} stays {:?} (the import says {:?})",
                    item.path, c.field, c.ours, c.theirs
                ));
            }
        }
        let summary = p.summary();
        self.plan_of(title, summary, p.ops, notes)
    }

    /// Plan importing `refs`.
    pub fn plan_references(&self, title: &str, refs: &[Reference], problems: Vec<String>) -> Plan {
        self.plan_references_into(title, refs, problems, None)
    }

    /// Plan importing `refs`, new sources put in `folder` when given
    /// (else the Source type's folder).
    pub fn plan_references_into(
        &self,
        title: &str,
        refs: &[Reference],
        problems: Vec<String>,
        folder: Option<&str>,
    ) -> Plan {
        let notes = self.notes();
        let read = |p: &str| self.vault.read_text(p).ok();
        let mut opts = self.import_options();
        if let Some(f) = folder {
            opts.source_folder = f.trim_matches('/').to_owned();
        }
        let mut plan = import::plan_import(refs, &notes, &read, &opts);
        drop(notes);
        plan.problems.extend(problems);
        self.plan_of_import(title.to_owned(), plan)
    }

    /// Plan an import from a file, pasted text or Zotero. Zotero is asked
    /// on this machine only, through `fetch` ([`App::fetcher`]).
    pub fn plan_import(&self, from: &ImportFrom, fetch: &dyn Fetch) -> Result<Plan, AppError> {
        self.plan_import_into(from, fetch, None)
    }

    /// [`App::plan_import`], new sources put in `folder` when given.
    pub fn plan_import_into(
        &self,
        from: &ImportFrom,
        fetch: &dyn Fetch,
        folder: Option<&str>,
    ) -> Result<Plan, AppError> {
        let (title, parsed) = match from {
            ImportFrom::File(path) => {
                let text = std::fs::read_to_string(path).map_err(|e| {
                    AppError::Invalid(format!("{} could not be read: {e}", path.display()))
                })?;
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                (format!("Import {name}"), bib::parse(&name, &text)?)
            }
            ImportFrom::Text { name, text } => (format!("Import {name}"), bib::parse(name, text)?),
            ImportFrom::Zotero { collection } => {
                let z = zotero::Zotero::new(fetch, zotero::DEFAULT_URL)?;
                z.ready()?;
                let title = match collection {
                    Some(c) => format!("Import Zotero collection {c}"),
                    None => "Import the Zotero library".to_owned(),
                };
                (title, z.export(collection.as_deref())?)
            }
        };
        if parsed.references.is_empty() {
            return Err(AppError::Invalid(match parsed.problems.first() {
                Some(p) => format!("nothing could be read ({p})"),
                None => "there are no entries to import".into(),
            }));
        }
        Ok(self.plan_references_into(&title, &parsed.references, parsed.problems, folder))
    }

    /// The network, for lookups: HTTPS with Monk's user agent, answers
    /// kept in `.monk/cache/lookup/`. Use it only from a button.
    pub fn fetcher(&self) -> Result<Http, AppError> {
        Http::new(LOOKUP_TIME).map_err(|e| AppError::Invalid(e.to_string()))
    }

    /// The lookup cache folder.
    pub fn lookup_cache(&self) -> PathBuf {
        self.state_dir().join("cache").join("lookup")
    }

    /// Look up a work by a pasted identifier (DOI, arXiv id, PubMed id,
    /// ISBN, or their URLs), through `fetch`, answers cached. Network.
    pub fn lookup(&self, raw: &str, fetch: &dyn Fetch) -> Result<Reference, AppError> {
        let cached = Cached::new(fetch, self.lookup_cache());
        Ok(lookup::by_id(&cached, raw)?)
    }

    /// Plan a new `Source` note (or a merge) for the work `raw` names.
    /// Network.
    pub fn plan_lookup(&self, raw: &str, fetch: &dyn Fetch) -> Result<Plan, AppError> {
        let r = self.lookup(raw, fetch)?;
        Ok(self.plan_references(&format!("Add {}", r.short()), &[r], Vec::new()))
    }

    /// Plan filling the empty properties of source `path` from the record
    /// its identifier names. Network.
    pub fn plan_fill_metadata(&self, path: &str, fetch: &dyn Fetch) -> Result<Plan, AppError> {
        let ours = self.source_reference(path)?;
        let Some(id) = ours.ids.first().map(|(_, id)| id.clone()) else {
            return Err(AppError::Invalid(format!(
                "{path} has no DOI, arXiv id, PubMed id or ISBN to look up"
            )));
        };
        let mut theirs = self.lookup(&id, fetch)?;
        // Merge into this note, whatever key the record has.
        theirs.citekey = ours.citekey.clone();
        Ok(self.plan_references(&format!("Fill in {}", ours.short()), &[theirs], Vec::new()))
    }

    /// Plan adding to source `path`'s `cites` the sources in the vault that
    /// OpenAlex says it cites (matched by DOI). Network.
    pub fn plan_fetch_references(&self, path: &str, fetch: &dyn Fetch) -> Result<Plan, AppError> {
        let ours = self.source_reference(path)?;
        let Some(doi) = ours.id(monk_core::ident::IdKind::Doi).map(str::to_owned) else {
            return Err(AppError::Invalid(format!("{path} has no DOI to look up")));
        };
        let cached = Cached::new(fetch, self.lookup_cache());
        let dois = lookup::references(&cached, &doi)?;
        let lib = self.library();
        let mut links: Vec<String> = Vec::new();
        for s in &lib.sources {
            if s.path != path
                && s.reference
                    .id(monk_core::ident::IdKind::Doi)
                    .is_some_and(|d| dois.iter().any(|x| x == d))
            {
                let stem = s.path.rsplit('/').next().unwrap_or(&s.path);
                links.push(format!("[[{}]]", stem.strip_suffix(".md").unwrap_or(stem)));
            }
        }
        let (text, hash) = self.vault.read_text(path)?;
        let note = monk_vault::parse_note(Path::new(path), &text);
        let have: Vec<String> = note
            .links
            .iter()
            .filter(|l| l.via.as_deref() == Some("cites"))
            .map(|l| format!("[[{}]]", l.target))
            .collect();
        let mut all = have.clone();
        for l in &links {
            if !all.iter().any(|h| h.eq_ignore_ascii_case(l)) {
                all.push(l.clone());
            }
        }
        let added = all.len() - have.len();
        let summary = format!(
            "OpenAlex lists {} references with a DOI; {} of them are in the vault, {added} not linked yet",
            dois.len(),
            links.len()
        );
        let ops = if added == 0 {
            Vec::new()
        } else {
            let new = monk_vault::frontmatter::set_property(
                &text,
                "cites",
                &serde_json::Value::from(all),
            );
            vec![FileOp::Put {
                path: path.to_owned(),
                base_hash: Some(hash),
                content: new.into_bytes(),
            }]
        };
        Ok(self.plan_of(
            format!("References of {}", ours.short()),
            summary,
            ops,
            Vec::new(),
        ))
    }

    /// Plan writing the sources at `paths` (all of them when empty) as one
    /// BibTeX file at vault path `to`, for Pandoc and LaTeX.
    pub fn plan_bib_export(&self, paths: &[String], to: &str) -> Result<Plan, AppError> {
        let to = to.trim().trim_start_matches('/');
        if !to.to_ascii_lowercase().ends_with(".bib") {
            return Err(AppError::Invalid("the file name must end in .bib".into()));
        }
        let lib = self.library();
        let refs: Vec<Reference> = lib
            .sources
            .iter()
            .filter(|s| paths.is_empty() || paths.contains(&s.path))
            .map(|s| s.reference.clone())
            .collect();
        if refs.is_empty() {
            return Err(AppError::Invalid("there are no sources to export".into()));
        }
        let text = import::to_bibtex(&refs);
        let base_hash = self.vault.read_text(to).ok().map(|(_, h)| h);
        let summary = format!(
            "{} {} to {to}",
            refs.len(),
            if refs.len() == 1 { "entry" } else { "entries" }
        );
        Ok(self.plan_of(
            format!("Export {to}"),
            summary,
            vec![FileOp::Put {
                path: to.to_owned(),
                base_hash,
                content: text.into_bytes(),
            }],
            Vec::new(),
        ))
    }

    /// Plan adding the type pack `name` (`research`): the type definitions,
    /// templates and property types it brings that the vault lacks.
    pub fn plan_type_pack(&self, name: &str) -> Result<Plan, AppError> {
        let pack = monk_vault::packs::pack(name)
            .ok_or_else(|| AppError::Invalid(format!("there is no type pack {name:?}")))?;
        let p = self.vault.plan_pack(pack)?;
        let kept: Vec<String> = p
            .files
            .iter()
            .filter(|f| f.state == monk_vault::packs::PackFileState::Kept)
            .map(|f| format!("{} is kept as the vault has it", f.path))
            .collect();
        let created = p
            .files
            .iter()
            .filter(|f| f.state == monk_vault::packs::PackFileState::Create)
            .count();
        let summary = format!(
            "{created} new {}, {} already there",
            if created == 1 { "file" } else { "files" },
            p.files.len() - created
        );
        Ok(self.plan_of(format!("Add the {name} types"), summary, p.ops(), kept))
    }

    /// Whether the vault has the research types (a `Source` type).
    pub fn has_research_types(&self) -> bool {
        self.vault.schema().type_def("Source").is_some()
    }

    /// Write `plan`'s files, each checked against the version the plan was
    /// made on, then rescan.
    pub fn apply_plan(&self, plan: &Plan) -> Result<Done, AppError> {
        let mut done = Done::default();
        for f in &plan.files {
            match self.vault.apply_op(&f.op) {
                Ok(Applied::Skipped(why)) => done.skipped.push((f.path.clone(), why)),
                Ok(_) => done.written.push(f.path.clone()),
                Err(e) => done.skipped.push((f.path.clone(), e.to_string())),
            }
        }
        self.refresh()?;
        Ok(done)
    }

    /// The record source note `path` makes.
    pub fn source_reference(&self, path: &str) -> Result<Reference, AppError> {
        self.notes()
            .iter()
            .find(|n| n.path == path)
            .map(Reference::from_note)
            .ok_or_else(|| AppError::Invalid(format!("{path} is not a note")))
    }
}

/// A citation graph as a map subgraph: a cited key no note has is a
/// missing node.
fn cite_subgraph(graph: &citegraph::CiteGraph) -> monk_graph::map::Subgraph {
    monk_graph::map::Subgraph {
        center: None,
        nodes: graph
            .nodes
            .iter()
            .map(|n| monk_graph::map::MapNode {
                key: n.key.clone(),
                label: n.label.clone(),
                kind: if n.path.is_some() {
                    monk_graph::map::NodeKind::Note
                } else {
                    monk_graph::map::NodeKind::Missing
                },
                path: n.path.clone(),
                tags: Vec::new(),
                depth: None,
            })
            .collect(),
        edges: graph
            .edges
            .iter()
            .map(|e| monk_graph::map::MapEdge {
                from: e.from.clone(),
                to: e.to.clone(),
                kind: "link".into(),
            })
            .collect(),
        truncated: false,
    }
}

#[cfg(test)]
mod tests {
    use monk_research::fetch::Canned;

    use super::*;

    #[test]
    fn a_research_vault_starts_with_the_types() {
        let dir = tempfile::tempdir().unwrap();
        crate::init_research_vault(dir.path()).unwrap();
        assert!(dir.path().join(".monk/types/Claim.toml").is_file());
        let app = App::open(dir.path()).unwrap();
        assert!(app.has_research_types());
        // Twice is harmless: the pack only creates.
        crate::init_research_vault(dir.path()).unwrap();
    }

    fn vault() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        crate::init_vault(dir.path()).unwrap();
        let w = |p: &str, t: &str| {
            let f = dir.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        };
        w(
            "Sources/Walker 2017.md",
            "---\ntype: Source\nkind: book\ncitekey: walker2017\ndoi: 10.1/ws\nyear: 2017\nauthors: [\"[[Matthew Walker]]\"]\n---\n# Why We Sleep\n",
        );
        w(
            "Notes/Draft.md",
            "# Draft\nSleep [@walker2017, p. 3] and [@ghost].\n",
        );
        w(
            "Templates/Research/Source.md",
            "---\ntype: Source\ncitekey: walker2017\n---\n# {{title}}\n",
        );
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    #[test]
    fn library_and_citekeys_leave_templates_out() {
        let (_d, app) = vault();
        let lib = app.library();
        assert_eq!(lib.sources.len(), 1);
        assert_eq!(lib.sources[0].cited_by.len(), 1);
        assert_eq!(lib.unresolved[0].key, "ghost");
        let keys = app.citekeys();
        assert!(
            keys.iter()
                .any(|k| k.key == "walker2017" && k.short == "Walker 2017")
        );
        let v = app.cite_view(Mode::Cites, 1);
        assert_eq!(v.graph.edges.len(), 2);
        assert_eq!(v.laid.nodes.len(), 3);
    }

    #[test]
    fn an_import_is_planned_reviewed_then_written() {
        let (dir, app) = vault();
        let from = ImportFrom::Text {
            name: "refs.bib".into(),
            text: "@article{doe2020, title={Dreams}, author={Doe, Jane}, year=2020}\n\
                   @book{walker2017, title={Why We Sleep}, publisher={Scribner}}\n"
                .into(),
        };
        let plan = app.plan_import(&from, &Canned::new()).unwrap();
        assert_eq!(plan.summary, "1 new, 1 updated, 1 new author");
        assert!(
            !dir.path().join("Sources/Dreams.md").exists(),
            "nothing written yet"
        );
        let paths: Vec<_> = plan
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.new))
            .collect();
        assert_eq!(
            paths,
            [
                ("People/Jane Doe.md", true),
                ("Sources/Dreams.md", true),
                ("Sources/Walker 2017.md", false)
            ]
        );
        let done = app.apply_plan(&plan).unwrap();
        assert_eq!(done.written.len(), 3);
        assert!(done.skipped.is_empty());
        assert_eq!(app.library().sources.len(), 2);
        let walker = std::fs::read_to_string(dir.path().join("Sources/Walker 2017.md")).unwrap();
        assert!(walker.contains("publisher: Scribner"), "{walker}");
        // The old version is in the history.
        assert_eq!(app.versions("Sources/Walker 2017.md").unwrap().len(), 1);
    }

    #[test]
    fn a_lookup_goes_through_the_cache() {
        let (dir, app) = vault();
        let fetch = Canned::new().with(
            "https://doi.org/10.5/new",
            r#"{"type":"article-journal","title":"New Paper","author":[{"family":"Roe","given":"Rick"}],"issued":{"date-parts":[[2024]]}}"#,
        );
        let plan = app.plan_lookup("doi:10.5/NEW", &fetch).unwrap();
        assert_eq!(plan.title, "Add Roe 2024");
        assert!(plan.files.iter().any(|f| f.path == "Sources/New Paper.md"));
        app.plan_lookup("10.5/new", &fetch).unwrap();
        assert_eq!(
            fetch.asked().len(),
            1,
            "the second answer came from the cache"
        );
        assert!(dir.path().join(".monk/cache/lookup").is_dir());
        assert!(app.plan_lookup("Q42", &fetch).is_err());
    }

    #[test]
    fn export_and_the_type_pack() {
        let (_d, app) = vault();
        let plan = app.plan_bib_export(&[], "references.bib").unwrap();
        let FileOp::Put {
            content, base_hash, ..
        } = &plan.files[0].op
        else {
            panic!()
        };
        assert!(base_hash.is_none());
        let text = String::from_utf8(content.clone()).unwrap();
        assert!(text.contains("@book{walker2017,"), "{text}");
        assert!(app.plan_bib_export(&[], "refs.txt").is_err());
        assert!(!app.has_research_types());
        let pack = app.plan_type_pack("research").unwrap();
        assert!(
            pack.files
                .iter()
                .any(|f| f.path == ".monk/types/Claim.toml")
        );
        app.apply_plan(&pack).unwrap();
        assert!(app.has_research_types());
    }
}
