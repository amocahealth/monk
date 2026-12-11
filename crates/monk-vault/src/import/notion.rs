//! Notion's "Markdown & CSV" export: pages as `Title <32 hex>.md`, a
//! page's subpages in a folder of the same name, databases as
//! `Name <id>.csv` (and `_all.csv`) next to a folder of row pages whose
//! properties are `Key: Value` lines under the title.
//!
//! The ids go from file and folder names, links follow, a database's row
//! pages get their properties as frontmatter, and each database becomes a
//! `.base` table over its rows.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use chrono::{NaiveDate, NaiveDateTime};
use regex::Regex;
use serde_json::Value;

use super::{
    Converted, ImportError, Out, OutKind, folder_of, join, percent_decode, read, read_text,
    rewrite_links, under, unique, walk, wiki, with_props,
};

static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?) ?[0-9a-f]{32}(_all)?$").expect("valid regex"));
static RELATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+?) \(([^()]+\.md)\)$").expect("valid regex"));
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-?\d+(\.\d+)?$").expect("valid regex"));

/// A name without Notion's id.
fn clean(segment: &str) -> String {
    let (stem, ext) = match segment.rsplit_once('.') {
        Some((s, e)) if !e.contains(' ') && e.len() <= 5 => (s, format!(".{e}")),
        _ => (segment, String::new()),
    };
    match ID.captures(stem) {
        Some(c) if !c[1].trim().is_empty() => format!("{}{ext}", c[1].trim()),
        _ => segment.to_owned(),
    }
}

fn clean_path(rel: &str) -> String {
    rel.split('/').map(clean).collect::<Vec<_>>().join("/")
}

struct Database {
    /// Source path of the CSV used.
    csv: String,
    /// Source folder of its row pages.
    rows: String,
    columns: Vec<String>,
}

pub(crate) fn convert(src: &Path, into: &str) -> Result<Converted, ImportError> {
    let files = walk(src)?;
    let mut done = Converted::default();

    // Databases: prefer `_all.csv` (every row) over the view's CSV.
    let mut dbs: Vec<Database> = Vec::new();
    for f in files
        .iter()
        .filter(|f| f.to_ascii_lowercase().ends_with(".csv"))
    {
        let stem = &f[..f.len() - 4];
        let all = stem.ends_with("_all");
        let base = stem.strip_suffix("_all").unwrap_or(stem);
        if !all && files.iter().any(|g| g == &format!("{base}_all.csv")) {
            done.skipped.push((
                f.clone(),
                "a view of a database also exported in full (_all.csv)".into(),
            ));
            continue;
        }
        let text = read_text(src, f)?;
        let columns = csv_row(
            text.lines()
                .next()
                .unwrap_or_default()
                .trim_start_matches('\u{feff}'),
        );
        dbs.push(Database {
            csv: f.clone(),
            rows: base.to_owned(),
            columns,
        });
    }

    // Where everything goes.
    let mut taken = HashSet::new();
    let mut moved: HashMap<String, String> = HashMap::new();
    for f in files
        .iter()
        .filter(|f| !f.to_ascii_lowercase().ends_with(".csv"))
    {
        moved.insert(f.clone(), unique(under(into, &clean_path(f)), &mut taken));
    }

    for f in &files {
        if f.to_ascii_lowercase().ends_with(".csv") {
            continue;
        }
        let to = moved[f].clone();
        if !f.to_ascii_lowercase().ends_with(".md") {
            done.out.push(Out {
                path: to,
                content: read(src, f)?,
                kind: OutKind::File,
            });
            continue;
        }
        let text = read_text(src, f)?;
        let db = dbs.iter().find(|d| folder_of(f) == d.rows);
        let (props, body) = match db {
            Some(db) => row_properties(&text, &db.columns, f, &moved),
            None => (Vec::new(), text),
        };
        let body = rewrite_links(&body, f, &moved);
        done.out.push(Out {
            path: to,
            content: with_props(&body, &props).into_bytes(),
            kind: OutKind::Note,
        });
    }

    for db in &dbs {
        let name = clean(
            db.csv
                .rsplit('/')
                .next()
                .unwrap_or(&db.csv)
                .trim_end_matches(".csv"),
        );
        let folder = under(into, &clean_path(&db.rows));
        let path = unique(
            format!("{}/{name}.base", folder_of(&folder))
                .trim_start_matches('/')
                .to_owned(),
            &mut taken,
        );
        done.out.push(Out {
            path,
            content: base_yaml(&name, &folder, &db.columns).into_bytes(),
            kind: OutKind::File,
        });
    }
    Ok(done)
}

