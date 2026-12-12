//! Reports (docs/reports.md): a document the agent writes from a set of
//! notes, the way NotebookLM writes a briefing or a study guide, except
//! that it is an ordinary note in `Reports/`, proposed with
//! `create_report` and written only after the user approves it.
//!
//! Monk picks the notes ([`Scope`]), counts what they hold
//! ([`monk_vault::digest::Digest`]) and composes the request ([`compose`]):
//! the numbers in it never come from a model. Before a report is proposed
//! its citations are checked ([`monk_vault::citations`]); afterwards
//! [`check`] finds the citations that broke and the sources that changed.

use chrono::{DateTime, Local};
use monk_core::Note;
use monk_vault::Vault;
use monk_vault::base::Clock;
use monk_vault::citations::{self, CitationCheck};
use serde::Serialize;
use serde_json::Value;

/// Where reports go.
pub const FOLDER: &str = "Reports";

/// The most notes a report is written from.
pub const MAX_SOURCES: usize = 40;

/// What kind of report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// What matters, for someone who has not read the notes.
    Briefing,
    /// Key concepts, questions to check understanding, and a glossary.
    StudyGuide,
    /// The questions the notes answer, each answered from them.
    Faq,
    /// Dated events in order.
    Timeline,
    /// Numbers, with live charts and tables.
    DataReport,
    /// What the sources claim, where they agree and disagree, and the gaps.
    LiteratureReview,
}

impl Kind {
    /// Every kind, in menu order.
    pub const ALL: [Kind; 6] = [
        Kind::Briefing,
        Kind::StudyGuide,
        Kind::Faq,
        Kind::Timeline,
        Kind::DataReport,
        Kind::LiteratureReview,
    ];

    /// The name a report's `kind:` and the CLI use: `study-guide`.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Briefing => "briefing",
            Kind::StudyGuide => "study-guide",
            Kind::Faq => "faq",
            Kind::Timeline => "timeline",
            Kind::DataReport => "data-report",
            Kind::LiteratureReview => "literature-review",
        }
    }

    /// The name people read: `Study guide`.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Briefing => "Briefing",
            Kind::StudyGuide => "Study guide",
            Kind::Faq => "FAQ",
            Kind::Timeline => "Timeline",
            Kind::DataReport => "Data report",
            Kind::LiteratureReview => "Literature review",
        }
    }

    /// A kind by name, case, spaces and dashes ignored.
    pub fn parse(name: &str) -> Option<Kind> {
        let key: String = name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        Kind::ALL.into_iter().find(|k| {
            k.as_str().replace('-', "") == key || k.label().replace(' ', "").to_lowercase() == key
        })
    }

    /// The file a vault can put in its templates folder to replace this
    /// kind's outline: `Reports/Study guide.md` under `Templates/`.
    pub fn template_name(self) -> String {
        format!("{FOLDER}/{}.md", self.label())
    }

    fn instructions(self) -> &'static str {
        match self {
            Kind::Briefing => {
                "A briefing for someone who has not read these notes: the main points first, then the details that support them, then open questions. Plain, short sentences."
            }
            Kind::StudyGuide => {
                "A study guide: the key concepts, each explained in two or three sentences; ten short questions that check understanding, with answers; and a glossary of the terms the notes use."
            }
            Kind::Faq => {
                "An FAQ: the eight to twelve questions a reader would ask that these notes answer, each answered in a short paragraph. Leave out questions the notes do not answer."
            }
            Kind::Timeline => {
                "A timeline: the dated events in these notes, oldest first, one line each with its date, then a short list of the people or things involved. Use the dates the notes give; never guess one."
            }
            Kind::DataReport => {
                "A data report: what the numbers say. Check every number with run_view, then put the view in the report as a ```chart or ```base block so it stays live; describe what each shows in a sentence. Never type a number no tool returned."
            }
            Kind::LiteratureReview => {
                "A literature review: what the sources claim, grouped by theme; where they agree, where they disagree (cite both sides), how strong the evidence is, and what is missing. Cite sources with [@citekey] where they have one."
            }
        }
    }

    fn outline(self) -> &'static str {
        match self {
            Kind::Briefing => "## Summary\n\n## Key points\n\n## Details\n\n## Open questions\n",
            Kind::StudyGuide => "## Key concepts\n\n## Questions\n\n## Answers\n\n## Glossary\n",
            Kind::Faq => "## Questions\n\n### <question>\n<answer>\n",
            Kind::Timeline => "## Timeline\n\n- **<date>**: <event>\n\n## Who and what\n",
            Kind::DataReport => "## Summary\n\n## Figures\n\n## What the data says\n\n## Caveats\n",
            Kind::LiteratureReview => {
                "## Overview\n\n## Themes\n\n## Agreements and disagreements\n\n## Strength of evidence\n\n## Gaps\n"
            }
        }
    }
}

