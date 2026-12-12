//! Charts (docs/adr/0031): a Monk-only base view kind, `type: chart`, and
//! ` ```chart ` blocks in notes. Both name a [`ChartSpec`]; rows from a base
//! view or from a read-only Cypher query go through [`aggregate`], the one
//! place rows become chart data. `monk-view` draws the result as SVG.
//!
//! Keys: `chart` (`bar`, `stacked`, `line`, `area`, `pie`, `donut`,
//! `scatter`, `stat`, `timeline`), `x`, `y` (a property, or `count`),
//! `agg` (`count`, `sum`, `avg`, `min`, `max`), `series`, `bins` (`day`,
//! `week`, `month`, `year`, for a date `x`), `sort` (`x` or `value`),
//! `limit` (categories, not rows), `label` (timeline and scatter), `stats`
//! (stat tiles) and `title`. A value Monk does not know is an error, never
//! a guess, so a chart never shows numbers from a misread spec.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::{Map, Value};
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

use crate::base::{self, Base, BaseError, View};
use crate::expr;

/// The most series a chart keeps; the rest merge into `Other` (counts and
/// sums) or are left out.
pub const MAX_SERIES: usize = 8;
/// Pie and donut slices kept when the spec sets no `limit`.
pub const PIE_SLICES: usize = 8;
/// Date buckets filled in between the first and last, at most.
const MAX_FILLED: usize = 500;

/// How a chart draws its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    /// Bars side by side, one per series.
    Bar,
    /// Bars stacked by series.
    Stacked,
    /// One line per series.
    Line,
    /// Filled lines.
    Area,
    /// A pie of the first series.
    Pie,
    /// A pie with a hole.
    Donut,
    /// Points by two numbers.
    Scatter,
    /// Number tiles.
    Stat,
    /// Dated events in order.
    Timeline,
}

impl ChartKind {
    /// The kind as a chart block writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            ChartKind::Bar => "bar",
            ChartKind::Stacked => "stacked",
            ChartKind::Line => "line",
            ChartKind::Area => "area",
            ChartKind::Pie => "pie",
            ChartKind::Donut => "donut",
            ChartKind::Scatter => "scatter",
            ChartKind::Stat => "stat",
            ChartKind::Timeline => "timeline",
        }
    }

    fn parse(s: &str) -> Result<ChartKind, BaseError> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "bar" | "bars" | "column" => ChartKind::Bar,
            "stacked" | "stacked-bar" => ChartKind::Stacked,
            "line" => ChartKind::Line,
            "area" => ChartKind::Area,
            "pie" => ChartKind::Pie,
            "donut" | "doughnut" => ChartKind::Donut,
            "scatter" => ChartKind::Scatter,
            "stat" | "stats" => ChartKind::Stat,
            "timeline" => ChartKind::Timeline,
            other => {
                return Err(shape(format!(
                    "no chart kind {other:?} (bar, stacked, line, area, pie, donut, scatter, stat, timeline)"
                )));
            }
        })
    }

    /// The kind's name as written in a spec.
    pub fn name(self) -> &'static str {
        match self {
            ChartKind::Bar => "bar",
            ChartKind::Stacked => "stacked",
            ChartKind::Line => "line",
            ChartKind::Area => "area",
            ChartKind::Pie => "pie",
            ChartKind::Donut => "donut",
            ChartKind::Scatter => "scatter",
            ChartKind::Stat => "stat",
            ChartKind::Timeline => "timeline",
        }
    }

    fn is_pie(self) -> bool {
        matches!(self, ChartKind::Pie | ChartKind::Donut)
    }
}

/// How the rows in one category become one number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Agg {
    /// How many rows (with a `y`, how many have a value in it).
    Count,
    /// The total of `y`.
    Sum,
    /// The mean of `y`.
    Avg,
    /// The smallest `y`.
    Min,
    /// The largest `y`.
    Max,
}

impl Agg {
    fn parse(s: &str) -> Result<Agg, BaseError> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "count" => Agg::Count,
            "sum" | "total" => Agg::Sum,
            "avg" | "average" | "mean" => Agg::Avg,
            "min" => Agg::Min,
            "max" => Agg::Max,
            other => {
                return Err(shape(format!(
                    "no aggregate {other:?} (count, sum, avg, min, max)"
                )));
            }
        })
    }

    /// Whether categories can be merged by adding their numbers.
    fn adds(self) -> bool {
        matches!(self, Agg::Count | Agg::Sum)
    }
}

/// Date buckets for a date `x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bin {
    /// `YYYY-MM-DD`.
    Day,
    /// The week's Monday, `YYYY-MM-DD`.
    Week,
    /// `YYYY-MM`.
    Month,
    /// `YYYY`.
    Year,
}

impl Bin {
    fn parse(s: &str) -> Result<Bin, BaseError> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "day" | "days" => Bin::Day,
            "week" | "weeks" => Bin::Week,
            "month" | "months" => Bin::Month,
            "year" | "years" => Bin::Year,
            other => {
                return Err(shape(format!(
                    "no date bin {other:?} (day, week, month, year)"
                )));
            }
        })
    }
}

/// The category order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    /// By the category itself: numbers and dates ascending, else A to Z.
    X,
    /// Largest total first.
    Value,
}

/// One stat tile.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatSpec {
    /// The tile's caption.
    pub label: String,
    /// The property, or `None` to count rows.
    pub y: Option<String>,
    /// How the rows become the number.
    pub agg: Agg,
}

