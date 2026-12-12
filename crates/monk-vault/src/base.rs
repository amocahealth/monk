//! Database views: Obsidian `.base` files (YAML), evaluated over a scan.
//!
//! Read keys: `filters`, `formulas`, `summaries`,
//! `properties.*.displayName` and, per view, `type`, `name`, `filters`,
//! `order`, `sort`, `groupBy`, `groupOrder`, `limit`, `summaries`, plus
//! Monk's `image` (cards) and `date` (calendar). Unknown keys are ignored
//! here and kept in the file, because the app edits `.base` files as text.
//!
//! A run gives the rows, the view's summaries, its groups (`groupBy`; a
//! kanban view's columns) and, when the view has a `date`, its rows by day
//! (a calendar).

use std::collections::{BTreeMap, HashMap};

use monk_core::Note;
use serde::Serialize;
use serde_json::{Map, Value};
use yaml_rust2::{Yaml, YamlLoader};

use crate::chart::{self, ChartData, ChartSpec};
use crate::expr::{self, Ctx, Expr, ExprError};

/// Why a `.base` file could not be read or run.
#[derive(Debug, thiserror::Error)]
pub enum BaseError {
    /// The text is not YAML.
    #[error("not valid YAML: {0}")]
    Yaml(String),
    /// The YAML is not shaped like a base: not a mapping, or a bad filter.
    #[error("{0}")]
    Shape(String),
    /// An expression did not parse, or a filter failed on a note.
    #[error("in `{expr}`: {source}")]
    Expr {
        /// The expression's source text.
        expr: String,
        /// Why it failed.
        source: ExprError,
    },
    /// The asked-for view does not exist.
    #[error("no view {0}")]
    NoView(String),
}

/// A filter tree from `filters:`. A note shows when it passes.
#[derive(Debug, Clone)]
pub enum Filter {
    /// `and:`: every filter holds.
    And(Vec<Filter>),
    /// `or:`: at least one filter holds (an empty list passes).
    Or(Vec<Filter>),
    /// `not:`: none of the filters hold.
    Not(Vec<Filter>),
    /// A statement: its source text and the parsed expression.
    Expr(String, Expr),
}

/// A sort or `groupBy` entry.
#[derive(Debug, Clone, Serialize)]
pub struct Sort {
    /// Canonical key of the property sorted by.
    pub property: String,
    /// `ASC` or `DESC`.
    pub direction: String,
}

/// One entry of `views:`.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// `table`, `cards`, `list`, `kanban`, `calendar` (Monk), or a type
    /// another app added.
    #[serde(rename = "type")]
    pub kind: String,
    /// Name; `View N` when the file gives none.
    pub name: String,
    /// Chart views (`type: chart`, Monk's): what the chart shows
    /// (docs/adr/0031).
    pub chart: Option<ChartSpec>,
    /// The view's own filters, on top of the base's.
    #[serde(skip)]
    pub filters: Option<Filter>,
    /// Canonical keys of the shown columns, in order; empty shows every
    /// property.
    pub order: Vec<String>,
    /// Sorts, first one first. Ties fall back to the note's path.
    pub sort: Vec<Sort>,
    /// The property rows are grouped by, and the groups' direction.
    #[serde(rename = "groupBy")]
    pub group_by: Option<Sort>,
    /// Shown groups in this order; `null` stands for "no value".
    #[serde(rename = "groupOrder")]
    pub group_order: Option<Vec<Value>>,
    /// Most rows shown; `None` for all.
    pub limit: Option<usize>,
    /// Cards: the property holding a cover image.
    pub image: Option<String>,
    /// Calendar: the date property that places a note on a day.
    pub date: Option<String>,
    /// Column summaries: canonical key and summary name (`Average`, or a
    /// name from the base's `summaries`), in file order.
    pub summaries: Vec<ViewSummary>,
}

/// A column summary a view asks for.
#[derive(Debug, Clone, Serialize)]
pub struct ViewSummary {
    /// Canonical key of the column.
    pub key: String,
    /// Summary name: a built-in (`Average`) or one of the base's `summaries`.
    pub name: String,
}

/// A parsed `.base` file.
#[derive(Debug, Clone)]
pub struct Base {
    /// Filters every view applies.
    pub filters: Option<Filter>,
    /// Formulas by name, read as `formula.<name>`.
    pub formulas: HashMap<String, Expr>,
    /// Summary formulas over `values` (the column's values), by name.
    pub summaries: HashMap<String, Expr>,
    /// Column labels by canonical key, from `properties.*.displayName`.
    pub display_names: BTreeMap<String, String>,
    /// The views in file order; at least one.
    pub views: Vec<View>,
}

