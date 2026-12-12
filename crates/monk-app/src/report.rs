//! Reports in the app (docs/reports.md): the New report dialog's
//! request and preview, and the banner on a report whose sources changed.
//! The agent writes the report with `create_report`, which the panel
//! shows for approval like any other write; nothing here writes a file.

pub use monk_agent::report::{Kind, ReportCheck, Scope};
pub use monk_publish::{Infographic, SourceRef, Tile};

use monk_agent::report;

use crate::{App, AppError, clock};

/// What the New report dialog sends to the agent, and shows first.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportRequest {
    /// The question for the agent panel.
    pub question: String,
    /// The notes in scope (vault paths), at most [`report::MAX_SOURCES`].
    pub sources: Vec<String>,
    /// How many notes the scope held before the cut.
    pub total: usize,
    /// Monk's digest of the sources, as text.
    pub digest: String,
    /// Where the report will go.
    pub path: String,
}

/// A report note's state, for its banner.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportStatus {
    /// Its kind, as written.
    pub kind: Option<String>,
    /// The check: broken citations, stale and missing sources.
    pub check: ReportCheck,
}

impl ReportStatus {
    /// One line for the banner: `2 sources changed since this report`,
    /// or `None` when there is nothing to say.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        let n = self.check.stale.len();
        if n > 0 {
            parts.push(format!(
                "{n} source{} changed since this report",
                if n == 1 { "" } else { "s" }
            ));
        }
        let m = self.check.missing.len();
        if m > 0 {
            parts.push(format!(
                "{m} source{} no longer found",
                if m == 1 { " is" } else { "s are" }
            ));
        }
        let b = self.check.citations.broken.len();
        if b > 0 {
            parts.push(format!(
                "{b} citation{} lead{} nowhere",
                if b == 1 { "" } else { "s" },
                if b == 1 { "s" } else { "" }
            ));
        }
        (!parts.is_empty()).then(|| parts.join("; "))
    }
}

impl App {
    /// The request for a `kind` report titled `title` (the kind's name
    /// when empty) over `scope`.
    pub fn report_request(
        &self,
        kind: Kind,
        title: &str,
        scope: &Scope,
    ) -> Result<ReportRequest, AppError> {
        let notes = self.notes();
        let (sources, total) = scope
            .resolve(&self.vault, &notes, &clock())
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        let title = match title.trim() {
            "" => format!("{}: {}", kind.label(), scope.describe()),
            t => t.to_owned(),
        };
        let outline = report::outline(&self.vault, kind);
        let question = report::compose(kind, &title, scope, &sources, total, &outline);
        Ok(ReportRequest {
            question,
            digest: monk_vault::digest::Digest::of(sources.iter().copied()).to_text(),
            sources: sources.iter().map(|n| n.path.clone()).collect(),
            total,
            path: report::path_for(&title),
        })
    }

    /// The state of the report at `path`; `None` if it is not a report.
    pub fn report_status(&self, path: &str) -> Option<ReportStatus> {
        let notes = self.notes();
        let note = notes.iter().find(|n| n.path == path)?;
        if !report::is_report(note) {
            return None;
        }
        Some(ReportStatus {
            kind: note
                .frontmatter
                .get("kind")
                .and_then(|k| k.as_str())
                .map(str::to_owned),
            check: report::check(note, &notes),
        })
    }

    /// The question that asks the agent to bring the report at `path` up
    /// to date, as an edit the user reviews.
    pub fn report_regenerate(&self, path: &str) -> Result<String, AppError> {
        let status = self
            .report_status(path)
            .ok_or_else(|| AppError::Invalid(format!("{path} is not a report")))?;
        let link = path.trim_end_matches(".md");
        let mut q =
            format!("Bring the report [[{link}]] up to date. Read it, then read its sources");
        if status.check.stale.is_empty() {
            q.push('.');
        } else {
            let changed: Vec<String> = status
                .check
                .stale
                .iter()
                .map(|p| format!("[[{}]]", p.trim_end_matches(".md")))
                .collect();
            q.push_str(&format!(
                "; these changed since it was written: {}.",
                changed.join(", ")
            ));
        }
        if !status.check.citations.broken.is_empty() {
            let broken: Vec<&str> = status
                .check
                .citations
                .broken
                .iter()
                .map(|b| b.text.as_str())
                .collect();
            q.push_str(&format!(
                " Fix or remove these citations, which lead nowhere: {}.",
                broken.join(", ")
            ));
        }
        q.push_str(&format!(
            " Keep its outline and kind{}. Propose the changes with propose_edit, setting generated_at to {}; cite every statement as before.",
            status
                .kind
                .as_deref()
                .map(|k| format!(" ({k})"))
                .unwrap_or_default(),
            report::now()
        ));
        Ok(q)
    }
}

impl App {
    /// What the infographic of the note at `path` shows, for the app's
    /// Infographic view: the same as the exported page.
    pub fn infographic(&self, path: &str) -> Result<monk_publish::Infographic, AppError> {
        let notes = self.notes();
        let note = notes
            .iter()
            .find(|n| n.path == path)
            .ok_or_else(|| AppError::Invalid(format!("no note {path}")))?;
        let graph = self.relate.as_ref().map(|r| r.clone().read_only());
        let opts = monk_publish::ExportOptions {
            graph: graph.as_ref(),
            clock: Some(clock()),
        };
        monk_publish::infographic(&notes, &note.id, &opts)
            .map_err(|e| AppError::Invalid(e.to_string()))
    }

    /// Write the note at `path` as an infographic page in
    /// `.monk/exports/` (printed to PDF with `pdf`, which needs a
    /// Chromium-family browser) and return the file.
    pub fn export_infographic(
        &self,
        path: &str,
        pdf: bool,
    ) -> Result<std::path::PathBuf, AppError> {
        let notes = self.notes();
        let note = notes
            .iter()
            .find(|n| n.path == path)
            .ok_or_else(|| AppError::Invalid(format!("no note {path}")))?;
        let graph = self.relate.as_ref().map(|r| r.clone().read_only());
        let opts = monk_publish::ExportOptions {
            graph: graph.as_ref(),
            clock: Some(clock()),
        };
        let html = monk_publish::export_infographic(&self.vault, &notes, &note.id, &opts)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        let dir = self.root().join(monk_core::MONK_DIR).join("exports");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Invalid(e.to_string()))?;
        let stem = report::file_stem(&note.title, "report").replace(' ', "-");
        let page = dir.join(format!("{stem}.infographic.html"));
        std::fs::write(&page, &html).map_err(|e| AppError::Invalid(e.to_string()))?;
        if !pdf {
            return Ok(page);
        }
        let out = dir.join(format!("{stem}.infographic.pdf"));
        monk_publish::print_pdf(&page, &out).map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok(out)
    }
}