/// What a chart shows, as written in its view or block.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartSpec {
    /// How it is drawn.
    pub kind: ChartKind,
    /// A heading over the chart.
    pub title: Option<String>,
    /// The category (or, for a scatter, the horizontal number).
    pub x: Option<String>,
    /// The number; `None` counts rows.
    pub y: Option<String>,
    /// How rows in one category become one number.
    pub agg: Agg,
    /// Splits each category by this property's value.
    pub series: Option<String>,
    /// Buckets for a date `x`.
    pub bins: Option<Bin>,
    /// Category order; `None` picks one from the data.
    pub sort: Option<SortBy>,
    /// Most categories (events, points) shown.
    pub limit: Option<usize>,
    /// The text of an event or point.
    pub label: Option<String>,
    /// Stat tiles.
    pub stats: Vec<StatSpec>,
}

fn shape(msg: impl Into<String>) -> BaseError {
    BaseError::Shape(msg.into())
}

fn text_of(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

impl ChartSpec {
    /// Read the chart keys of a view or block. With `canonical`, property
    /// names become a base's keys (`year` → `note.year`); Cypher columns
    /// keep their names.
    pub fn from_yaml(y: &Yaml, canonical: bool) -> Result<ChartSpec, BaseError> {
        let key = |name: &str| -> Option<String> {
            let k = text_of(&y[name])?;
            let k = k.trim();
            if k.is_empty() {
                return None;
            }
            Some(if canonical {
                base::canonical(k)
            } else {
                k.to_owned()
            })
        };
        let kind = match text_of(&y["chart"]) {
            Some(k) => ChartKind::parse(&k)?,
            None => ChartKind::Bar,
        };
        let mut y_key = text_of(&y["y"]).filter(|s| !s.trim().is_empty());
        let mut agg = match text_of(&y["agg"]) {
            Some(a) => Some(Agg::parse(&a)?),
            None => None,
        };
        if y_key
            .as_deref()
            .is_some_and(|k| k.trim().eq_ignore_ascii_case("count"))
        {
            y_key = None;
            agg.get_or_insert(Agg::Count);
        }
        let y_key = y_key.map(|k| {
            if canonical {
                base::canonical(&k)
            } else {
                k.trim().to_owned()
            }
        });
        // A number with no aggregate is summed; nothing to add up is a count.
        let agg = agg.unwrap_or(if y_key.is_some() && kind != ChartKind::Scatter {
            Agg::Sum
        } else {
            Agg::Count
        });
        let limit = match &y["limit"] {
            Yaml::Integer(n) if *n > 0 => Some(*n as usize),
            Yaml::BadValue | Yaml::Null => None,
            other => {
                return Err(shape(format!(
                    "limit must be a positive number, not {other:?}"
                )));
            }
        };
        let mut stats = Vec::new();
        if let Yaml::Array(items) = &y["stats"] {
            for item in items {
                let label = text_of(&item["label"])
                    .ok_or_else(|| shape("each of `stats` needs a `label`"))?;
                let mut sy = text_of(&item["y"]).filter(|s| !s.trim().is_empty());
                let mut sagg = match text_of(&item["agg"]) {
                    Some(a) => Some(Agg::parse(&a)?),
                    None => None,
                };
                if sy
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("count"))
                {
                    sy = None;
                    sagg.get_or_insert(Agg::Count);
                }
                let sagg = sagg.unwrap_or(if sy.is_some() { Agg::Sum } else { Agg::Count });
                if sy.is_none() && sagg != Agg::Count {
                    return Err(shape(format!("stat {label:?}: `{sagg:?}` needs a `y`")));
                }
                stats.push(StatSpec {
                    label,
                    y: sy.map(|k| if canonical { base::canonical(&k) } else { k }),
                    agg: sagg,
                });
            }
        }
        let spec = ChartSpec {
            kind,
            title: text_of(&y["title"]),
            x: key("x"),
            y: y_key,
            agg,
            series: key("series"),
            bins: match text_of(&y["bins"]) {
                Some(b) => Some(Bin::parse(&b)?),
                None => None,
            },
            sort: match text_of(&y["sort"]).as_deref().map(str::trim) {
                None => None,
                Some("x" | "label" | "category") => Some(SortBy::X),
                Some("value" | "y") => Some(SortBy::Value),
                // A base view's own `sort` is a list of mappings.
                Some(_) if !matches!(y["sort"], Yaml::String(_)) => None,
                Some(other) => {
                    return Err(shape(format!("sort must be x or value, not {other:?}")));
                }
            },
            limit,
            label: key("label"),
            stats,
        };
        spec.check()?;
        Ok(spec)
    }

    fn check(&self) -> Result<(), BaseError> {
        let kind = self.kind.name();
        match self.kind {
            ChartKind::Stat => {}
            ChartKind::Scatter => {
                if self.x.is_none() || self.y.is_none() {
                    return Err(shape("a scatter chart needs `x` and `y`"));
                }
            }
            _ => {
                if self.x.is_none() {
                    return Err(shape(format!("a {kind} chart needs `x`")));
                }
            }
        }
        if self.y.is_none() && self.agg != Agg::Count && self.kind != ChartKind::Stat {
            return Err(shape(
                format!("`agg: {:?}` needs a `y`", self.agg).to_lowercase(),
            ));
        }
        if self.kind.is_pie() && self.series.is_some() {
            return Err(shape(format!("a {kind} chart has no `series`")));
        }
        Ok(())
    }

    /// The keys a row needs for this chart.
    pub fn keys(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let stat_keys = self.stats.iter().filter_map(|s| s.y.clone());
        for k in [&self.x, &self.series, &self.y, &self.label]
            .into_iter()
            .flatten()
            .cloned()
            .chain(stat_keys)
        {
            if !out.contains(&k) {
                out.push(k);
            }
        }
        out
    }
}

