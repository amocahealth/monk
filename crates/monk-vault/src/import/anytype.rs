//! AnyType's Markdown export: one `.md` per object, attachments in a
//! `files/` folder, links between objects as relative Markdown links.
//! Since desktop 0.47.4 the export can carry properties as YAML
//! frontmatter; the object's type (`Type`, `Object type` or `type`)
//! becomes the note's `type:`, and every type in use gets a definition in
//! `.monk/types/` with its properties' kinds. `*.schema.json` files, when
//! the export has them, give those kinds precisely; otherwise they are
//! read from the values.
//!
//! Built from AnyType's documented behaviour and hand-made exports; a
//! field the export names differently is kept as an ordinary property.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use monk_core::PropType;
use regex::Regex;
use serde_json::Value;

use super::{
    Converted, ImportError, Out, OutKind, read, read_text, rewrite_links, type_toml, under, unique,
    walk, with_props,
};

/// An object id after the name: a content id (`bafy…`), a hex id or a UUID.
static ID_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.+?)[ _-](?:[a-z2-7]{40,}|[0-9a-f]{24,32}|[0-9a-f]{8}-[0-9a-f-]{27})$")
        .expect("valid regex")
});

const TYPE_KEYS: [&str; 3] = ["type", "object type", "object_type"];

fn clean(segment: &str) -> String {
    let (stem, ext) = match segment.rsplit_once('.') {
        Some((s, e)) if !e.contains(' ') && e.len() <= 5 => (s, format!(".{e}")),
        _ => (segment, String::new()),
    };
    match ID_SUFFIX.captures(stem) {
        Some(c) => format!("{}{ext}", c[1].trim()),
        None => segment.to_owned(),
    }
}

fn type_name(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.as_str(),
        Value::Array(a) => a.first()?.as_str()?,
        _ => return None,
    };
    let s = s
        .trim()
        .trim_start_matches("[[")
        .trim_end_matches("]]")
        .trim();
    let s = crate::file_stem_for(s);
    (!s.is_empty()).then_some(s)
}

pub(crate) fn convert(src: &Path, into: &str) -> Result<Converted, ImportError> {
    let files = walk(src)?;
    let mut done = Converted::default();
    let mut taken = HashSet::new();
    let mut moved: HashMap<String, String> = HashMap::new();
    let mut schemas: BTreeMap<String, Vec<(String, PropType)>> = BTreeMap::new();
    for f in &files {
        if f.to_ascii_lowercase().ends_with(".schema.json") {
            match schema(&read_text(src, f)?) {
                Some((name, props)) => {
                    schemas.insert(name, props);
                }
                None => done
                    .skipped
                    .push((f.clone(), "not a type schema Monk can read".into())),
            }
            continue;
        }
        let rel = f.split('/').map(clean).collect::<Vec<_>>().join("/");
        moved.insert(f.clone(), unique(under(into, &rel), &mut taken));
    }

    // Type → its properties, as first seen.
    let mut seen: BTreeMap<String, Vec<(String, PropType)>> = BTreeMap::new();
    let mut order: Vec<&String> = moved.keys().collect();
    order.sort();
    for f in order {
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
        let (fm, body) = crate::parse::split_frontmatter(&text);
        let mut props: Vec<(String, Value)> = Vec::new();
        let mut note_type = None;
        if let Value::Object(map) = fm {
            for (k, v) in map {
                if TYPE_KEYS.contains(&k.to_lowercase().as_str()) && note_type.is_none() {
                    note_type = type_name(&v);
                    if note_type.is_some() {
                        continue;
                    }
                }
                props.push((k, v));
            }
        } else if text.starts_with("---") && body == text {
            done.warnings.push(format!(
                "{f}: frontmatter that is not YAML was kept as text"
            ));
        }
        if let Some(t) = &note_type {
            let known = seen.entry(t.clone()).or_default();
            for (k, v) in &props {
                if v.is_null() || known.iter().any(|(n, _)| n == k) {
                    continue;
                }
                known.push((k.clone(), crate::props::infer(v)));
            }
            props.insert(0, ("type".into(), Value::String(t.clone())));
        }
        let body = rewrite_links(&body, f, &moved);
        let body = if body.ends_with('\n') {
            body
        } else {
            format!("{body}\n")
        };
        done.out.push(Out {
            path: to,
            content: with_props(&body, &props).into_bytes(),
            kind: OutKind::Note,
        });
    }
    for (name, inferred) in seen {
        let props = schemas.remove(&name).unwrap_or(inferred);
        done.out.push(Out {
            path: format!("{}/types/{name}.toml", monk_core::MONK_DIR),
            content: type_toml(&props).into_bytes(),
            kind: OutKind::Type,
        });
    }
    for name in schemas.into_keys() {
        done.warnings.push(format!(
            "type {name} has a schema but no object of it was exported"
        ));
    }
    Ok(done)
}