/// Which notes a report is written from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// These notes, by name, path or alias.
    Notes(Vec<String>),
    /// The notes in a folder and its subfolders.
    Folder(String),
    /// The notes with a tag (or a tag under it: `ml` takes `ml/vision`).
    Tag(String),
    /// The rows of a `.base` file's view (the first when `None`).
    Base {
        /// The `.base` file's vault path.
        path: String,
        /// The view's name.
        view: Option<String>,
    },
    /// The notes a search finds (Obsidian search syntax).
    Search(String),
}

/// Why a scope gives no notes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ScopeError(pub String);

impl Scope {
    /// The ways to pick notes, as a form offers them: `(name, hint)`.
    pub const FORMS: [(&'static str, &'static str); 5] = [
        ("folder", "Folder, e.g. Claims (empty: the whole vault)"),
        ("tag", "Tag, e.g. #ml"),
        (
            "base",
            "A .base file, e.g. Reading.base or Reading.base#Board",
        ),
        ("search", "Search, e.g. sleep tag:#review"),
        ("notes", "Note names, separated by commas"),
    ];

    /// A scope from a form's choice and text (see [`Scope::FORMS`]).
    pub fn from_form(form: &str, text: &str) -> Option<Scope> {
        let text = text.trim();
        Some(match form {
            "folder" => Scope::Folder(text.trim_matches('/').to_owned()),
            "tag" if !text.trim_start_matches('#').is_empty() => {
                Scope::Tag(text.trim_start_matches('#').to_owned())
            }
            "base" if !text.is_empty() => match text.split_once('#') {
                Some((p, v)) => Scope::Base {
                    path: p.trim().to_owned(),
                    view: Some(v.trim().to_owned()).filter(|v| !v.is_empty()),
                },
                None => Scope::Base {
                    path: text.to_owned(),
                    view: None,
                },
            },
            "search" if !text.is_empty() => Scope::Search(text.to_owned()),
            "notes" => {
                let names: Vec<String> = text
                    .split(',')
                    .map(|n| n.trim().to_owned())
                    .filter(|n| !n.is_empty())
                    .collect();
                if names.is_empty() {
                    return None;
                }
                Scope::Notes(names)
            }
            _ => return None,
        })
    }

    /// One line for the report's `scope:` property: `folder: Claims`.
    pub fn describe(&self) -> String {
        match self {
            Scope::Notes(n) => format!("notes: {}", n.join(", ")),
            Scope::Folder(f) => format!("folder: {}", f.trim_matches('/')),
            Scope::Tag(t) => format!("tag: #{}", t.trim_start_matches('#')),
            Scope::Base { path, view: None } => format!("base: {path}"),
            Scope::Base {
                path,
                view: Some(v),
            } => format!("base: {path} ({v})"),
            Scope::Search(q) => format!("search: {q}"),
        }
    }