/// A ` ```chart ` block: a one-view base over notes, or a Cypher query.
#[derive(Debug, Clone)]
pub enum ChartBlock {
    /// Filters and formulas like a base, with one chart view.
    Base(Base),
    /// A read-only Cypher query; each returned row is a chart row, keyed
    /// by column name.
    Cypher {
        /// The statement.
        cypher: String,
        /// Its `$parameters`.
        params: Map<String, Value>,
        /// What to draw from the rows.
        spec: ChartSpec,
    },
}

/// The keys of a chart block that belong to its chart, not its base.
const CHART_KEYS: &[&str] = &[
    "chart", "x", "y", "agg", "series", "bins", "sort", "limit", "label", "stats", "title",
];

/// A ` ```chart ` block as the text of a `.base` file: its filters and
/// formulas stay at the top, its chart keys become one `type: chart`
/// view. A `cypher:` chart has no base form.
pub fn block_to_base(text: &str) -> Result<String, BaseError> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| BaseError::Yaml(e.to_string()))?;
    let Some(Yaml::Hash(h)) = docs.into_iter().next() else {
        return Err(shape("a chart block is a YAML mapping"));
    };
    if h.contains_key(&Yaml::String("cypher".into())) {
        return Err(shape(
            "a cypher chart has no .base form; keep it as a ```chart block",
        ));
    }
    let mut top = yaml_rust2::yaml::Hash::new();
    let mut view = yaml_rust2::yaml::Hash::new();
    view.insert(Yaml::String("type".into()), Yaml::String("chart".into()));
    let title = h
        .get(&Yaml::String("title".into()))
        .and_then(text_of)
        .unwrap_or_else(|| "Chart".into());
    view.insert(Yaml::String("name".into()), Yaml::String(title));
    for (k, v) in h {
        if k.as_str().is_some_and(|k| CHART_KEYS.contains(&k)) {
            view.insert(k, v);
        } else {
            top.insert(k, v);
        }
    }
    top.insert(
        Yaml::String("views".into()),
        Yaml::Array(vec![Yaml::Hash(view)]),
    );
    let mut out = String::new();
    YamlEmitter::new(&mut out)
        .dump(&Yaml::Hash(top))
        .map_err(|e| BaseError::Yaml(e.to_string()))?;
    let out = out.strip_prefix("---\n").unwrap_or(&out).to_owned() + "\n";
    base::parse_base(&out)?;
    Ok(out)
}

/// Parse a ` ```chart ` block.
pub fn parse_block(text: &str) -> Result<ChartBlock, BaseError> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| BaseError::Yaml(e.to_string()))?;
    let doc = docs.into_iter().next().unwrap_or(Yaml::Null);
    if !matches!(doc, Yaml::Hash(_)) {
        return Err(shape("a chart block is a YAML mapping"));
    }
    if let Some(cypher) = text_of(&doc["cypher"]) {
        let params = match base::yaml_to_json(&doc["params"]) {
            Value::Object(m) => m,
            Value::Null => Map::new(),
            _ => return Err(shape("`params` is a mapping of names to values")),
        };
        let mut spec = ChartSpec::from_yaml(&doc, false)?;
        if spec.kind == ChartKind::Timeline && spec.label.is_none() {
            spec.label = Some("title".into());
        }
        return Ok(ChartBlock::Cypher {
            cypher,
            params,
            spec,
        });
    }
    let mut b = base::parse_base(text)?;
    let mut spec = ChartSpec::from_yaml(&doc, true)?;
    default_label(&mut spec);
    let view = View {
        kind: "chart".into(),
        name: spec.title.clone().unwrap_or_else(|| "Chart".into()),
        filters: None,
        order: Vec::new(),
        sort: Vec::new(),
        group_by: None,
        group_order: None,
        limit: None,
        image: None,
        date: None,
        summaries: Vec::new(),
        chart: Some(spec),
    };
    b.views = vec![view];
    Ok(ChartBlock::Base(b))
}

/// Timelines and scatters over notes name each event by its note.
pub(crate) fn default_label(spec: &mut ChartSpec) {
    if matches!(spec.kind, ChartKind::Timeline | ChartKind::Scatter) && spec.label.is_none() {
        spec.label = Some("file.basename".into());
    }
}

// ------------------------------------------------------------ the data

/// One series: a number per category (`None` where it has no rows).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Series {
    /// The series' value as text; the y label when there is one series.
    pub name: String,
    /// Aligned with [`ChartData::categories`].
    pub values: Vec<Option<f64>>,
}

/// One scatter point.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    /// Horizontal number.
    pub x: f64,
    /// Vertical number.
    pub y: f64,
    /// The row's label.
    pub label: String,
    /// Index into [`ChartData::series`] names.
    pub series: usize,
}

/// One stat tile, computed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stat {
    /// Caption.
    pub label: String,
    /// The number; `None` when no row had one.
    pub value: Option<f64>,
}

/// One timeline event.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The row's label.
    pub label: String,
    /// Index into [`ChartData::series`] names.
    pub series: usize,
}