/// The `Key: Value` lines under a row page's title whose keys are the
/// database's columns, as properties; and the page without them.
fn row_properties(
    text: &str,
    columns: &[String],
    from: &str,
    moved: &HashMap<String, String>,
) -> (Vec<(String, Value)>, String) {
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    if lines.first().is_some_and(|l| l.starts_with("# ")) {
        i = 1;
    }
    while lines.get(i).is_some_and(|l| l.trim().is_empty()) {
        i += 1;
    }
    let start = i;
    let mut props = Vec::new();
    while let Some(line) = lines.get(i) {
        let Some((k, v)) = line.split_once(": ") else {
            break;
        };
        if !columns.iter().any(|c| c == k) {
            break;
        }
        props.push((k.to_owned(), value(k, v.trim(), from, moved)));
        i += 1;
    }
    if props.is_empty() {
        return (props, text.to_owned());
    }
    let mut body: Vec<&str> = lines[..start].to_vec();
    body.extend(lines[i..].iter().skip_while(|l| l.trim().is_empty()));
    let mut body = body.join("\n");
    body.push('\n');
    (props, body)
}

fn value(key: &str, raw: &str, from: &str, moved: &HashMap<String, String>) -> Value {
    if raw.is_empty() {
        return Value::Null;
    }
    let parts: Vec<&str> = raw.split(", ").collect();
    if parts.iter().all(|p| RELATION.is_match(p)) {
        let links: Vec<Value> = parts
            .iter()
            .map(|p| {
                let c = RELATION.captures(p).expect("matched");
                let target = join(folder_of(from), &percent_decode(&c[2]))
                    .and_then(|s| moved.get(&s).cloned());
                match target {
                    Some(to) => Value::String(wiki(&to, None, &c[1], false)),
                    None => Value::String(format!("[[{}]]", &c[1])),
                }
            })
            .collect();
        return if links.len() == 1 {
            links.into_iter().next().expect("one")
        } else {
            Value::Array(links)
        };
    }
    match raw {
        "Yes" => return Value::Bool(true),
        "No" => return Value::Bool(false),
        _ => {}
    }
    if NUMBER.is_match(raw)
        && let Ok(n) = raw.parse::<f64>()
    {
        return serde_json::Number::from_f64(n).map_or(Value::String(raw.into()), |n| {
            if n.as_f64()
                .is_some_and(|f| f.fract() == 0.0 && f.abs() < 1e15)
            {
                Value::from(n.as_f64().expect("f64") as i64)
            } else {
                Value::Number(n)
            }
        });
    }
    if let Ok(d) = NaiveDate::parse_from_str(raw, "%B %d, %Y") {
        return Value::String(d.format("%Y-%m-%d").to_string());
    }
    if let Ok(t) = NaiveDateTime::parse_from_str(raw, "%B %d, %Y %I:%M %p") {
        return Value::String(t.format("%Y-%m-%dT%H:%M:%S").to_string());
    }
    if key.eq_ignore_ascii_case("tags") {
        return Value::Array(
            parts
                .iter()
                .map(|p| Value::String(p.replace(' ', "-")))
                .collect(),
        );
    }
    Value::String(raw.to_owned())
}