    /// The notes in scope, in vault order, at most [`MAX_SOURCES`] (the
    /// count before the cut is returned too). Templates and reports are
    /// left out.
    pub fn resolve<'a>(
        &self,
        vault: &Vault,
        notes: &'a [Note],
        clock: &Clock,
    ) -> Result<(Vec<&'a Note>, usize), ScopeError> {
        let templates = format!("{}/", vault.templates_folder());
        let eligible = |n: &&Note| {
            !n.path.starts_with(&templates)
                && !n.path.starts_with(&format!("{FOLDER}/"))
                && !n
                    .note_type
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("Report"))
        };
        let found: Vec<&Note> = match self {
            Scope::Notes(names) => {
                let resolver = monk_vault::Resolver::new(notes);
                let mut out: Vec<&Note> = Vec::new();
                for name in names {
                    let key = name
                        .trim()
                        .trim_start_matches("[[")
                        .trim_end_matches("]]")
                        .trim_end_matches(".md");
                    let hit = notes
                        .iter()
                        .find(|n| n.path.trim_end_matches(".md") == key)
                        .or_else(|| match resolver.resolve(key) {
                            monk_vault::Target::Note(id) => notes.iter().find(|n| n.id == id),
                            monk_vault::Target::Missing(_) => None,
                        });
                    match hit {
                        Some(n) if !out.iter().any(|o| o.path == n.path) => out.push(n),
                        Some(_) => {}
                        None => return Err(ScopeError(format!("no note named {name:?}"))),
                    }
                }
                out
            }
            Scope::Folder(f) => {
                let f = f.trim_matches('/');
                let prefix = format!("{f}/");
                notes
                    .iter()
                    .filter(|n| f.is_empty() || n.path.starts_with(&prefix))
                    .filter(eligible)
                    .collect()
            }
            Scope::Tag(t) => {
                let t = t.trim().trim_start_matches('#').to_lowercase();
                notes
                    .iter()
                    .filter(|n| {
                        n.tags.iter().any(|x| {
                            let x = x.to_lowercase();
                            x == t || x.starts_with(&format!("{t}/"))
                        })
                    })
                    .filter(eligible)
                    .collect()
            }
            Scope::Base { path, view } => {
                let (text, _) = vault
                    .read_text(path)
                    .map_err(|e| ScopeError(format!("cannot read {path}: {e}")))?;
                let base = monk_vault::base::parse_base(&text)
                    .map_err(|e| ScopeError(format!("{path}: {e}")))?;
                let index = match view {
                    Some(v) => base
                        .views
                        .iter()
                        .position(|x| x.name.eq_ignore_ascii_case(v))
                        .ok_or_else(|| ScopeError(format!("{path} has no view {v:?}")))?,
                    None => 0,
                };
                let r = base
                    .run(index, notes, clock, None)
                    .map_err(|e| ScopeError(format!("{path}: {e}")))?;
                r.rows
                    .iter()
                    .filter_map(|row| notes.iter().find(|n| n.path == row.path))
                    .filter(eligible)
                    .collect()
            }
            Scope::Search(q) => {
                let expr = monk_vault::search::parse(q)
                    .map_err(|e| ScopeError(format!("bad search: {e}")))?;
                let root = vault.root().to_path_buf();
                let hits = monk_vault::search::search(&expr, notes, |n| {
                    std::fs::read_to_string(root.join(&n.path)).ok()
                });
                hits.iter()
                    .filter_map(|h| notes.iter().find(|n| n.path == h.path))
                    .filter(eligible)
                    .collect()
            }
        };
        if found.is_empty() {
            return Err(ScopeError(format!("no notes in {}", self.describe())));
        }
        let total = found.len();
        Ok((found.into_iter().take(MAX_SOURCES).collect(), total))
    }
}