/// A column of a run view.
#[derive(Debug, Clone, Serialize)]
pub struct Column {
    /// Canonical key: `file.name`, `note.status`, `formula.x`.
    pub key: String,
    /// Header text: the display name, else the property name (`Name` for
    /// `file.name`).
    pub label: String,
    /// Only note properties can be edited from a view.
    pub editable: bool,
}

/// One note in a run view.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// Vault path of the note.
    pub path: String,
    /// The note's id.
    pub id: String,
    /// The note's title.
    pub title: String,
    /// BLAKE3 hex digest of the note's file, for hash-checked edits from the
    /// view.
    pub hash: String,
    /// Canonical key -> value, for every column plus the view's group, image
    /// and date properties.
    pub values: Map<String, Value>,
}

/// What running a view gives.
#[derive(Debug, Clone, Serialize)]
pub struct BaseResult {
    /// Every view in the base, for a view picker.
    pub views: Vec<View>,
    /// Index into `views` of the view that was run.
    pub view: usize,
    /// The shown columns, in order.
    pub columns: Vec<Column>,
    /// The rows: filtered, sorted, limited and grouped.
    pub rows: Vec<Row>,
    /// Rows before `limit` was applied.
    pub total: usize,
    /// The view's summaries over the shown rows.
    pub summaries: Vec<Summary>,
    /// With `groupBy`: the groups in display order. Rows are ordered group
    /// by group, so each group's rows follow one another.
    pub groups: Vec<Group>,
    /// With a `date` property: the rows on each day, earliest day first.
    pub days: Vec<Day>,
    /// With a `date` property: the rows with no date in it.
    pub undated: Vec<usize>,
    /// Problems that did not stop the run, such as a formula that failed on
    /// some note; each listed once.
    pub warnings: Vec<String>,
    /// A chart view: its data, from every row that passed the filters.
    pub chart: Option<Box<ChartData>>,
}

/// A computed column summary.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    /// Canonical key of the column.
    pub key: String,
    /// Summary name.
    pub name: String,
    /// The result; `null` if it could not be computed.
    pub value: Value,
}

/// A group of rows (`groupBy`), or a kanban column.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    /// The grouped property's value; `null` for notes without one.
    pub value: Value,
    /// The value as text: list items joined with `, `, `None` for no value.
    pub label: String,
    /// Indexes into `rows`.
    pub rows: Vec<usize>,
    /// The view's summaries over this group's rows.
    pub summaries: Vec<Summary>,
}

/// A calendar day and the rows on it.
#[derive(Debug, Clone, Serialize)]
pub struct Day {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// Indexes into `rows`.
    pub rows: Vec<usize>,
}

/// `status` and `note.status` are the same property.
pub fn canonical(key: &str) -> String {
    let key = key.trim();
    match key.split_once('.') {
        Some(("file" | "note" | "formula", _)) => key.to_owned(),
        _ => format!("note.{key}"),
    }
}

/// Parse a `.base` file. A file with no views gets one default table view.
pub fn parse_base(text: &str) -> Result<Base, BaseError> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| BaseError::Yaml(e.to_string()))?;
    let doc = docs
        .into_iter()
        .next()
        .unwrap_or(Yaml::Hash(Default::default()));
    if !matches!(doc, Yaml::Hash(_) | Yaml::Null) {
        return Err(BaseError::Shape("a .base file is a YAML mapping".into()));
    }

    let mut formulas = HashMap::new();
    if let Yaml::Hash(h) = &doc["formulas"] {
        for (k, v) in h {
            let (Some(name), Some(src)) = (k.as_str(), scalar_string(v)) else {
                continue;
            };
            let e = expr::parse(&src).map_err(|source| BaseError::Expr {
                expr: src.clone(),
                source,
            })?;
            formulas.insert(name.to_owned(), e);
        }
    }
    let mut summaries = HashMap::new();
    if let Yaml::Hash(h) = &doc["summaries"] {
        for (k, v) in h {
            let (Some(name), Some(src)) = (k.as_str(), scalar_string(v)) else {
                continue;
            };
            let e = expr::parse(&src).map_err(|source| BaseError::Expr {
                expr: src.clone(),
                source,
            })?;
            summaries.insert(name.to_owned(), e);
        }
    }
    let mut display_names = BTreeMap::new();
    if let Yaml::Hash(h) = &doc["properties"] {
        for (k, v) in h {
            if let (Some(k), Some(name)) = (k.as_str(), v["displayName"].as_str()) {
                display_names.insert(canonical(k), name.to_owned());
            }
        }
    }
    let mut views = Vec::new();
    if let Yaml::Array(items) = &doc["views"] {
        for (i, v) in items.iter().enumerate() {
            views.push(parse_view(v, i)?);
        }
    }
    if views.is_empty() {
        views.push(parse_view(&Yaml::Null, 0)?);
    }
    Ok(Base {
        filters: parse_filter(&doc["filters"])?,
        formulas,
        summaries,
        display_names,
        views,
    })
}