/// What [`aggregate`] gives: everything a renderer needs, nothing more.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartData {
    /// How to draw it.
    pub kind: ChartKind,
    /// Heading.
    pub title: Option<String>,
    /// Caption of the category axis.
    pub x_label: String,
    /// Caption of the number axis.
    pub y_label: String,
    /// Category labels in order.
    pub categories: Vec<String>,
    /// Bars, lines or slices; for scatters and timelines only the names.
    pub series: Vec<Series>,
    /// Scatter points.
    pub points: Vec<Point>,
    /// Stat tiles.
    pub stats: Vec<Stat>,
    /// Timeline events, earliest first.
    pub events: Vec<Event>,
    /// Rows read.
    pub rows: usize,
    /// Rows left out: no category, no number, or past `limit`.
    pub skipped: usize,
}

impl ChartData {
    /// Whether there is anything to draw.
    pub fn is_empty(&self) -> bool {
        match self.kind {
            ChartKind::Stat => self.stats.is_empty(),
            ChartKind::Scatter => self.points.is_empty(),
            ChartKind::Timeline => self.events.is_empty(),
            _ => self.categories.is_empty(),
        }
    }
}

/// `note.year` → `year`; other keys as they are.
pub fn key_label(key: &str) -> String {
    match key.split_once('.') {
        Some(("note", rest)) => rest.to_owned(),
        Some(("file", "name")) => "name".into(),
        _ => key.to_owned(),
    }
}

/// A value as a number: numbers, and text that reads as one.
pub fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    }
}

/// `[[Folder/Note|Shown]]` → `Shown`, `[[Folder/Note]]` → `Note`.
fn link_text(s: &str) -> String {
    let t = s.trim();
    if let Some(inner) = t.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")) {
        if let Some((_, shown)) = inner.split_once('|') {
            return shown.trim().to_owned();
        }
        let target = inner.split('#').next().unwrap_or(inner);
        return target
            .rsplit('/')
            .next()
            .unwrap_or(target)
            .trim()
            .to_owned();
    }
    t.to_owned()
}

/// The text a value is shown as. Numbers print without a needless `.0`.
pub fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) => Some(link_text(s)),
        Value::Number(n) => Some(match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            _ => n.to_string(),
        }),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(_) | Value::Object(_) => Some(v.to_string()),
    }
}

/// The categories a value falls in: one per list item, its date bucket
/// with `bins`, none when empty.
fn categories_of(v: &Value, bins: Option<Bin>) -> Vec<String> {
    match v {
        Value::Array(items) => items.iter().flat_map(|i| categories_of(i, bins)).collect(),
        other => {
            let Some(text) = value_text(other) else {
                return Vec::new();
            };
            match bins {
                Some(b) => match bucket(&text, b) {
                    Some(k) => vec![k],
                    None => Vec::new(),
                },
                None => vec![text],
            }
        }
    }
}

fn bucket(text: &str, bin: Bin) -> Option<String> {
    let ms = match expr::parse_date(text) {
        Some(ms) => ms,
        // A bare year (`2019`) is a date too, for year bins.
        None if bin == Bin::Year => {
            let y: i64 = text.trim().parse().ok()?;
            return (0..10_000).contains(&y).then(|| format!("{y:04}"));
        }
        None => return None,
    };
    let day = expr::date_string(ms);
    Some(match bin {
        Bin::Day => day,
        Bin::Month => day[..7].to_owned(),
        Bin::Year => day[..4].to_owned(),
        Bin::Week => {
            let days = ms.div_euclid(86_400_000);
            // 1970-01-01 was a Thursday; Monday is 3 days before it.
            let monday = days - (days + 3).rem_euclid(7);
            expr::date_string(monday * 86_400_000)
        }
    })
}

/// The bucket after `key`.
fn next_bucket(key: &str, bin: Bin) -> Option<String> {
    match bin {
        Bin::Year => Some(format!("{:04}", key.parse::<i64>().ok()? + 1)),
        Bin::Month => {
            let y: i64 = key.get(0..4)?.parse().ok()?;
            let m: i64 = key.get(5..7)?.parse().ok()?;
            let (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            Some(format!("{y:04}-{m:02}"))
        }
        Bin::Day | Bin::Week => {
            let step = if bin == Bin::Day { 1 } else { 7 };
            let ms = expr::parse_date(key)?;
            Some(expr::date_string(ms + step * 86_400_000))
        }
    }
}

/// Numbers by value, else text A to Z (case ignored).
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        _ => a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)),
    }
}

#[derive(Debug, Clone, Default)]
struct Acc {
    rows: usize,
    n: usize,
    sum: f64,
    min: Option<f64>,
    max: Option<f64>,
}

impl Acc {
    fn add(&mut self, y: Option<f64>) {
        self.rows += 1;
        if let Some(y) = y {
            self.n += 1;
            self.sum += y;
            self.min = Some(self.min.map_or(y, |m| m.min(y)));
            self.max = Some(self.max.map_or(y, |m| m.max(y)));
        }
    }

    fn merge(&mut self, o: &Acc) {
        self.rows += o.rows;
        self.n += o.n;
        self.sum += o.sum;
        self.min = match (self.min, o.min) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.max = match (self.max, o.max) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }

    fn value(&self, agg: Agg, counts_rows: bool) -> Option<f64> {
        match agg {
            Agg::Count if counts_rows => Some(self.rows as f64),
            Agg::Count => Some(self.n as f64),
            Agg::Sum => (self.n > 0).then_some(self.sum),
            Agg::Avg => (self.n > 0).then_some(self.sum / self.n as f64),
            Agg::Min => self.min,
            Agg::Max => self.max,
        }
    }
}

