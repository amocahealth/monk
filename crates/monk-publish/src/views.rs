//! ` ```base ` and ` ```chart ` blocks on an exported or published page
//! (docs/adr/0031): run when the page is made, shown as a table or a chart
//! image "as of" that day, since pages run no queries.
//!
//! A published site runs them over the **published notes only**, so a row
//! or a label never names a note that is not published, and never runs a
//! Cypher chart (the graph knows every note). An exported note may read
//! every note, and the graph when the caller hands one over.

use monk_core::Note;
use monk_graph::Relate;
use monk_vault::base::{BaseResult, Clock, parse_base};
use monk_vault::chart::{ChartData, format_number, table};
use monk_view::chart::{Palette, Scheme};

use crate::html::escape;

/// Rows a Cypher chart reads at most on a page.
const MAX_ROWS: usize = 1000;

/// What a page's views may read.
pub(crate) struct Views<'a> {
    /// The notes rows come from: published notes on a site, all in an export.
    pub notes: &'a [Note],
    /// The note the block sits in.
    pub this: &'a Note,
    /// The day the page is made.
    pub clock: Clock,
    /// The harness graph, for Cypher charts (exports only).
    pub graph: Option<&'a Relate>,
}

/// Today and now, in UTC, for a page made without a clock given.
pub(crate) fn now() -> Clock {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    Clock {
        today: monk_vault::expr::date_string(ms),
        now_ms: ms,
    }
}

/// What a block became.
pub(crate) enum Shown {
    /// A table, ready HTML.
    Table(String),
    /// A chart to draw as an image.
    Chart(ChartData),
}

impl Views<'_> {
    /// Run a ` ```base ` (`lang` `base`) or ` ```chart ` block; `None` when
    /// it cannot run here (then it shows as code).
    pub(crate) fn run(&self, lang: &str, code: &str) -> Option<Shown> {
        match lang {
            "chart" => {
                if self.graph.is_none() && monk_graph::chart::is_cypher(code) {
                    return None;
                }
                let run = monk_graph::chart::run_block(
                    code,
                    self.notes,
                    &self.clock,
                    Some(self.this),
                    self.graph,
                    MAX_ROWS,
                )
                .ok()?;
                Some(Shown::Chart(run.data))
            }
            "base" => {
                let r = parse_base(code)
                    .ok()?
                    .run(0, self.notes, &self.clock, Some(self.this))
                    .ok()?;
                Some(match r.chart {
                    Some(data) => Shown::Chart(*data),
                    None => Shown::Table(base_table(&r, &self.clock.today)),
                })
            }
            _ => None,
        }
    }
}

/// A chart as an SVG document, in the page's light colours.
pub(crate) fn chart_svg(data: &ChartData) -> String {
    monk_view::chart::svg(data, &Scheme::Fixed(Palette::light()))
}

/// The figure around a chart image at `src`: alt text, the day, and the
/// numbers in a table for print and screen readers.
pub(crate) fn chart_figure(data: &ChartData, src: &str, today: &str) -> String {
    let (head, rows) = table(data);
    let mut out = format!(
        "<figure class=\"chart\"><img src=\"{}\" alt=\"{}\">\n<figcaption>As of {}</figcaption>\n\
         <details><summary>Data</summary><div class=\"table\"><table><thead><tr>",
        escape(src),
        escape(&monk_view::chart::describe(data)),
        escape(today)
    );
    for h in &head {
        out.push_str(&format!("<th>{}</th>", escape(h)));
    }
    out.push_str("</tr></thead><tbody>\n");
    for r in &rows {
        out.push_str("<tr>");
        for c in r {
            out.push_str(&format!("<td>{}</td>", escape(c)));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody></table></div></details></figure>\n");
    out
}

fn cell(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => {
            monk_vault::chart::value_text(v).unwrap_or_else(|| s.clone())
        }
        serde_json::Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), format_number),
        serde_json::Value::Bool(b) => if *b { "yes" } else { "no" }.to_owned(),
        serde_json::Value::Array(a) => a.iter().map(cell).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// A base view's rows as a table (names as text: links to other notes
/// are not followed from a view).
fn base_table(r: &BaseResult, today: &str) -> String {
    let mut out = String::from("<div class=\"table base-view\"><table><thead><tr>");
    for c in &r.columns {
        out.push_str(&format!("<th>{}</th>", escape(&c.label)));
    }
    out.push_str("</tr></thead><tbody>\n");
    for row in &r.rows {
        out.push_str("<tr>");
        for c in &r.columns {
            // A note's name is its title, as in the app.
            let v = if c.key == "file.name" {
                row.title.clone()
            } else {
                row.values.get(&c.key).map(cell).unwrap_or_default()
            };
            out.push_str(&format!("<td>{}</td>", escape(&v)));
        }
        out.push_str("</tr>\n");
    }
    out.push_str(&format!(
        "</tbody></table><p class=\"as-of\">{} of {} rows, as of {}</p></div>\n",
        r.rows.len(),
        r.total,
        escape(today)
    ));
    out
}