fn parse_view(v: &Yaml, i: usize) -> Result<View, BaseError> {
    let strings = |y: &Yaml| -> Vec<String> {
        match y {
            Yaml::Array(a) => a.iter().filter_map(scalar_string).collect(),
            other => scalar_string(other).into_iter().collect(),
        }
    };
    let sort_of = |y: &Yaml| -> Option<Sort> {
        let property = y["property"].as_str().or_else(|| y.as_str())?;
        Some(Sort {
            property: canonical(property),
            direction: y["direction"]
                .as_str()
                .map_or("ASC".into(), str::to_uppercase),
        })
    };
    let sort = match &v["sort"] {
        Yaml::Array(a) => a.iter().filter_map(sort_of).collect(),
        Yaml::BadValue | Yaml::Null => Vec::new(),
        other => sort_of(other).into_iter().collect(),
    };
    let group_order = match &v["groupOrder"] {
        Yaml::Array(a) => Some(a.iter().map(yaml_to_json).collect()),
        _ => None,
    };
    let kind = v["type"].as_str().unwrap_or("table").to_owned();
    let chart = if kind == "chart" {
        let mut spec = ChartSpec::from_yaml(v, true)?;
        chart::default_label(&mut spec);
        Some(spec)
    } else {
        None
    };
    Ok(View {
        // A chart's `limit` counts categories (in its spec), not rows.
        limit: if chart.is_some() {
            None
        } else {
            v["limit"]
                .as_i64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n > 0)
        },
        chart,
        kind,
        name: scalar_string(&v["name"]).unwrap_or_else(|| format!("View {}", i + 1)),
        filters: parse_filter(&v["filters"])?,
        order: strings(&v["order"]).iter().map(|k| canonical(k)).collect(),
        sort,
        group_by: sort_of(&v["groupBy"]),
        group_order,
        image: scalar_string(&v["image"]).map(|k| canonical(&k)),
        date: scalar_string(&v["date"]).map(|k| canonical(&k)),
        summaries: match &v["summaries"] {
            Yaml::Hash(h) => h
                .iter()
                .filter_map(|(k, name)| {
                    Some(ViewSummary {
                        key: canonical(k.as_str()?),
                        name: scalar_string(name)?,
                    })
                })
                .collect(),
            _ => Vec::new(),
        },
    })
}

fn parse_filter(y: &Yaml) -> Result<Option<Filter>, BaseError> {
    let list = |items: &Yaml| -> Result<Vec<Filter>, BaseError> {
        let items: Vec<&Yaml> = match items {
            Yaml::Array(a) => a.iter().collect(),
            other => vec![other],
        };
        Ok(items
            .into_iter()
            .map(parse_filter)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect())
    };
    Ok(match y {
        Yaml::BadValue | Yaml::Null => None,
        Yaml::Hash(h) => {
            let (k, v) = h
                .iter()
                .next()
                .ok_or_else(|| BaseError::Shape("empty filter".into()))?;
            match k.as_str() {
                Some("and") => Some(Filter::And(list(v)?)),
                Some("or") => Some(Filter::Or(list(v)?)),
                Some("not") => Some(Filter::Not(list(v)?)),
                other => {
                    return Err(BaseError::Shape(format!(
                        "a filter is and/or/not or a statement, not {other:?}"
                    )));
                }
            }
        }
        other => {
            let src = scalar_string(other)
                .ok_or_else(|| BaseError::Shape(format!("unreadable filter {other:?}")))?;
            let e = expr::parse(&src).map_err(|source| BaseError::Expr {
                expr: src.clone(),
                source,
            })?;
            Some(Filter::Expr(src, e))
        }
    })
}