/// Turn rows (property or column → value) into chart data.
pub fn aggregate(spec: &ChartSpec, rows: &[&Map<String, Value>]) -> ChartData {
    let y_label = match (&spec.y, spec.agg) {
        (None, _) => "count".to_owned(),
        (Some(y), Agg::Count) => format!("count of {}", key_label(y)),
        (Some(y), Agg::Sum) => key_label(y),
        (Some(y), Agg::Avg) => format!("average {}", key_label(y)),
        (Some(y), Agg::Min) => format!("lowest {}", key_label(y)),
        (Some(y), Agg::Max) => format!("highest {}", key_label(y)),
    };
    let mut data = ChartData {
        kind: spec.kind,
        title: spec.title.clone(),
        x_label: spec.x.as_deref().map(key_label).unwrap_or_default(),
        y_label,
        categories: Vec::new(),
        series: Vec::new(),
        points: Vec::new(),
        stats: Vec::new(),
        events: Vec::new(),
        rows: rows.len(),
        skipped: 0,
    };
    let get = |row: &Map<String, Value>, key: &Option<String>| -> Value {
        key.as_ref()
            .and_then(|k| row.get(k))
            .cloned()
            .unwrap_or(Value::Null)
    };
    match spec.kind {
        ChartKind::Stat => {
            let tiles: Vec<StatSpec> = if spec.stats.is_empty() {
                vec![StatSpec {
                    label: spec.title.clone().unwrap_or_else(|| data.y_label.clone()),
                    y: spec.y.clone(),
                    agg: spec.agg,
                }]
            } else {
                spec.stats.clone()
            };
            for t in tiles {
                let mut acc = Acc::default();
                for row in rows {
                    acc.add(t.y.as_ref().and_then(|k| row.get(k)).and_then(number));
                }
                data.stats.push(Stat {
                    label: t.label,
                    value: acc.value(t.agg, t.y.is_none()),
                });
            }
        }
        ChartKind::Scatter => {
            let mut names: Vec<String> = Vec::new();
            for row in rows {
                let (Some(x), Some(y)) = (number(&get(row, &spec.x)), number(&get(row, &spec.y)))
                else {
                    data.skipped += 1;
                    continue;
                };
                let name = categories_of(&get(row, &spec.series), None)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                let series = index_of(&mut names, name);
                data.points.push(Point {
                    x,
                    y,
                    label: value_text(&get(row, &spec.label)).unwrap_or_default(),
                    series,
                });
            }
            if let Some(n) = spec.limit
                && data.points.len() > n
            {
                data.skipped += data.points.len() - n;
                data.points.truncate(n);
            }
            data.series = series_names(names);
        }
        ChartKind::Timeline => {
            let mut names: Vec<String> = Vec::new();
            for row in rows {
                let date = value_text(&get(row, &spec.x))
                    .and_then(|t| expr::parse_date(&t))
                    .map(expr::date_string);
                let Some(date) = date else {
                    data.skipped += 1;
                    continue;
                };
                let name = categories_of(&get(row, &spec.series), None)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                let series = index_of(&mut names, name);
                data.events.push(Event {
                    date,
                    label: value_text(&get(row, &spec.label)).unwrap_or_default(),
                    series,
                });
            }
            data.events
                .sort_by(|a, b| a.date.cmp(&b.date).then(a.label.cmp(&b.label)));
            if let Some(n) = spec.limit
                && data.events.len() > n
            {
                // The most recent events.
                let cut = data.events.len() - n;
                data.skipped += cut;
                data.events.drain(..cut);
            }
            data.series = series_names(names);
        }
        _ => categorical(spec, rows, &mut data),
    }
    data
}

fn index_of(names: &mut Vec<String>, name: String) -> usize {
    match names.iter().position(|n| *n == name) {
        Some(i) => i,
        None => {
            names.push(name);
            names.len() - 1
        }
    }
}

fn series_names(names: Vec<String>) -> Vec<Series> {
    names
        .into_iter()
        .map(|name| Series {
            name,
            values: Vec::new(),
        })
        .collect()
}

