//! The graph view: a piece of the harness graph, picked by a Cypher query
//! the user types (or one saved in `[queries]`), around a note or across
//! the vault, laid out by `monk_view::layout`. Queries run on a read-only
//! handle with a time limit: they are user-written.

use monk_graph::map::{self, MapFilter, MapOptions};
use monk_graph::queries;
use monk_view::layout::lay_out;

pub use monk_graph::map::NodeKind;
pub use monk_view::layout::{Laid, LaidEdge, LaidNode, SIZE};

use crate::{App, AppError};

/// The longest a graph view's queries may run.
const TIME_LIMIT: &str = "20s";

/// What the graph view shows: which notes, around which note, and how many.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphQuery {
    /// Empty: every note. Otherwise a statement returning note ids as
    /// `id`, or the name of a query in `[queries]`.
    pub query: String,
    /// The note (a vault path) to center on, `depth` links out; `None`:
    /// the best-connected notes of the vault.
    pub center: Option<String>,
    /// How many links out from `center` to go.
    pub depth: u32,
    /// Tags as nodes too.
    pub tags: bool,
    /// The most notes shown.
    pub limit: usize,
}

impl Default for GraphQuery {
    fn default() -> GraphQuery {
        GraphQuery {
            query: String::new(),
            center: None,
            depth: 2,
            tags: false,
            limit: 300,
        }
    }
}

impl App {
    /// The queries saved in `[queries]`, by name.
    pub fn saved_queries(&self) -> Vec<(String, String)> {
        self.config()
            .queries
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// The graph `q` asks for, laid out.
    pub fn graph_view(&self, q: &GraphQuery) -> Result<Laid, AppError> {
        let Some(relate) = &self.relate else {
            return Err(AppError::Invalid(
                "the graph view needs the `relate` program on PATH".into(),
            ));
        };
        let ro = relate.clone().read_only().with_timeout(TIME_LIMIT);
        let typed = q.query.trim();
        let query = match self.config().queries.get(typed) {
            Some(saved) => Some(saved.clone()),
            None if typed.is_empty() => None,
            None => Some(typed.to_owned()),
        };
        let opts = MapOptions {
            depth: q.depth,
            limit: q.limit.max(1),
            tags: q.tags,
            scope: map::scope(
                &ro,
                &MapFilter {
                    query,
                    ..MapFilter::default()
                },
            )?,
        };
        let g = match &q.center {
            Some(path) => {
                let name = path.strip_suffix(".md").unwrap_or(path);
                let id = queries::find_note(&ro, name)?
                    .ok_or_else(|| AppError::Invalid(format!("{path} is not in the graph yet")))?;
                map::neighborhood(&ro, &id, opts)?
                    .ok_or_else(|| AppError::Invalid(format!("{path} left the graph")))?
            }
            None => map::whole_vault(&ro, opts)?,
        };
        Ok(lay_out(&g))
    }
}