fn scalar_string(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(crate) fn yaml_to_json(y: &Yaml) -> Value {
    match y {
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Integer(i) => Value::from(*i),
        Yaml::Real(r) => r
            .parse::<f64>()
            .map_or(Value::String(r.clone()), Value::from),
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Array(a) => Value::Array(a.iter().map(yaml_to_json).collect()),
        Yaml::Hash(h) => Value::Object(
            h.iter()
                .filter_map(|(k, v)| Some((scalar_string(k)?, yaml_to_json(v))))
                .collect(),
        ),
        _ => Value::Null,
    }
}

/// Today's date (`YYYY-MM-DD`) and the time (epoch ms), for `today()` and
/// `now()`.
#[derive(Debug, Clone)]
pub struct Clock {
    /// Today, `YYYY-MM-DD`.
    pub today: String,
    /// Now, milliseconds since the Unix epoch.
    pub now_ms: i64,
}

impl Base {
    /// Run view `view` (by index, or the first) over `notes`. `this` is
    /// what `this` names in expressions: the note a ` ```base ` block sits
    /// in, or the `.base` file.
    pub fn run(
        &self,
        view: usize,
        notes: &[Note],
        clock: &Clock,
        this: Option<&Note>,
    ) -> Result<BaseResult, BaseError> {
        let v = self
            .views
            .get(view)
            .ok_or_else(|| BaseError::NoView(view.to_string()))?;
        let mut warnings = Vec::new();

        let mut rows: Vec<(&Note, Ctx<'_>)> = Vec::new();
        for note in notes {
            let ctx = Ctx {
                note,
                formulas: &self.formulas,
                today: &clock.today,
                now_ms: clock.now_ms,
                depth: 0,
                this,
                vars: &[],
            };
            if matches(&self.filters, &ctx)? && matches(&v.filters, &ctx)? {
                rows.push((note, ctx));
            }
        }

        // Columns: the view's order, else the name plus every property in
        // the order the notes first list them.
        let mut keys = v.order.clone();
        if keys.is_empty()
            && let Some(spec) = &v.chart
        {
            // A chart's data table: the note, then what the chart reads.
            keys.push("file.name".into());
            for k in spec.keys() {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        if keys.is_empty() {
            keys.push("file.name".into());
            for (note, _) in &rows {
                if let Value::Object(m) = &note.frontmatter {
                    for k in m.keys() {
                        let k = canonical(k);
                        if !keys.contains(&k) {
                            keys.push(k);
                        }
                    }
                }
            }
        }
        let columns: Vec<Column> = keys
            .iter()
            .map(|k| Column {
                key: k.clone(),
                label: self.display_names.get(k).cloned().unwrap_or_else(|| {
                    match k.split_once('.') {
                        Some(("note", rest)) => rest.to_owned(),
                        Some(("file", "name")) => "Name".into(),
                        _ => k.clone(),
                    }
                }),
                editable: k.starts_with("note."),
            })
            .collect();
        let mut wanted = keys.clone();
        for extra in [
            &v.group_by.as_ref().map(|g| g.property.clone()),
            &v.image,
            &v.date,
        ]
        .into_iter()
        .flatten()
        {
            if !wanted.contains(extra) {
                wanted.push(extra.clone());
            }
        }
        let chart_keys = v.chart.as_ref().map(ChartSpec::keys).unwrap_or_default();
        for k in v
            .sort
            .iter()
            .map(|s| &s.property)
            .chain(v.summaries.iter().map(|s| &s.key))
            .chain(chart_keys.iter())
        {
            if !wanted.contains(k) {
                wanted.push(k.clone());
            }
        }

        let mut out: Vec<Row> = Vec::with_capacity(rows.len());
        for (note, ctx) in &rows {
            let mut values = Map::new();
            for k in &wanted {
                let value = match ctx.property(k) {
                    Ok(v) => v,
                    Err(e) => {
                        let w = format!("{k}: {e}");
                        if !warnings.contains(&w) {
                            warnings.push(w);
                        }
                        Value::Null
                    }
                };
                values.insert(k.clone(), value);
            }
            out.push(Row {
                path: note.path.clone(),
                id: note.id.as_str().to_owned(),
                title: note.title.clone(),
                hash: note.hash.clone(),
                values,
            });
        }

        // Sort by the view's sorts, then by name so the order is stable.
        out.sort_by(|a, b| {
            for s in &v.sort {
                let o = cmp_values(
                    &a.values[&s.property],
                    &b.values[&s.property],
                    s.direction == "DESC",
                );
                if o.is_ne() {
                    return o;
                }
            }
            a.path.to_lowercase().cmp(&b.path.to_lowercase())
        });
        // Groups listed in `groupOrder` are the ones shown (Obsidian's
        // manual group order); the rest are hidden.
        if let (Some(g), Some(order)) = (&v.group_by, &v.group_order) {
            let shown: Vec<Option<String>> = order.iter().map(group_key).collect();
            out.retain(|r| shown.contains(&group_key(&r.values[&g.property])));
        }
        let total = out.len();
        let chart = v.chart.as_ref().map(|spec| {
            let mut data = Box::new(chart::aggregate(spec, &chart::base_rows(&out)));
            // The base's display names caption the axes.
            if let Some(x) = &spec.x
                && let Some(name) = self.display_names.get(x)
            {
                data.x_label = name.clone();
            }
            if let (Some(y), chart::Agg::Sum) = (&spec.y, spec.agg)
                && let Some(name) = self.display_names.get(y)
            {
                data.y_label = name.clone();
            }
            data
        });
        if let Some(limit) = v.limit {
            out.truncate(limit);
        }

        let mut groups = Vec::new();
        if let Some(g) = &v.group_by {
            let (rows, gs) = group_rows(out, g, v.group_order.as_deref());
            out = rows;
            groups = gs;
        }
        let (mut days, mut undated) = (Vec::new(), Vec::new());
        if let Some(date) = &v.date {
            let mut by_day: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (i, r) in out.iter().enumerate() {
                match r.values[date].as_str().and_then(expr::parse_date) {
                    Some(ms) => by_day.entry(expr::date_string(ms)).or_default().push(i),
                    None => undated.push(i),
                }
            }
            days = by_day
                .into_iter()
                .map(|(date, rows)| Day { date, rows })
                .collect();
        }

        let all: Vec<usize> = (0..out.len()).collect();
        let summaries = self.summarize(v, &out, &all, clock, &mut warnings);
        for g in &mut groups {
            g.summaries = self.summarize(v, &out, &g.rows, clock, &mut warnings);
        }
        Ok(BaseResult {
            views: self.views.clone(),
            view,
            columns,
            rows: out,
            total,
            summaries,
            groups,
            days,
            undated,
            warnings,
            chart,
        })
    }

    /// The view's summaries over `rows[at]`.
    fn summarize(
        &self,
        v: &View,
        rows: &[Row],
        at: &[usize],
        clock: &Clock,
        warnings: &mut Vec<String>,
    ) -> Vec<Summary> {
        v.summaries
            .iter()
            .map(|s| {
                let values: Vec<Value> = at
                    .iter()
                    .map(|&i| rows[i].values.get(&s.key).cloned().unwrap_or(Value::Null))
                    .collect();
                let value = match self.summary_formula(&s.name) {
                    Some(e) => {
                        let blank = crate::parse::parse_note(std::path::Path::new(""), "");
                        let vars = [("values".to_owned(), Value::Array(values))];
                        let ctx = Ctx {
                            note: &blank,
                            formulas: &self.formulas,
                            today: &clock.today,
                            now_ms: clock.now_ms,
                            depth: 0,
                            this: None,
                            vars: &vars,
                        };
                        ctx.eval(e).unwrap_or_else(|e| {
                            note_warning(warnings, format!("summary {}: {e}", s.name));
                            Value::Null
                        })
                    }
                    None => builtin_summary(&s.name, &values).unwrap_or_else(|| {
                        note_warning(warnings, format!("no summary named {:?}", s.name));
                        Value::Null
                    }),
                };
                Summary {
                    key: s.key.clone(),
                    name: s.name.clone(),
                    value,
                }
            })
            .collect()
    }

    fn summary_formula(&self, name: &str) -> Option<&Expr> {
        self.summaries.get(name)
    }

    /// The index of the view named `name`.
    pub fn view_index(&self, name: &str) -> Option<usize> {
        self.views.iter().position(|v| v.name == name)
    }
}

fn note_warning(warnings: &mut Vec<String>, w: String) {
    if !warnings.contains(&w) {
        warnings.push(w);
    }
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}

/// What a value is grouped under: `None` for an empty value.
fn group_key(v: &Value) -> Option<String> {
    if is_empty(v) {
        return None;
    }
    Some(group_label(v))
}

fn group_label(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(group_label).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// Order `rows` group by group. With `order`, groups come in that order
/// (and are shown even when empty, like Obsidian's added groups);
/// otherwise by value in `g`'s direction, notes without a value last.
/// Within a group the rows keep their order.
fn group_rows(rows: Vec<Row>, g: &Sort, order: Option<&[Value]>) -> (Vec<Row>, Vec<Group>) {
    let mut buckets: Vec<(Option<String>, Value, Vec<Row>)> = Vec::new();
    if let Some(order) = order {
        for v in order {
            let key = group_key(v);
            if !buckets.iter().any(|(k, ..)| *k == key) {
                let value = if key.is_none() {
                    Value::Null
                } else {
                    v.clone()
                };
                buckets.push((key, value, Vec::new()));
            }
        }
    }
    for r in rows {
        let value = r.values[&g.property].clone();
        let key = group_key(&value);
        match buckets.iter_mut().find(|(k, ..)| *k == key) {
            Some((.., rs)) => rs.push(r),
            None => {
                let value = if key.is_none() { Value::Null } else { value };
                buckets.push((key, value, vec![r]));
            }
        }
    }
    if order.is_none() {
        buckets.sort_by(|a, b| cmp_values(&a.1, &b.1, g.direction == "DESC"));
    }
    let (mut out, mut groups) = (Vec::new(), Vec::new());
    for (_, value, rs) in buckets {
        let start = out.len();
        out.extend(rs);
        groups.push(Group {
            label: group_label(&value),
            value,
            rows: (start..out.len()).collect(),
            summaries: Vec::new(),
        });
    }
    (out, groups)
}

/// Obsidian's default summaries, by name (any case). `None` for a name
/// that is not one.
pub fn builtin_summary(name: &str, values: &[Value]) -> Option<Value> {
    let numbers: Vec<f64> = values
        .iter()
        .filter_map(|v| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        })
        .collect();
    let dates: Vec<(i64, &str)> = values
        .iter()
        .filter_map(|v| {
            let s = v.as_str()?;
            Some((expr::parse_date(s)?, s))
        })
        .collect();
    let num = |n: f64| -> Value {
        if n.fract() == 0.0 && n.abs() < 9e15 {
            Value::from(n as i64)
        } else {
            serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
        }
    };
    let or_null = |n: Option<f64>| n.map_or(Value::Null, num);
    let count = |n: usize| Value::from(n);
    let mean = || (!numbers.is_empty()).then(|| numbers.iter().sum::<f64>() / numbers.len() as f64);
    let max = numbers.iter().copied().reduce(f64::max);
    let min = numbers.iter().copied().reduce(f64::min);
    Some(match name.to_ascii_lowercase().as_str() {
        "average" => or_null(mean()),
        "min" => or_null(min),
        "max" => or_null(max),
        "sum" => num(numbers.iter().sum()),
        "median" => {
            let mut sorted = numbers.clone();
            sorted.sort_by(f64::total_cmp);
            let n = sorted.len();
            or_null(match n {
                0 => None,
                _ if n % 2 == 1 => Some(sorted[n / 2]),
                _ => Some((sorted[n / 2 - 1] + sorted[n / 2]) / 2.0),
            })
        }
        // Population standard deviation.
        "stddev" => or_null(mean().map(|m| {
            (numbers.iter().map(|x| (x - m).powi(2)).sum::<f64>() / numbers.len() as f64).sqrt()
        })),
        // Numbers give Max - Min; dates give the days from Earliest to
        // Latest.
        "range" => match (max, min) {
            (Some(a), Some(b)) => num(a - b),
            _ => match (
                dates.iter().map(|d| d.0).max(),
                dates.iter().map(|d| d.0).min(),
            ) {
                (Some(a), Some(b)) => Value::String(format!(
                    "{} days",
                    a.div_euclid(86_400_000) - b.div_euclid(86_400_000)
                )),
                _ => Value::Null,
            },
        },
        "earliest" => dates
            .iter()
            .min_by_key(|d| d.0)
            .map_or(Value::Null, |d| Value::String(d.1.to_owned())),
        "latest" => dates
            .iter()
            .max_by_key(|d| d.0)
            .map_or(Value::Null, |d| Value::String(d.1.to_owned())),
        "checked" => count(values.iter().filter(|v| v.as_bool() == Some(true)).count()),
        "unchecked" => count(values.iter().filter(|v| v.as_bool() == Some(false)).count()),
        "empty" => count(values.iter().filter(|v| is_empty(v)).count()),
        "filled" => count(values.iter().filter(|v| !is_empty(v)).count()),
        "unique" => {
            let mut seen: Vec<&Value> = Vec::new();
            for v in values.iter().filter(|v| !is_empty(v)) {
                if !seen.contains(&v) {
                    seen.push(v);
                }
            }
            count(seen.len())
        }
        _ => return None,
    })
}

fn matches(f: &Option<Filter>, ctx: &Ctx<'_>) -> Result<bool, BaseError> {
    fn go(f: &Filter, ctx: &Ctx<'_>) -> Result<bool, BaseError> {
        Ok(match f {
            Filter::And(fs) => {
                for f in fs {
                    if !go(f, ctx)? {
                        return Ok(false);
                    }
                }
                true
            }
            Filter::Or(fs) => {
                for f in fs {
                    if go(f, ctx)? {
                        return Ok(true);
                    }
                }
                fs.is_empty()
            }
            // Obsidian's `not:` takes a list: none of them may hold.
            Filter::Not(fs) => {
                for f in fs {
                    if go(f, ctx)? {
                        return Ok(false);
                    }
                }
                true
            }
            Filter::Expr(src, e) => ctx.truthy(e).map_err(|source| BaseError::Expr {
                expr: src.clone(),
                source,
            })?,
        })
    }
    match f {
        None => Ok(true),
        Some(f) => go(f, ctx),
    }
}

/// Order for sorting: empty values last in either direction, numbers
/// numerically, the rest as case-insensitive text.
fn cmp_values(a: &Value, b: &Value, desc: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let empty = |v: &Value| matches!(v, Value::Null) || v.as_str() == Some("");
    match (empty(a), empty(b)) {
        (true, true) => return Equal,
        (true, false) => return Greater,
        (false, true) => return Less,
        _ => {}
    }
    let o = match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Equal),
        _ => {
            let s = |v: &Value| match v {
                Value::String(s) => s.to_lowercase(),
                other => other.to_string(),
            };
            s(a).cmp(&s(b))
        }
    };
    if desc { o.reverse() } else { o }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::parse_note;

    fn notes() -> Vec<Note> {
        [
            (
                "Books/Dune.md",
                "---\ntype: Book\nstatus: reading\nrating: 5\ndue: 2026-12-10\n---\n#book",
            ),
            (
                "Books/Emma.md",
                "---\ntype: Book\nstatus: done\nrating: 3\n---\n#book",
            ),
            (
                "Books/Hyperion.md",
                "---\ntype: Book\nstatus: todo\n---\n#book",
            ),
            ("Ideas.md", "---\nstatus: todo\n---\n"),
        ]
        .iter()
        .map(|(p, t)| parse_note(Path::new(p), t))
        .collect()
    }

    fn clock() -> Clock {
        Clock {
            today: "2026-12-07".into(),
            now_ms: expr::parse_date("2026-12-07").unwrap(),
        }
    }

    const READING: &str = r#"
filters:
  and:
    - file.inFolder("Books")
    - 'type == "Book"'
formulas:
  stars: 'if(rating, rating * 2, 0)'
properties:
  status:
    displayName: Status
views:
  - type: table
    name: All books
    order: [file.name, status, note.rating, formula.stars]
    sort:
      - property: rating
        direction: DESC
  - type: kanban
    name: Board
    groupBy:
      property: note.status
      direction: ASC
    groupOrder: [todo, reading, done]
  - type: cards
    name: Unread
    filters:
      not:
        - status == "done"
    limit: 1
"#;

    #[test]
    fn runs_views() {
        let base = parse_base(READING).unwrap();
        let notes = notes();
        let r = base.run(0, &notes, &clock(), None).unwrap();
        let names: Vec<_> = r
            .rows
            .iter()
            .map(|r| r.values["file.name"].clone())
            .collect();
        assert_eq!(
            names,
            [json!("Dune.md"), json!("Emma.md"), json!("Hyperion.md")]
        );
        assert_eq!(r.columns[1].label, "Status");
        assert_eq!(r.columns[1].key, "note.status");
        assert!(r.columns[1].editable && !r.columns[0].editable);
        assert_eq!(r.rows[0].values["formula.stars"], json!(10));
        assert_eq!(r.rows[2].values["formula.stars"], json!(0));
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);

        let board = base.run(1, &notes, &clock(), None).unwrap();
        assert_eq!(
            base.views[1].group_by.as_ref().unwrap().property,
            "note.status"
        );
        assert_eq!(
            base.views[1].group_order,
            Some(vec![json!("todo"), json!("reading"), json!("done")])
        );
        assert!(
            board
                .rows
                .iter()
                .all(|r| r.values.contains_key("note.status"))
        );

        let unread = base.run(2, &notes, &clock(), None).unwrap();
        assert_eq!((unread.rows.len(), unread.total), (1, 2));
    }

    #[test]
    fn empty_base_lists_everything() {
        let base = parse_base("").unwrap();
        let r = base.run(0, &notes(), &clock(), None).unwrap();
        assert_eq!(r.rows.len(), 4);
        assert_eq!(r.views[0].kind, "table");
        let keys: Vec<_> = r.columns.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "file.name",
                "note.type",
                "note.status",
                "note.rating",
                "note.due"
            ]
        );
    }

    #[test]
    fn builtin_summaries() {
        let nums = [json!(4), json!("2"), json!(null), json!(9), json!(1)];
        let s = |name: &str, vs: &[Value]| builtin_summary(name, vs).unwrap();
        assert_eq!(s("Average", &nums), json!(4));
        assert_eq!(s("Min", &nums), json!(1));
        assert_eq!(s("Max", &nums), json!(9));
        assert_eq!(s("Sum", &nums), json!(16));
        assert_eq!(s("Range", &nums), json!(8));
        assert_eq!(s("Median", &nums), json!(3));
        assert_eq!(s("median", &[json!(5)]), json!(5));
        assert_eq!(
            s(
                "Stddev",
                &[
                    json!(2),
                    json!(4),
                    json!(4),
                    json!(4),
                    json!(5),
                    json!(5),
                    json!(7),
                    json!(9)
                ]
            ),
            json!(2)
        );
        let dates = [
            json!("2026-03-01"),
            json!("2026-01-15T09:30"),
            json!(""),
            json!("soon"),
        ];
        assert_eq!(s("Earliest", &dates), json!("2026-01-15T09:30"));
        assert_eq!(s("Latest", &dates), json!("2026-03-01"));
        assert_eq!(s("Range", &dates), json!("45 days"));
        let flags = [json!(true), json!(false), json!(true), json!(null)];
        assert_eq!(s("Checked", &flags), json!(2));
        assert_eq!(s("Unchecked", &flags), json!(1));
        assert_eq!(s("Empty", &dates), json!(1));
        assert_eq!(s("Filled", &dates), json!(3));
        assert_eq!(s("Empty", &[json!([]), json!(null), json!("x")]), json!(2));
        assert_eq!(
            s("Unique", &[json!("a"), json!("b"), json!("a"), json!(null)]),
            json!(2)
        );
        assert_eq!(s("Average", &[json!("x")]), json!(null));
        assert_eq!(s("Sum", &[]), json!(0));
        assert!(builtin_summary("Mode", &nums).is_none());
    }

    const SUMMED: &str = r#"