fn categorical(spec: &ChartSpec, rows: &[&Map<String, Value>], data: &mut ChartData) {
    let counts_rows = spec.y.is_none();
    // category -> series -> acc
    let mut cells: HashMap<(String, String), Acc> = HashMap::new();
    let mut cats: Vec<String> = Vec::new();
    let mut series: Vec<String> = Vec::new();
    for row in rows {
        let x = row
            .get(spec.x.as_deref().unwrap_or_default())
            .cloned()
            .unwrap_or(Value::Null);
        let xs = categories_of(&x, spec.bins);
        if xs.is_empty() {
            data.skipped += 1;
            continue;
        }
        let y = spec.y.as_ref().and_then(|k| row.get(k)).and_then(number);
        if spec.y.is_some() && y.is_none() && spec.agg != Agg::Count {
            data.skipped += 1;
            continue;
        }
        let ss = match &spec.series {
            Some(k) => {
                let s = categories_of(&row.get(k).cloned().unwrap_or(Value::Null), None);
                if s.is_empty() {
                    vec!["None".to_owned()]
                } else {
                    s
                }
            }
            None => vec![String::new()],
        };
        for c in &xs {
            if !cats.contains(c) {
                cats.push(c.clone());
            }
            for s in &ss {
                if !series.contains(s) {
                    series.push(s.clone());
                }
                cells.entry((c.clone(), s.clone())).or_default().add(y);
            }
        }
    }

    // Fill the date buckets nothing fell in, so a time axis has no gaps.
    if let Some(bin) = spec.bins
        && !cats.is_empty()
    {
        cats.sort_by(|a, b| natural(a, b));
        let (first, last) = (cats[0].clone(), cats[cats.len() - 1].clone());
        let mut all = vec![first.clone()];
        let mut at = first;
        while at < last && all.len() <= MAX_FILLED {
            match next_bucket(&at, bin) {
                Some(n) => {
                    at = n;
                    all.push(at.clone());
                }
                None => break,
            }
        }
        if all.last() == Some(&last) {
            cats = all;
        }
    }

    let total = |c: &str, cells: &HashMap<(String, String), Acc>| -> f64 {
        let mut acc = Acc::default();
        for s in &series {
            if let Some(a) = cells.get(&(c.to_owned(), s.clone())) {
                acc.merge(a);
            }
        }
        acc.value(spec.agg, counts_rows).unwrap_or(0.0)
    };
    let ordered = spec.bins.is_some()
        || matches!(spec.kind, ChartKind::Line | ChartKind::Area)
        || cats.iter().all(|c| c.trim().parse::<f64>().is_ok());
    let by = spec
        .sort
        .unwrap_or(if ordered { SortBy::X } else { SortBy::Value });
    match by {
        SortBy::X => cats.sort_by(|a, b| natural(a, b)),
        SortBy::Value => cats.sort_by(|a, b| {
            total(b, &cells)
                .total_cmp(&total(a, &cells))
                .then_with(|| natural(a, b))
        }),
    }

    // Too many categories: by value, the rest become `Other` (when numbers
    // add up) or are left out; along an axis, the last ones are kept.
    let limit = spec.limit.or(spec.kind.is_pie().then_some(PIE_SLICES));
    if let Some(n) = limit
        && cats.len() > n
    {
        if by == SortBy::Value {
            let keep = if spec.agg.adds() {
                n.saturating_sub(1).max(1)
            } else {
                n
            };
            let rest = cats.split_off(keep);
            data.skipped += rest.len();
            if spec.agg.adds() {
                let other = unique_name("Other", &cats);
                for s in &series {
                    let mut acc = Acc::default();
                    for c in &rest {
                        if let Some(a) = cells.get(&(c.clone(), s.clone())) {
                            acc.merge(a);
                        }
                    }
                    if acc.rows > 0 {
                        cells.insert((other.clone(), s.clone()), acc);
                    }
                }
                cats.push(other);
                data.skipped -= rest.len();
            }
        } else {
            let cut = cats.len() - n;
            data.skipped += cut;
            cats.drain(..cut);
        }
    }

    // Series: largest first, at most MAX_SERIES.
    if spec.series.is_some() {
        let series_total = |s: &str| -> f64 {
            cats.iter()
                .filter_map(|c| cells.get(&(c.clone(), s.to_owned())))
                .filter_map(|a| a.value(spec.agg, counts_rows))
                .sum()
        };
        series.sort_by(|a, b| {
            series_total(b)
                .total_cmp(&series_total(a))
                .then_with(|| natural(a, b))
        });
        if series.len() > MAX_SERIES {
            let rest = series.split_off(MAX_SERIES - usize::from(spec.agg.adds()));
            if spec.agg.adds() {
                let other = unique_name("Other", &series);
                for c in &cats {
                    let mut acc = Acc::default();
                    for s in &rest {
                        if let Some(a) = cells.get(&(c.clone(), s.clone())) {
                            acc.merge(a);
                        }
                    }
                    if acc.rows > 0 {
                        cells.insert((c.clone(), other.clone()), acc);
                    }
                }
                series.push(other);
            }
        }
    }

    data.series = series
        .iter()
        .map(|s| Series {
            name: if spec.series.is_some() {
                s.clone()
            } else {
                data.y_label.clone()
            },
            values: cats
                .iter()
                .map(|c| match cells.get(&(c.clone(), s.clone())) {
                    Some(a) => a.value(spec.agg, counts_rows),
                    // An empty bucket counts and sums to zero.
                    None if spec.agg.adds() => Some(0.0),
                    None => None,
                })
                .collect(),
        })
        .collect();
    data.categories = cats;
}

fn unique_name(base: &str, taken: &[String]) -> String {
    let mut name = base.to_owned();
    while taken.contains(&name) {
        name.push('*');
    }
    name
}

/// A number as a person reads it: `1,234`, `3.5`, `0.25`.
pub fn format_number(v: f64) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        let digits = format!("{}", v.abs() as i64);
        let mut out = String::new();
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        return if v < 0.0 { format!("-{out}") } else { out };
    }
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Rows of a run base view, as chart rows.
pub fn base_rows(rows: &[base::Row]) -> Vec<&Map<String, Value>> {
    rows.iter().map(|r| &r.values).collect()
}

/// Cypher rows (column → value) as chart rows.
pub fn cypher_rows(rows: &[Map<String, Value>]) -> Vec<&Map<String, Value>> {
    rows.iter().collect()
}

/// Chart data as a plain table (category, then one column per series),
/// for "Show data", `-f table` and screen readers.
pub fn table(data: &ChartData) -> (Vec<String>, Vec<Vec<String>>) {
    let cell = |v: Option<f64>| v.map(format_number).unwrap_or_default();
    match data.kind {
        ChartKind::Stat => (
            vec!["".into(), "value".into()],
            data.stats
                .iter()
                .map(|s| vec![s.label.clone(), cell(s.value)])
                .collect(),
        ),
        ChartKind::Scatter => (
            vec!["label".into(), data.x_label.clone(), data.y_label.clone()],
            data.points
                .iter()
                .map(|p| vec![p.label.clone(), format_number(p.x), format_number(p.y)])
                .collect(),
        ),
        ChartKind::Timeline => (
            vec!["date".into(), "event".into()],
            data.events
                .iter()
                .map(|e| vec![e.date.clone(), e.label.clone()])
                .collect(),
        ),
        _ => {
            let mut head = vec![data.x_label.clone()];
            head.extend(data.series.iter().map(|s| s.name.clone()));
            let rows = data
                .categories
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut r = vec![c.clone()];
                    r.extend(data.series.iter().map(|s| cell(s.values[i])));
                    r
                })
                .collect();
            (head, rows)
        }
    }
}