/// A file name from free text: no path separators or characters other
/// systems refuse, at most 60 characters.
pub fn file_stem(text: &str, fallback: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut out = String::new();
    for w in cleaned.split_whitespace() {
        if out.chars().count() + w.chars().count() + 1 > 60 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    let out = out.trim_matches('.').trim().to_owned();
    if out.is_empty() {
        fallback.to_owned()
    } else {
        out
    }
}

/// The vault path a report titled `title` gets.
pub fn path_for(title: &str) -> String {
    format!("{FOLDER}/{}.md", file_stem(title, "Report"))
}

/// The outline for `kind`: the vault's `Templates/Reports/<Kind>.md`
/// (frontmatter left out) when there is one, else Monk's.
pub fn outline(vault: &Vault, kind: Kind) -> String {
    let path = format!("{}/{}", vault.templates_folder(), kind.template_name());
    match vault.read_text(&path) {
        Ok((text, _)) => {
            let body = monk_vault::parse_note(std::path::Path::new(&path), &text)
                .body
                .trim()
                .to_owned();
            if body.is_empty() {
                kind.outline().to_owned()
            } else {
                body
            }
        }
        Err(_) => kind.outline().to_owned(),
    }
}

/// The request that asks the agent for a report: the kind's instructions
/// and outline, the notes in scope, and Monk's digest of them.
pub fn compose(
    kind: Kind,
    title: &str,
    scope: &Scope,
    sources: &[&Note],
    total: usize,
    outline: &str,
) -> String {
    let digest = monk_vault::digest::Digest::of(sources.iter().copied()).to_text();
    let mut list = String::new();
    for n in sources {
        list.push_str(&format!("- [[{}]]", n.path.trim_end_matches(".md")));
        let file = n.path.rsplit('/').next().unwrap_or(&n.path);
        if n.title != file.trim_end_matches(".md") {
            list.push_str(&format!(" ({})", n.title));
        }
        if let Some(t) = &n.note_type {
            list.push_str(&format!(", {t}"));
        }
        list.push('\n');
    }
    let cut = if total > sources.len() {
        format!(
            " (the first {} of {total}; say in the report that it covers only these)",
            sources.len()
        )
    } else {
        String::new()
    };
    format!(
        "Write a {label} titled {title:?} from the notes below ({scope}){cut}.\n\n\
         {instructions}\n\n\
         Read the notes that matter with read_note before you write about them. Cite every \
         statement taken from a note with a wikilink to it ([[Path]], [[Path#Heading]] or \
         [[Path#^block]]) or a [@citekey]; only cite headings and blocks that exist. Then call \
         create_report once with title {title:?}, kind {kind:?}, scope {scope_q:?}, sources (the notes \
         you used, from this list), body (Markdown without frontmatter or title, following the \
         outline) and reason. Monk checks the citations; if it lists broken ones, fix them and \
         call create_report again. Then answer with one line saying the report waits for review.\n\n\
         Outline:\n{outline}\n\n\
         Notes in scope:\n{list}\n\
         Monk's digest of these notes (exact counts):\n{digest}",
        label = kind.label().to_lowercase(),
        instructions = kind.instructions(),
        kind = kind.as_str(),
        scope = scope.describe(),
        scope_q = scope.describe(),
    )
}

/// What [`check`] found in a report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportCheck {
    /// Its citations, resolved.
    pub citations: CitationCheck,
    /// `sources` that changed after `generated_at`: their paths.
    pub stale: Vec<String>,
    /// `sources` that lead nowhere, as written.
    pub missing: Vec<String>,
    /// `generated_at`, as written.
    pub generated_at: Option<String>,
}

/// The `sources` links of `note`, as written.
pub fn sources_of(note: &Note) -> Vec<String> {
    let link = |s: &str| {
        let s = s.trim();
        let s = s
            .strip_prefix("[[")
            .and_then(|s| s.strip_suffix("]]"))
            .unwrap_or(s);
        s.split(['|', '#']).next().unwrap_or(s).trim().to_owned()
    };
    match note.frontmatter.get("sources") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(link).collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => vec![link(s)],
        _ => Vec::new(),
    }
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect()
}

/// Whether `note` is a report.
pub fn is_report(note: &Note) -> bool {
    note.note_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("Report"))
}

/// Check a report: its citations against the vault, and which of its
/// `sources` changed since `generated_at` (local time, as Monk writes it).
pub fn check(note: &Note, notes: &[Note]) -> ReportCheck {
    let citations = citations::check(&note.body, notes);
    let generated_at = note
        .frontmatter
        .get("generated_at")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned());
    let resolver = monk_vault::Resolver::new(notes);
    let mut stale = Vec::new();
    let mut missing = Vec::new();
    for s in sources_of(note) {
        let found = match resolver.resolve(&s) {
            monk_vault::Target::Note(id) => notes.iter().find(|n| n.id == id),
            monk_vault::Target::Missing(_) => None,
        };
        let Some(source) = found else {
            missing.push(s);
            continue;
        };
        let changed = match (&generated_at, source.mtime) {
            (Some(at), Some(ms)) => DateTime::from_timestamp_millis(ms)
                .map(|t| {
                    t.with_timezone(&Local)
                        .format("%Y-%m-%dT%H:%M:%S")
                        .to_string()
                })
                .is_some_and(|m| m.as_str() > at.as_str()),
            _ => false,
        };
        if changed && !stale.contains(&source.path) {
            stale.push(source.path.clone());
        }
    }
    ReportCheck {
        citations,
        stale,
        missing,
        generated_at,
    }
}