/// A `.base` table of a database's rows, its columns in order.
fn base_yaml(name: &str, folder: &str, columns: &[String]) -> String {
    let q = |s: &str| serde_json::to_string(s).expect("a string serializes");
    let mut out = format!(
        "# Imported from Notion: the database {name}.\nfilters:\n  and:\n    - {}\nviews:\n  - type: table\n    name: {}\n    order:\n      - file.name\n",
        q(&format!("file.inFolder({})", q(folder))),
        q(name),
    );
    for c in columns.iter().skip(1) {
        out.push_str(&format!("      - {}\n", q(c)));
    }
    out
}

/// One CSV line's fields (quotes and doubled quotes understood).
fn csv_row(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut field)),
            (c, _) => field.push(c),
        }
    }
    out.push(field);
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn notion_export_becomes_notes_and_a_base() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path();
        let id = |n: u8| format!("{:032x}", u128::from(n) + 0xabc0);
        let files = [
            (format!("Home {}.md", id(1)), format!("# Home\n\nSee [Reading](Home%20{}/Reading%20{}.md) and ![cover](Home%20{}/cover.png).\n", id(1), id(2), id(1))),
            (format!("Home {}/Reading {}.md", id(1), id(2)), "# Reading\n\nMy list.\n".to_owned()),
            (format!("Home {}/cover.png", id(1)), "PNG".to_owned()),
            (format!("Home {}/Books {}.csv", id(1), id(3)), "Name,Status,Rating,Read,Finished,Author,Tags\nDune,Done,5,Yes,\"January 15, 2024\",Herbert,sci fi\n".to_owned()),
            (format!("Home {}/Books {}_all.csv", id(1), id(3)), "\u{feff}Name,Status,Rating,Read,Finished,Author,Tags\nDune,Done,5,Yes,\"January 15, 2024\",Herbert,sci fi\n".to_owned()),
            (format!("Home {}/Books {}/Dune {}.md", id(1), id(3), id(4)), format!("# Dune\n\nStatus: Done\nRating: 5\nRead: Yes\nFinished: January 15, 2024\nAuthor: Herbert ({}.md)\nTags: sci fi, classic\n\nNote: not a property.\n", "Herbert%20".to_owned() + &id(5))),
            (format!("Home {}/Books {}/Herbert {}.md", id(1), id(3), id(5)), "# Herbert\n".to_owned()),
        ];
        for (p, t) in &files {
            let path = src.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, t).unwrap();
        }
        let done = convert(src, "Notion").unwrap();
        let get = |p: &str| {
            let o = done.out.iter().find(|o| o.path == p).unwrap_or_else(|| {
                panic!(
                    "no {p}: {:?}",
                    done.out.iter().map(|o| &o.path).collect::<Vec<_>>()
                )
            });
            String::from_utf8(o.content.clone()).unwrap()
        };
        assert_eq!(
            get("Notion/Home.md"),
            "# Home\n\nSee [[Notion/Home/Reading]] and ![[Notion/Home/cover.png]].\n"
        );
        assert_eq!(get("Notion/Home/cover.png"), "PNG");
        assert_eq!(
            get("Notion/Home/Books/Dune.md"),
            "---\nStatus: Done\nRating: 5\nRead: true\nFinished: 2024-01-15\nAuthor: \"[[Notion/Home/Books/Herbert]]\"\nTags:\n  - sci-fi\n  - classic\n---\n# Dune\n\nNote: not a property.\n"
        );
        let base = get("Notion/Home/Books.base");
        assert!(
            base.contains("- \"file.inFolder(\\\"Notion/Home/Books\\\")\""),
            "{base}"
        );
        assert!(base.contains("      - \"Rating\"\n"));
        assert_eq!(done.skipped.len(), 1, "the view CSV");
        let parsed = crate::base::parse_base(&base);
        assert!(parsed.is_ok(), "{parsed:?}");
    }
}
