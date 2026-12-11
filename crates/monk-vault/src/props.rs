//! Reading frontmatter values as typed properties (docs/adr/0006):
//! inference for properties with no declared type, coercion for the rest.

use monk_core::{PropType, Property, TypeSource};
use serde_json::Value;

use crate::expr::parse_date;
use crate::parse::WIKILINK;

/// Keys with a field of their own on `Note` (`tags`, `aliases`,
/// `note_type`); they are not repeated in `Note::props`.
pub(crate) const OWN_FIELDS: &[&str] = &["tags", "tag", "aliases", "alias", "type"];

/// The type Obsidian gives a property it has not seen, from its value:
/// `true` is a checkbox, `5` a number, `2026-01-02` a date, a list is a
/// list; Monk adds `link` for a value made only of wikilinks.
pub fn infer(raw: &Value) -> PropType {
    match raw {
        Value::Bool(_) => PropType::Checkbox,
        Value::Number(_) => PropType::Number,
        Value::Array(items) if !items.is_empty() && items.iter().all(is_link) => PropType::Link,
        Value::Array(_) => PropType::Multitext,
        Value::String(s) if is_link_str(s) => PropType::Link,
        Value::String(s) if as_date(s).is_some() => PropType::Date,
        Value::String(s) if as_datetime(s).is_some() => PropType::Datetime,
        _ => PropType::Text,
    }
}

