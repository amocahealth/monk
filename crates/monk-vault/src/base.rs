//! Database views: Obsidian `.base` files (YAML), evaluated over a scan.
//!
//! Read keys: `filters`, `formulas`, `properties.*.displayName` and, per
//! view, `type`, `name`, `filters`, `order`, `sort`, `groupBy`,
//! `groupOrder`, `limit`, plus Monk's `image` (cards) and `date`
//! (calendar). Unknown keys are ignored here and kept in the file, because
//! the app edits `.base` files as text. `summaries` are not computed yet.

use std::collections::{BTreeMap, HashMap};

use monk_core::Note;
use serde::Serialize;
use serde_json::{Map, Value};
use yaml_rust2::{Yaml, YamlLoader};

use crate::expr::{self, Ctx, Expr, ExprError};

#[derive(Debug, thiserror::Error)]
pub enum BaseError {
    #[error("not valid YAML: {0}")]
    Yaml(String),
    #[error("{0}")]
    Shape(String),
    #[error("in `{expr}`: {source}")]
    Expr { expr: String, source: ExprError },
    #[error("no view {0}")]
    NoView(String),
}

#[derive(Debug, Clone)]
pub enum Filter {
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Vec<Filter>),
    Expr(String, Expr),
}

#[derive(Debug, Clone, Serialize)]
pub struct Sort {
    pub property: String,
    /// `ASC` or `DESC`.
    pub direction: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// `table`, `cards`, `list`, `kanban`, `calendar` (Monk), or a type
    /// another app added.
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(skip)]
    pub filters: Option<Filter>,
    pub order: Vec<String>,
    pub sort: Vec<Sort>,
    #[serde(rename = "groupBy")]
    pub group_by: Option<Sort>,
    /// Shown groups in this order; `null` stands for "no value".
    #[serde(rename = "groupOrder")]
    pub group_order: Option<Vec<Value>>,
    pub limit: Option<usize>,
    /// Cards: the property holding a cover image.
    pub image: Option<String>,
    /// Calendar: the date property that places a note on a day.
    pub date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Base {
    pub filters: Option<Filter>,
    pub formulas: HashMap<String, Expr>,
    pub display_names: BTreeMap<String, String>,
    pub views: Vec<View>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Column {
    /// Canonical key: `file.name`, `note.status`, `formula.x`.
    pub key: String,
    pub label: String,
    /// Only note properties can be edited from a view.
    pub editable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub path: String,
    pub id: String,
    pub title: String,
    pub hash: String,
    /// Canonical key -> value, for every column plus the view's group, image
    /// and date properties.
    pub values: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BaseResult {
    pub views: Vec<View>,
    /// Index into `views` of the view that was run.
    pub view: usize,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// Rows before `limit` was applied.
    pub total: usize,
    pub warnings: Vec<String>,
}

/// `status` and `note.status` are the same property.
pub fn canonical(key: &str) -> String {
    let key = key.trim();
    match key.split_once('.') {
        Some(("file" | "note" | "formula", _)) => key.to_owned(),
        _ => format!("note.{key}"),
    }
}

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
    Ok(View {
        kind: v["type"].as_str().unwrap_or("table").to_owned(),
        name: scalar_string(&v["name"]).unwrap_or_else(|| format!("View {}", i + 1)),
        filters: parse_filter(&v["filters"])?,
        order: strings(&v["order"]).iter().map(|k| canonical(k)).collect(),
        sort,
        group_by: sort_of(&v["groupBy"]),
        group_order,
        limit: v["limit"]
            .as_i64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n > 0),
        image: scalar_string(&v["image"]).map(|k| canonical(&k)),
        date: scalar_string(&v["date"]).map(|k| canonical(&k)),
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

fn yaml_to_json(y: &Yaml) -> Value {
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
    pub today: String,
    pub now_ms: i64,
}

impl Base {
    /// Run view `view` (by index, or the first) over `notes`.
    pub fn run(&self, view: usize, notes: &[Note], clock: &Clock) -> Result<BaseResult, BaseError> {
        let v = self
            .views
            .get(view)
            .ok_or_else(|| BaseError::NoView(view.to_string()))?;
        let mut warnings = Vec::new();

        let mut rows: Vec<(&Note, Ctx)> = Vec::new();
        for note in notes {
            let ctx = Ctx {
                note,
                formulas: &self.formulas,
                today: &clock.today,
                now_ms: clock.now_ms,
                depth: 0,
            };
            if matches(&self.filters, &ctx)? && matches(&v.filters, &ctx)? {
                rows.push((note, ctx));
            }
        }

        // Columns: the view's order, else the name plus every property seen
        // (alphabetical: the frontmatter parser does not keep key order).
        let mut keys = v.order.clone();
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
        for s in &v.sort {
            if !wanted.contains(&s.property) {
                wanted.push(s.property.clone());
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
        let total = out.len();
        if let Some(limit) = v.limit {
            out.truncate(limit);
        }
        Ok(BaseResult {
            views: self.views.clone(),
            view,
            columns,
            rows: out,
            total,
            warnings,
        })
    }

    pub fn view_index(&self, name: &str) -> Option<usize> {
        self.views.iter().position(|v| v.name == name)
    }
}

fn matches(f: &Option<Filter>, ctx: &Ctx) -> Result<bool, BaseError> {
    fn go(f: &Filter, ctx: &Ctx) -> Result<bool, BaseError> {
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
        let r = base.run(0, &notes, &clock()).unwrap();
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

        let board = base.run(1, &notes, &clock()).unwrap();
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

        let unread = base.run(2, &notes, &clock()).unwrap();
        assert_eq!((unread.rows.len(), unread.total), (1, 2));
    }

    #[test]
    fn empty_base_lists_everything() {
        let base = parse_base("").unwrap();
        let r = base.run(0, &notes(), &clock()).unwrap();
        assert_eq!(r.rows.len(), 4);
        assert_eq!(r.views[0].kind, "table");
        let keys: Vec<_> = r.columns.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "file.name",
                "note.due",
                "note.rating",
                "note.status",
                "note.type"
            ]
        );
    }

    #[test]
    fn bad_filters_are_errors() {
        assert!(parse_base("filters: 'status =='").is_err());
        assert!(parse_base("filters:\n  maybe: [x]").is_err());
        assert!(parse_base("views: [").is_err());
        let base = parse_base("filters: 'file.backlinks.contains(\"x\")'").unwrap();
        assert!(base.run(0, &notes(), &clock()).is_err());
    }
}
