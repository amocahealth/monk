//! Charts in the app (docs/adr/0031): a ` ```chart ` block run with its
//! note as `this` (Cypher on a read-only handle, capped like the agent's
//! queries), a base's chart view, and the SVG and data table the window
//! shows for either.

use monk_graph::chart::{ChartError, run_block};
use monk_vault::chart::{self, ChartData};
use monk_view::chart::Scheme;

use crate::research::Plan;
use crate::{App, AppError};

/// A chart ready to show.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartOut {
    /// The SVG, drawn for the page's light or dark mode.
    pub svg: String,
    /// What it shows, in words: alt text for the image.
    pub alt: String,
    /// The numbers behind it.
    pub data: ChartData,
    /// The numbers as a table: header, then rows ("Show data").
    pub table: (Vec<String>, Vec<Vec<String>>),
    /// Problems that did not stop it (formulas that failed on some note,
    /// rows left out).
    pub warnings: Vec<String>,
}

/// Draw `data` for a light page (`Some(false)`), a dark one
/// (`Some(true)`), or one that follows the system (`None`).
pub fn draw(data: &ChartData, dark: Option<bool>) -> ChartOut {
    let mut warnings = Vec::new();
    if data.skipped > 0 {
        warnings.push(format!(
            "{} of {} rows left out (no value to chart, or past the limit)",
            data.skipped, data.rows
        ));
    }
    ChartOut {
        svg: monk_view::chart::svg(data, &Scheme::from_mode(dark)),
        table: chart::table(data),
        alt: monk_view::chart::describe(data),
        data: data.clone(),
        warnings,
    }
}

/// What a chart is drawn for in the app's `mode`: light, dark, or the
/// system's (`None`).
pub fn dark_of(mode: crate::theme::Mode) -> Option<bool> {
    match mode {
        crate::theme::Mode::Light => Some(false),
        crate::theme::Mode::Dark => Some(true),
        crate::theme::Mode::System => None,
    }
}

impl From<ChartError> for AppError {
    fn from(e: ChartError) -> AppError {
        match e {
            ChartError::Base(b) => AppError::Base(b),
            ChartError::Graph(g) => AppError::Graph(g),
            other => AppError::Invalid(other.to_string()),
        }
    }
}

impl App {
    /// Run a ` ```chart ` block of the note at `path` (its saved version is
    /// `this`), drawn as [`draw`] does for `dark`.
    pub fn chart_block(
        &self,
        path: &str,
        yaml: &str,
        dark: Option<bool>,
    ) -> Result<ChartOut, AppError> {
        let notes = self.notes();
        let this = notes
            .iter()
            .find(|n| n.path == path)
            .cloned()
            .unwrap_or_else(|| monk_vault::parse_note(std::path::Path::new(path), ""));
        let agent = &self.config().agent;
        let graph = self.relate.as_ref().map(|r| {
            r.clone()
                .read_only()
                .with_timeout(format!("{}s", agent.query_timeout_secs))
        });
        let run = run_block(
            yaml,
            &notes,
            &crate::clock(),
            Some(&this),
            graph.as_ref(),
            agent.query_rows,
        )?;
        let mut out = draw(&run.data, dark);
        if let Some(b) = &run.base {
            out.warnings.extend(b.warnings.iter().cloned());
        }
        if run.cut {
            out.warnings.push(format!(
                "only the first {} rows were charted ([agent] query_rows)",
                agent.query_rows
            ));
        }
        Ok(out)
    }

    /// The vault's ` ```dataview ` blocks rewritten as ` ```base ` blocks,
    /// for review: nothing is written until [`App::apply_plan`]. With
    /// `keep`, each old query stays beside its block in a `%% %%` comment.
    pub fn plan_dataview(&self, keep: bool) -> Result<Plan, AppError> {
        let plan = self.vault.plan_dataview(&self.notes(), None, keep)?;
        let notes = plan
            .skipped
            .iter()
            .map(|s| format!("{}, line {}: left as it is: {}", s.path, s.line, s.reason))
            .collect();
        let summary = format!(
            "{} quer{} in {} note(s) become base views; {} left as they are",
            plan.converted,
            if plan.converted == 1 { "y" } else { "ies" },
            plan.patches.len(),
            plan.skipped.len()
        );
        let ops = plan
            .patches
            .into_iter()
            .map(|p| monk_vault::FileOp::Put {
                path: p.path,
                base_hash: Some(p.base_hash),
                content: p.new_text.into_bytes(),
            })
            .collect();
        Ok(self.plan_of("Convert Dataview queries".into(), summary, ops, notes))
    }

    /// The `block`th ` ```chart ` block (from 0) of the note at `path`,
    /// run as [`App::chart_block`] does.
    pub fn chart_in_note(
        &self,
        path: &str,
        block: usize,
        dark: Option<bool>,
    ) -> Result<ChartOut, AppError> {
        let (text, _) = self.vault.read_text(path)?;
        let blocks = monk_vault::fenced_blocks(&text, "chart");
        let yaml = blocks.get(block).ok_or_else(|| {
            AppError::Invalid(format!(
                "{path} has {} chart block(s); there is no block {}",
                blocks.len(),
                block + 1
            ))
        })?;
        self.chart_block(path, yaml, dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_reports_left_out_rows() {
        let data = ChartData {
            kind: chart::ChartKind::Bar,
            title: None,
            x_label: "k".into(),
            y_label: "count".into(),
            categories: vec!["a".into()],
            series: vec![chart::Series {
                name: "count".into(),
                values: vec![Some(2.0)],
            }],
            points: vec![],
            stats: vec![],
            events: vec![],
            rows: 3,
            skipped: 1,
        };
        let out = draw(&data, Some(true));
        assert!(out.svg.contains("<svg"));
        assert_eq!(out.table.1, [vec!["a", "2"]]);
        assert_eq!(out.warnings.len(), 1);
    }
}