/// Read `raw` as `ty`: the value and whether it fits. A value that does not
/// fit is returned as it was.
pub fn coerce(raw: &Value, ty: PropType) -> (Value, bool) {
    if is_empty(raw) {
        return (Value::Null, true);
    }
    let fits = match (ty, raw) {
        (PropType::Text, Value::String(_)) => Some(raw.clone()),
        (PropType::Text, Value::Number(n)) => Some(Value::String(n.to_string())),
        (PropType::Text, Value::Bool(b)) => Some(Value::String(b.to_string())),
        (PropType::Number, Value::Number(_)) => Some(raw.clone()),
        (PropType::Number, Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number),
        (PropType::Checkbox, Value::Bool(_)) => Some(raw.clone()),
        (PropType::Checkbox, Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        (PropType::Date, Value::String(s)) => as_date(s)
            .or_else(|| as_datetime(s).map(|dt| dt[..10].to_owned()))
            .map(Value::String),
        (PropType::Datetime, Value::String(s)) => as_datetime(s)
            .or_else(|| as_date(s).map(|d| format!("{d}T00:00:00")))
            .map(Value::String),
        (PropType::Multitext | PropType::Tags | PropType::Aliases, Value::Array(items)) => items
            .iter()
            .map(scalar_text)
            .collect::<Option<Vec<_>>>()
            .map(|v| Value::Array(v.into_iter().map(Value::String).collect())),
        (PropType::Multitext | PropType::Tags | PropType::Aliases, _) => {
            scalar_text(raw).map(|s| Value::Array(vec![Value::String(s)]))
        }
        (PropType::Link, Value::String(s)) => link_target(s).map(Value::String),
        (PropType::Link, Value::Array(items)) => items
            .iter()
            .map(|i| i.as_str().and_then(link_target))
            .collect::<Option<Vec<_>>>()
            .map(|v| Value::Array(v.into_iter().map(Value::String).collect())),
        _ => None,
    };
    match fits {
        Some(v) => (v, true),
        None => (raw.clone(), false),
    }
}

/// Every frontmatter property but those with their own `Note` field, typed
/// by inference.
pub(crate) fn inferred(frontmatter: &Value) -> Vec<Property> {
    let Value::Object(map) = frontmatter else {
        return Vec::new();
    };
    map.iter()
        .filter(|(k, _)| !OWN_FIELDS.contains(&k.to_ascii_lowercase().as_str()))
        .map(|(key, raw)| typed(key, raw, infer(raw), TypeSource::Inferred))
        .collect()
}

pub(crate) fn typed(key: &str, raw: &Value, ty: PropType, source: TypeSource) -> Property {
    let (value, valid) = coerce(raw, ty);
    Property {
        key: key.to_owned(),
        ty,
        source,
        value,
        valid,
        relation: None,
    }
}

/// The note type a `type:` value names: `Book`, or `[[Book]]`.
pub(crate) fn note_type(frontmatter: &Value) -> Option<String> {
    let raw = frontmatter.get("type")?.as_str()?.trim();
    let name = link_target(raw).unwrap_or_else(|| raw.to_owned());
    (!name.is_empty()).then_some(name)
}

fn is_empty(raw: &Value) -> bool {
    match raw {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

fn scalar_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn is_link(v: &Value) -> bool {
    v.as_str().is_some_and(is_link_str)
}

fn is_link_str(s: &str) -> bool {
    link_target(s).is_some()
}

/// The target of a value that is exactly one wikilink, `[[Jane|J.]]` ->
/// `Jane`.
fn link_target(s: &str) -> Option<String> {
    let s = s.trim();
    let cap = WIKILINK.captures(s)?;
    let whole = cap.get(0)?;
    (whole.start() == 0 && whole.end() == s.len() && &cap[1] != "!")
        .then(|| cap[2].trim().to_owned())
        .filter(|t| !t.is_empty())
}

/// `YYYY-MM-DD`, a valid date and nothing else.
fn as_date(s: &str) -> Option<String> {
    let s = s.trim();
    (s.len() == 10 && parse_date(s).is_some()).then(|| s.to_owned())
}

/// `YYYY-MM-DDTHH:MM[:SS]` (or a space for `T`), normalized to
/// `YYYY-MM-DDTHH:MM:SS`.
fn as_datetime(s: &str) -> Option<String> {
    let s = s.trim();
    let date = as_date(s.get(..10)?)?;
    let sep = s.get(10..11)?;
    if sep != "T" && sep != " " {
        return None;
    }
    let time = s.get(11..)?;
    let time = time.strip_suffix('Z').unwrap_or(time);
    let parts: Vec<&str> = time.split(':').collect();
    let num = |p: &str, max: u32| p.len() == 2 && p.parse::<u32>().is_ok_and(|n| n <= max);
    let ok = match parts[..] {
        [h, m] => num(h, 23) && num(m, 59),
        [h, m, sec] => {
            let sec = sec.split('.').next().unwrap_or(sec);
            num(h, 23) && num(m, 59) && num(sec, 59)
        }
        _ => false,
    };
    if !ok {
        return None;
    }
    let secs = parts.get(2).map_or("00", |s| s.get(..2).unwrap_or("00"));
    Some(format!("{date}T{}:{}:{secs}", parts[0], parts[1]))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn inference_follows_obsidian() {
        for (raw, ty) in [
            (json!(true), PropType::Checkbox),
            (json!(4.5), PropType::Number),
            (json!("2026-11-28"), PropType::Date),
            (json!("2026-11-28T09:30"), PropType::Datetime),
            (json!("2026-13-01"), PropType::Text),
            (json!("[[Frank Herbert]]"), PropType::Link),
            (json!(["[[A]]", "[[B|b]]"]), PropType::Link),
            (json!(["[[A]]", "b"]), PropType::Multitext),
            (json!([]), PropType::Multitext),
            (json!("see [[A]]"), PropType::Text),
            (json!(null), PropType::Text),
            (json!({"a": 1}), PropType::Text),
        ] {
            assert_eq!(infer(&raw), ty, "{raw}");
        }
    }

    #[test]
    fn coercion_table() {
        use PropType::*;
        let ok = |raw: Value, ty, want: Value| {
            assert_eq!(coerce(&raw, ty), (want, true), "{raw} as {ty}");
        };
        let bad = |raw: Value, ty| {
            assert_eq!(coerce(&raw, ty), (raw.clone(), false), "{raw} as {ty}");
        };
        ok(json!("x"), Text, json!("x"));
        ok(json!(5), Text, json!("5"));
        ok(json!(null), Number, json!(null));
        ok(json!(""), Date, json!(null));
        ok(json!([]), Link, json!(null));
        bad(json!(["a"]), Text);
        ok(json!(5), Number, json!(5));
        ok(json!(" 4.5 "), Number, json!(4.5));
        bad(json!("five"), Number);
        ok(json!("TRUE"), Checkbox, json!(true));
        bad(json!("yes"), Checkbox);
        bad(json!(1), Checkbox);
        ok(json!("2026-11-28"), Date, json!("2026-11-28"));
        ok(json!("2026-11-28 10:00"), Date, json!("2026-11-28"));
        bad(json!("28/11/2026"), Date);
        bad(json!("2026-02-31x"), Date);
        ok(json!("2026-11-28"), Datetime, json!("2026-11-28T00:00:00"));
        ok(
            json!("2026-11-28T10:05:09.5Z"),
            Datetime,
            json!("2026-11-28T10:05:09"),
        );
        bad(json!("2026-11-28T25:00"), Datetime);
        ok(json!(["a", 2, true]), Multitext, json!(["a", "2", "true"]));
        ok(json!("solo"), Tags, json!(["solo"]));
        bad(json!([["nested"]]), Aliases);
        ok(json!("[[Jane|J.]]"), Link, json!("Jane"));
        ok(json!(["[[A]]", "[[B#h]]"]), Link, json!(["A", "B"]));
        bad(json!("Jane"), Link);
        bad(json!(["[[A]]", "B"]), Link);
        bad(json!("![[A]]"), Link);
    }

    #[test]
    fn types_and_own_fields() {
        let fm = json!({"type": "[[Book]]", "tags": ["x"], "rating": 5, "Alias": "y"});
        assert_eq!(note_type(&fm).as_deref(), Some("Book"));
        let props = inferred(&fm);
        assert_eq!(props.len(), 1);
        assert_eq!(props[0].key, "rating");
        assert_eq!(props[0].ty, PropType::Number);
        assert_eq!(note_type(&json!({"type": "  "})), None);
        assert_eq!(note_type(&json!({"type": 3})), None);
    }
}