/// Keys and values for tests and `-f json`: categories to series values.
pub fn as_map(data: &ChartData) -> BTreeMap<String, Vec<Option<f64>>> {
    data.categories
        .iter()
        .enumerate()
        .map(|(i, c)| (c.clone(), data.series.iter().map(|s| s.values[i]).collect()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_block_becomes_a_base_file() {
        let out = block_to_base(
            "filters: file.inFolder(\"Books\")\nchart: pie\nx: status\ntitle: By status\n",
        )
        .unwrap();
        let b = base::parse_base(&out).unwrap();
        assert_eq!(b.views.len(), 1);
        assert_eq!(b.views[0].kind, "chart");
        assert_eq!(b.views[0].name, "By status");
        assert_eq!(b.views[0].chart.as_ref().unwrap().kind, ChartKind::Pie);
        assert!(out.starts_with("filters:"), "{out}");
        assert!(block_to_base("cypher: MATCH (n) RETURN n\n").is_err());
    }
    use serde_json::json;

    fn spec(yaml: &str) -> ChartSpec {
        let doc = YamlLoader::load_from_str(yaml).unwrap().remove(0);
        ChartSpec::from_yaml(&doc, false).unwrap()
    }

    fn spec_err(yaml: &str) -> String {
        let doc = YamlLoader::load_from_str(yaml).unwrap().remove(0);
        ChartSpec::from_yaml(&doc, false).unwrap_err().to_string()
    }

    fn rows(v: Value) -> Vec<Map<String, Value>> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_object().unwrap().clone())
            .collect()
    }

    fn run(s: &ChartSpec, r: &[Map<String, Value>]) -> ChartData {
        aggregate(s, &cypher_rows(r))
    }

    #[test]
    fn counts_by_category_largest_first() {
        let r = rows(json!([
            {"kind": "paper"}, {"kind": "book"}, {"kind": "paper"}, {"kind": null}, {}
        ]));
        let d = run(&spec("chart: bar\nx: kind"), &r);
        assert_eq!(d.categories, ["paper", "book"]);
        assert_eq!(d.series.len(), 1);
        assert_eq!(d.series[0].values, [Some(2.0), Some(1.0)]);
        assert_eq!(d.series[0].name, "count");
        assert_eq!(d.skipped, 2);
        assert_eq!(d.rows, 5);
    }

    #[test]
    fn numbers_and_years_sort_along_the_axis() {
        let r = rows(json!([{"year": 2021}, {"year": 2019}, {"year": "2020"}, {"year": 2019}]));
        let d = run(&spec("x: year"), &r);
        assert_eq!(d.categories, ["2019", "2020", "2021"]);
        assert_eq!(d.series[0].values, [Some(2.0), Some(1.0), Some(1.0)]);
    }

    #[test]
    fn sums_averages_and_extremes() {
        let r = rows(json!([
            {"g": "a", "n": 1}, {"g": "a", "n": "3"}, {"g": "b", "n": 10}, {"g": "b", "n": "x"}
        ]));
        let sum = run(&spec("x: g\ny: n"), &r);
        assert_eq!(sum.y_label, "n");
        assert_eq!(as_map(&sum)["a"], [Some(4.0)]);
        assert_eq!(as_map(&sum)["b"], [Some(10.0)]);
        assert_eq!(sum.skipped, 1, "a y that is not a number is left out");
        let avg = run(&spec("x: g\ny: n\nagg: avg"), &r);
        assert_eq!(as_map(&avg)["a"], [Some(2.0)]);
        let max = run(&spec("x: g\ny: n\nagg: max"), &r);
        assert_eq!(as_map(&max)["a"], [Some(3.0)]);
        // Counting a y counts the rows that have a value there.
        let count = run(&spec("x: g\ny: n\nagg: count"), &r);
        assert_eq!(as_map(&count)["b"], [Some(1.0)]);
    }

    #[test]
    fn dates_fall_in_buckets_and_gaps_are_filled() {
        let r = rows(json!([
            {"d": "2026-01-15"}, {"d": "2026-01-02"}, {"d": "2026-03-30T10:00"}, {"d": "nope"}
        ]));
        let d = run(&spec("chart: line\nx: d\nbins: month"), &r);
        assert_eq!(d.categories, ["2026-01", "2026-02", "2026-03"]);
        assert_eq!(d.series[0].values, [Some(2.0), Some(0.0), Some(1.0)]);
        assert_eq!(d.skipped, 1);
        let w = run(
            &spec("x: d\nbins: week"),
            &rows(json!([{"d": "2026-12-10"}])),
        );
        assert_eq!(w.categories, ["2026-12-07"], "the week's Monday");
        let y = run(
            &spec("x: d\nbins: year"),
            &rows(json!([{"d": 2019}, {"d": "2021-05-01"}])),
        );
        assert_eq!(y.categories, ["2019", "2020", "2021"]);
    }

    #[test]
    fn lists_count_once_per_item_and_links_show_their_name() {
        let r = rows(json!([
            {"tags": ["a", "b"]}, {"tags": ["a"]}, {"tags": "[[People/Ada Lovelace|Ada]]"}
        ]));
        let d = run(&spec("x: tags"), &r);
        assert_eq!(as_map(&d)["a"], [Some(2.0)]);
        assert_eq!(as_map(&d)["b"], [Some(1.0)]);
        assert_eq!(as_map(&d)["Ada"], [Some(1.0)]);
    }

    #[test]
    fn series_split_each_category() {
        let r = rows(json!([
            {"y": 2020, "k": "paper"}, {"y": 2020, "k": "book"}, {"y": 2021, "k": "paper"},
            {"y": 2021, "k": "paper"}, {"y": 2021}
        ]));
        let d = run(&spec("chart: stacked\nx: y\nseries: k"), &r);
        assert_eq!(d.categories, ["2020", "2021"]);
        let names: Vec<_> = d.series.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["paper", "book", "None"]);
        assert_eq!(d.series[0].values, [Some(1.0), Some(2.0)]);
        assert_eq!(d.series[1].values, [Some(1.0), Some(0.0)]);
    }

    #[test]
    fn limit_merges_the_rest_into_other() {
        let r = rows(json!([
            {"c": "a"}, {"c": "a"}, {"c": "a"}, {"c": "b"}, {"c": "b"}, {"c": "c"}, {"c": "d"}
        ]));
        let d = run(&spec("chart: pie\nx: c\nlimit: 3"), &r);
        assert_eq!(d.categories, ["a", "b", "Other"]);
        assert_eq!(d.series[0].values, [Some(3.0), Some(2.0), Some(2.0)]);
        // An average cannot be merged: the rest is left out instead.
        let r = rows(json!([{"c": "a", "n": 1}, {"c": "b", "n": 2}, {"c": "c", "n": 3}]));
        let d = run(&spec("x: c\ny: n\nagg: avg\nlimit: 2"), &r);
        assert_eq!(d.categories, ["c", "b"]);
        assert_eq!(d.skipped, 1);
    }

    #[test]
    fn stats_scatter_and_timeline() {
        let r = rows(json!([
            {"n": 2, "m": 1, "t": "B", "d": "2026-02-01"},
            {"n": 4, "m": 3, "t": "A", "d": "2026-01-01"},
            {"t": "C"}
        ]));
        let s = run(
            &spec(
                "chart: stat\nstats:\n  - {label: Notes}\n  - {label: Mean n, y: n, agg: avg}\n  - {label: Total, y: n}",
            ),
            &r,
        );
        let values: Vec<_> = s.stats.iter().map(|t| t.value).collect();
        assert_eq!(values, [Some(3.0), Some(3.0), Some(6.0)]);
        let p = run(&spec("chart: scatter\nx: n\ny: m\nlabel: t"), &r);
        assert_eq!(p.points.len(), 2);
        assert_eq!(p.skipped, 1);
        assert_eq!(p.points[0].label, "B");
        let t = run(&spec("chart: timeline\nx: d\nlabel: t"), &r);
        let labels: Vec<_> = t.events.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["A", "B"]);
    }

    #[test]
    fn a_spec_monk_cannot_read_is_an_error() {
        assert!(spec_err("chart: radar\nx: a").contains("no chart kind"));
        assert!(spec_err("chart: bar").contains("needs `x`"));
        assert!(spec_err("x: a\nagg: avg").contains("needs a `y`"));
        assert!(spec_err("chart: pie\nx: a\nseries: b").contains("no `series`"));
        assert!(spec_err("x: a\nbins: decade").contains("no date bin"));
        assert!(spec_err("x: a\nlimit: many").contains("limit"));
        assert!(spec_err("chart: scatter\nx: a").contains("needs `x` and `y`"));
        // `y: count` is the same as no y.
        assert_eq!(spec("x: a\ny: count").y, None);
    }

    #[test]
    fn blocks_are_bases_or_cypher() {
        let b = parse_block("filters: 'type == \"Source\"'\nchart: bar\nx: year\n").unwrap();
        let ChartBlock::Base(b) = b else {
            panic!("a base block")
        };
        assert!(b.filters.is_some());
        let spec = b.views[0].chart.as_ref().unwrap();
        assert_eq!(spec.x.as_deref(), Some("note.year"));
        let c =
            parse_block("cypher: MATCH (n:Note) RETURN n.type AS type\nx: type\nparams: {a: 1}\n")
                .unwrap();
        let ChartBlock::Cypher { spec, params, .. } = c else {
            panic!("a cypher block")
        };
        assert_eq!(spec.x.as_deref(), Some("type"));
        assert_eq!(params["a"], json!(1));
        assert!(parse_block("- a\n- b").is_err());
    }

    #[test]
    fn numbers_print_for_people() {
        assert_eq!(format_number(1234567.0), "1,234,567");
        assert_eq!(format_number(-1000.0), "-1,000");
        assert_eq!(format_number(3.5), "3.5");
        assert_eq!(format_number(0.256), "0.26");
        assert_eq!(format_number(12.0), "12");
    }

    #[test]
    fn data_as_a_table() {
        let r = rows(json!([{"k": "a"}, {"k": "b"}, {"k": "a"}]));
        let (head, body) = table(&run(&spec("x: k"), &r));
        assert_eq!(head, ["k", "count"]);
        assert_eq!(body, [vec!["a", "2"], vec!["b", "1"]]);
    }
}
