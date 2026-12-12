//! Running a ` ```chart ` block (docs/adr/0031): its base form over the
//! scanned notes, or its Cypher on a **read-only** handle of the harness
//! graph. The CLI, the app, the agent's `run_view` and exports all run
//! blocks here, so a chart shows the same numbers everywhere.

use monk_core::Note;
use monk_vault::base::{BaseError, BaseResult, Clock};
use monk_vault::chart::{self, ChartBlock, ChartData};

use crate::{GraphError, Relate};

/// Why a chart block could not be run.
#[derive(Debug, thiserror::Error)]
pub enum ChartError {
    /// The block is not a chart Monk can read, or its filters failed.
    #[error(transparent)]
    Base(#[from] BaseError),
    /// The Cypher failed (a write in it is refused: the handle is read-only).
    #[error(transparent)]
    Graph(#[from] GraphError),
    /// A Cypher chart, with no harness graph to run it on.
    #[error("this chart runs Cypher and needs the harness graph (`relate` on PATH, `monk index`)")]
    NoGraph,
}

/// A run chart block.
#[derive(Debug, Clone)]
pub struct ChartRun {
    /// What to draw.
    pub data: ChartData,
    /// The base form's view result (rows, warnings); `None` for Cypher.
    pub base: Option<BaseResult>,
    /// Cypher rows past `max_rows` were left out.
    pub cut: bool,
}

/// Run `text`, a ` ```chart ` block. `this` is the note it sits in.
/// `graph` is used only for a Cypher block, always read-only, and at most
/// `max_rows` of its rows are charted.
pub fn run_block(
    text: &str,
    notes: &[Note],
    clock: &Clock,
    this: Option<&Note>,
    graph: Option<&Relate>,
    max_rows: usize,
) -> Result<ChartRun, ChartError> {
    match chart::parse_block(text)? {
        ChartBlock::Base(b) => {
            let r = b.run(0, notes, clock, this)?;
            let data = r
                .chart
                .as_deref()
                .cloned()
                .ok_or_else(|| BaseError::Shape("the block has no chart view".into()))?;
            Ok(ChartRun {
                data,
                base: Some(r),
                cut: false,
            })
        }
        ChartBlock::Cypher {
            cypher,
            params,
            spec,
        } => {
            let graph = graph.ok_or(ChartError::NoGraph)?.clone().read_only();
            let mut rows = graph.query(&cypher, &params)?;
            let cut = rows.len() > max_rows;
            rows.truncate(max_rows);
            Ok(ChartRun {
                data: chart::aggregate(&spec, &chart::cypher_rows(&rows)),
                base: None,
                cut,
            })
        }
    }
}

/// Whether a block runs Cypher (it then needs the graph, and a published
/// page never runs it).
pub fn is_cypher(text: &str) -> bool {
    matches!(chart::parse_block(text), Ok(ChartBlock::Cypher { .. }))
}