/// The text of a report note: Monk's frontmatter, the title, the body.
pub fn render(
    title: &str,
    kind: Kind,
    scope: &str,
    sources: &[String],
    body: &str,
    now: &str,
) -> String {
    let q = |s: &str| Value::from(s).to_string();
    let mut out = format!(
        "---\ntype: Report\nkind: {}\ngenerated_at: {now}\ngenerator: monk agent\n",
        kind.as_str()
    );
    if !scope.trim().is_empty() {
        out.push_str(&format!("scope: {}\n", q(scope.trim())));
    }
    out.push_str("sources:\n");
    for s in sources {
        out.push_str(&format!(
            "  - {}\n",
            q(&format!("[[{}]]", s.trim_end_matches(".md")))
        ));
    }
    out.push_str("---\n\n");
    let body = body.trim();
    if !body.starts_with("# ") {
        out.push_str(&format!("# {}\n\n", title.trim()));
    }
    out.push_str(body);
    out.push('\n');
    out
}

/// Now, on the local wall clock, as `generated_at` is written.
pub fn now() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_vault::parse_note;
    use std::path::Path;

    #[test]
    fn kinds_parse_by_name_or_label() {
        assert_eq!(Kind::parse("study-guide"), Some(Kind::StudyGuide));
        assert_eq!(Kind::parse("Study guide"), Some(Kind::StudyGuide));
        assert_eq!(Kind::parse("FAQ"), Some(Kind::Faq));
        assert_eq!(
            Kind::parse("literature_review"),
            Some(Kind::LiteratureReview)
        );
        assert_eq!(Kind::parse("poem"), None);
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.as_str()), Some(k));
        }
    }

    #[test]
    fn a_report_renders_monks_frontmatter_and_checks_its_sources() {
        let text = render(
            "Sleep: a briefing",
            Kind::Briefing,
            "folder: Sources",
            &["Sources/Walker.md".into()],
            "Sleep matters [[Walker]].",
            "2026-01-01T09:00:00",
        );
        assert!(
            text.starts_with("---\ntype: Report\nkind: briefing\n"),
            "{text}"
        );
        assert!(
            text.contains("sources:\n  - \"[[Sources/Walker]]\"\n"),
            "{text}"
        );
        assert!(
            text.contains("\n# Sleep: a briefing\n\nSleep matters"),
            "{text}"
        );
        let report = parse_note(Path::new("Reports/Sleep a briefing.md"), &text);
        assert!(is_report(&report));
        assert_eq!(sources_of(&report), ["Sources/Walker"]);

        let mut walker = parse_note(Path::new("Sources/Walker.md"), "# Walker\n");
        // Changed long after the report: stale.
        walker.mtime = Some(4_102_444_800_000);
        let c = check(&report, &[walker.clone(), report.clone()]);
        assert!(c.citations.ok());
        assert_eq!(c.stale, ["Sources/Walker.md"]);
        assert!(c.missing.is_empty());
        walker.mtime = Some(0);
        assert!(check(&report, &[walker]).stale.is_empty());
        assert_eq!(check(&report, &[]).missing, ["Sources/Walker"]);
    }

    #[test]
    fn scopes_come_from_a_form() {
        assert_eq!(
            Scope::from_form("folder", "/Claims/"),
            Some(Scope::Folder("Claims".into()))
        );
        assert_eq!(
            Scope::from_form("tag", "#ml"),
            Some(Scope::Tag("ml".into()))
        );
        assert_eq!(Scope::from_form("tag", "#"), None);
        assert_eq!(
            Scope::from_form("base", "Reading.base#Board"),
            Some(Scope::Base {
                path: "Reading.base".into(),
                view: Some("Board".into())
            })
        );
        assert_eq!(
            Scope::from_form("notes", "A, B,"),
            Some(Scope::Notes(vec!["A".into(), "B".into()]))
        );
        assert_eq!(Scope::from_form("search", " "), None);
    }

    #[test]
    fn file_names_drop_what_paths_refuse() {
        assert_eq!(
            file_stem("What is [[Monk]]? / why", "A"),
            "What is Monk why"
        );
        assert_eq!(file_stem("???", "Answer"), "Answer");
        assert!(file_stem(&"word ".repeat(40), "A").chars().count() <= 60);
        assert_eq!(path_for("Q3: results"), "Reports/Q3 results.md");
    }
}