filters: 'type == "Book"'
summaries:
  twice: 'values.filter(value.isType("number")).sum() * 2'
views:
  - type: table
    name: Totals
    order: [file.name, rating]
    summaries:
      rating: Average
      note.status: Filled
      file.name: twice
  - type: kanban
    name: Board
    groupBy:
      property: status
      direction: ASC
    groupOrder: [todo, reading, wishlist]
    summaries:
      rating: Sum
  - type: table
    name: Grouped
    groupBy:
      property: rating
      direction: DESC
  - type: calendar
    name: Due
    date: due
"#;

    #[test]
    fn summaries_groups_and_days() {
        let base = parse_base(SUMMED).unwrap();
        let notes = notes();
        let r = base.run(0, &notes, &clock(), None).unwrap();
        let got: Vec<_> = r
            .summaries
            .iter()
            .map(|s| (s.key.as_str(), s.name.as_str(), s.value.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("note.rating", "Average", json!(4)),
                ("note.status", "Filled", json!(3)),
                ("file.name", "twice", json!(0)),
            ]
        );
        assert!(r.groups.is_empty() && r.days.is_empty());

        // Kanban: the columns `groupOrder` lists, in that order, an empty
        // one included; `done` is not listed, so Emma is hidden.
        let board = base.run(1, &notes, &clock(), None).unwrap();
        let cols: Vec<_> = board
            .groups
            .iter()
            .map(|g| {
                let names: Vec<_> = g
                    .rows
                    .iter()
                    .map(|&i| board.rows[i].title.as_str())
                    .collect();
                (g.label.as_str(), names, g.summaries[0].value.clone())
            })
            .collect();
        assert_eq!(
            cols,
            [
                ("todo", vec!["Hyperion"], json!(0)),
                ("reading", vec!["Dune"], json!(5)),
                ("wishlist", vec![], json!(0)),
            ]
        );
        assert_eq!(
            (board.total, board.summaries[0].value.clone()),
            (2, json!(5))
        );

        // Automatic group order: by value in the direction, empty last.
        let grouped = base.run(2, &notes, &clock(), None).unwrap();
        let labels: Vec<_> = grouped.groups.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["5", "3", "None"]);
        assert_eq!(grouped.groups[2].value, json!(null));
        let order: Vec<_> = grouped.rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(order, ["Dune", "Emma", "Hyperion"]);

        let due = base.run(3, &notes, &clock(), None).unwrap();
        assert_eq!(due.days.len(), 1);
        assert_eq!(due.days[0].date, "2026-12-10");
        assert_eq!(due.rows[due.days[0].rows[0]].title, "Dune");
        assert_eq!(due.undated.len(), 2);
    }

    #[test]
    fn a_block_sees_its_note_as_this() {
        let mut notes = notes();
        notes.push(parse_note(
            Path::new("People/Frank Herbert.md"),
            "---\nshelf: reading\n---\n```base\nfilters: 'status == this.shelf && file.name != this.file.name'\n```\n",
        ));
        let frank = notes.last().unwrap().clone();
        assert_eq!(frank.base_blocks.len(), 1);
        let base = parse_base(&frank.base_blocks[0]).unwrap();
        let r = base.run(0, &notes, &clock(), Some(&frank)).unwrap();
        let titles: Vec<_> = r.rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Dune"]);
        // Without a note, `this.shelf` is empty: it matches the notes with
        // no status.
        let r = base.run(0, &notes, &clock(), None).unwrap();
        let titles: Vec<_> = r.rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Frank Herbert"]);
    }

    #[test]
    fn bad_filters_are_errors() {
        assert!(parse_base("filters: 'status =='").is_err());
        assert!(parse_base("filters:\n  maybe: [x]").is_err());
        assert!(parse_base("views: [").is_err());
        let base = parse_base("filters: 'file.backlinks.contains(\"x\")'").unwrap();
        assert!(base.run(0, &notes(), &clock(), None).is_err());
    }
}