/// A JSON Schema of an object type: its title and its properties' kinds.
fn schema(text: &str) -> Option<(String, Vec<(String, PropType)>)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let name = crate::file_stem_for(v.get("title")?.as_str()?);
    let Value::Object(props) = v.get("properties")? else {
        return None;
    };
    let mut out = Vec::new();
    for (k, p) in props {
        if TYPE_KEYS.contains(&k.to_lowercase().as_str()) {
            continue;
        }
        let format = p.get("format").and_then(Value::as_str).unwrap_or_default();
        let ty = match (
            p.get("type").and_then(Value::as_str).unwrap_or_default(),
            format,
        ) {
            ("string", "date") => PropType::Date,
            ("string", "date-time") => PropType::Datetime,
            ("number" | "integer", _) => PropType::Number,
            ("boolean", _) => PropType::Checkbox,
            ("array", _) => PropType::Multitext,
            _ => PropType::Text,
        };
        out.push((k.clone(), ty));
    }
    Some((name, out))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn anytype_export_becomes_typed_notes() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path();
        let cid = "bafyreiabcdefghijklmnopqrstuvwxyz234567abcdefghijklmnop";
        let files = [
            (format!("Dune_{cid}.md"), "---\nType: Book\nRating: 5\nFinished: 2024-01-15\nTags: [classic]\n---\n# Dune\nBy [Frank Herbert](Frank%20Herbert.md). ![cover](files/cover.png)\n".to_owned()),
            ("Frank Herbert.md".to_owned(), "---\nObject type: Person\nBorn: 1920-10-08\n---\n# Frank Herbert\n".to_owned()),
            ("Plain.md".to_owned(), "# Plain\nNo properties.".to_owned()),
            ("files/cover.png".to_owned(), "PNG".to_owned()),
            ("schemas/person.schema.json".to_owned(), r#"{"title":"Person","type":"object","properties":{"Object type":{"type":"string"},"Born":{"type":"string","format":"date"},"Alive":{"type":"boolean"}}}"#.to_owned()),
        ];
        for (p, t) in &files {
            let path = src.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, t).unwrap();
        }
        let done = convert(src, "AnyType").unwrap();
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
            get("AnyType/Dune.md"),
            "---\ntype: Book\nRating: 5\nFinished: 2024-01-15\nTags:\n  - classic\n---\n# Dune\nBy [[AnyType/Frank Herbert]]. ![[AnyType/files/cover.png]]\n"
        );
        assert_eq!(get("AnyType/Plain.md"), "# Plain\nNo properties.\n");
        assert_eq!(get("AnyType/files/cover.png"), "PNG");
        let book = get(".monk/types/Book.toml");
        assert!(
            book.contains("\"Rating\" = \"number\"") && book.contains("\"Finished\" = \"date\""),
            "{book}"
        );
        let person = get(".monk/types/Person.toml");
        assert!(
            person.contains("\"Born\" = \"date\"") && person.contains("\"Alive\" = \"checkbox\""),
            "{person}"
        );
        let parsed: toml::Value = toml::from_str(&book).unwrap();
        assert_eq!(parsed["properties"]["Rating"].as_str(), Some("number"));
    }
}
