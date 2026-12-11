//! The property panel's logic: each frontmatter property as a typed field,
//! what a field's text means as a value of its type, and the values to
//! suggest while typing. Writing goes through the note's text
//! ([`with_property`]), so the editor's hash-checked save keeps working.

use monk_core::{PropType, Property};
use monk_vault::frontmatter;
use serde::Serialize;
use serde_json::{Number, Value};

use crate::App;

/// One property as the panel shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    /// The frontmatter key.
    pub key: String,
    /// The property's type.
    pub ty: PropType,
    /// The value as the field's text: `a, b` for a list, `2026-12-08` for
    /// a date, `[[Note]]` for a link.
    pub text: String,
    /// For a checkbox.
    pub checked: bool,
    /// Whether the saved value fits the type (a field that does not is
    /// marked, and its raw value shown).
    pub valid: bool,
}

impl Field {
    fn of(p: &Property) -> Field {
        Field {
            key: p.key.clone(),
            ty: p.ty,
            text: input_text(p.ty, &p.value),
            checked: p.value == Value::Bool(true),
            valid: p.valid,
        }
    }
}

impl App {
    /// The properties of note `path` whose text is `text` (the editor's,
    /// which may be newer than the saved file), typed by `types.json` and
    /// the note's type.
    pub fn property_fields(&self, path: &str, text: &str) -> Vec<Field> {
        let mut note = monk_vault::parse_note(std::path::Path::new(path), text);
        self.vault.schema().apply(&mut note);
        let Value::Object(map) = &note.frontmatter else {
            return Vec::new();
        };
        // In the note's order. Tags, aliases and the type are the note's
        // own fields, not typed properties, but are edited the same way.
        map.iter()
            .map(|(key, raw)| {
                let own = match key.to_ascii_lowercase().as_str() {
                    "tags" | "tag" => Some(PropType::Tags),
                    "aliases" | "alias" => Some(PropType::Aliases),
                    "type" => Some(PropType::Text),
                    _ => None,
                };
                match own {
                    Some(ty) => {
                        let value = match (ty.is_list(), raw) {
                            (true, Value::String(s)) => Value::Array(
                                s.split(',')
                                    .map(|t| Value::String(t.trim().to_owned()))
                                    .collect(),
                            ),
                            _ => raw.clone(),
                        };
                        Field {
                            key: key.clone(),
                            ty,
                            text: input_text(ty, &value),
                            checked: false,
                            valid: true,
                        }
                    }
                    None => note.props.iter().find(|p| &p.key == key).map_or_else(
                        || Field {
                            key: key.clone(),
                            ty: PropType::Text,
                            text: scalar(raw),
                            checked: false,
                            valid: true,
                        },
                        Field::of,
                    ),
                }
            })
            .collect()
    }

    /// What to suggest for property `key` of type `ty`: values other notes
    /// use (each list item on its own), and for a link the notes' titles as
    /// `[[links]]`. At most `limit`, best first for `typed`.
    pub fn property_suggestions(
        &self,
        key: &str,
        ty: PropType,
        typed: &str,
        limit: usize,
    ) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        let mut push = |s: String| {
            if !s.is_empty() && !seen.contains(&s) {
                seen.push(s);
            }
        };
        for n in self.notes().iter() {
            let Value::Object(m) = &n.frontmatter else {
                continue;
            };
            let Some((_, v)) = m.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) else {
                continue;
            };
            match v {
                Value::Array(items) => items.iter().map(scalar).for_each(&mut push),
                other => push(scalar(other)),
            }
        }
        if ty == PropType::Link {
            for n in self.notes().iter() {
                push(format!("[[{}]]", n.title));
            }
        }
        if ty == PropType::Tags {
            seen = seen
                .into_iter()
                .map(|t| t.trim_start_matches('#').to_owned())
                .collect();
        }
        // Suggest for the item being typed: the text after the last comma.
        let last = if ty.is_list() || ty == PropType::Link {
            typed.rsplit(',').next().unwrap_or("").trim()
        } else {
            typed.trim()
        };
        let mut scored: Vec<(f64, String)> = seen
            .into_iter()
            .filter_map(|s| {
                if last.is_empty() {
                    return Some((0.0, s));
                }
                let score = fuzzy(last, &s)?;
                Some((score, s))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        // Whole field texts, so the field's own completion list matches:
        // `a, b, Du` → `a, b, Dune`.
        let head = match typed.rfind(',') {
            Some(i) if ty.is_list() || ty == PropType::Link => {
                format!("{}, ", typed[..i].trim_end())
            }
            _ => String::new(),
        };
        scored
            .into_iter()
            .take(limit)
            .map(|(_, s)| format!("{head}{s}"))
            .collect()
    }
}

/// A subsequence match of `query` in `text`, case ignored: higher for a
/// prefix and for shorter texts. `None` when the letters are not there.
fn fuzzy(query: &str, text: &str) -> Option<f64> {
    let t = text.to_lowercase();
    let q = query.to_lowercase();
    let mut rest = t.as_str();
    for c in q.chars() {
        let at = rest.find(c)?;
        rest = &rest[at + c.len_utf8()..];
    }
    let prefix = if t.trim_start_matches("[[").starts_with(&q) {
        10.0
    } else if t.contains(&q) {
        5.0
    } else {
        0.0
    };
    Some(prefix - t.len() as f64 / 100.0)
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A value as its field's text.
pub fn input_text(ty: PropType, value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(|v| match ty {
                PropType::Tags => scalar(v).trim_start_matches('#').to_owned(),
                _ => scalar(v),
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::String(s) if ty == PropType::Datetime => s.get(..16).unwrap_or(s).to_owned(),
        other => scalar(other),
    }
}

/// What a field's text means as a value of `ty`: `null` for an empty
/// field; an error saying what is expected when the text does not fit.
pub fn parse_input(ty: PropType, text: &str) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Value::Null);
    }
    let items = || -> Vec<String> {
        text.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };
    match ty {
        PropType::Text => Ok(Value::String(text.to_owned())),
        PropType::Number => {
            if let Ok(i) = text.parse::<i64>() {
                return Ok(Value::Number(i.into()));
            }
            text.parse::<f64>()
                .ok()
                .and_then(Number::from_f64)
                .map(Value::Number)
                .ok_or_else(|| format!("{text:?} is not a number"))
        }
        PropType::Checkbox => match text.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Ok(Value::Bool(true)),
            "false" | "no" | "off" | "0" => Ok(Value::Bool(false)),
            _ => Err(format!("{text:?} is not true or false")),
        },
        PropType::Date => chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .map(|d| Value::String(d.format("%Y-%m-%d").to_string()))
            .map_err(|_| format!("{text:?} is not a date (YYYY-MM-DD)")),
        PropType::Datetime => ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"]
            .iter()
            .find_map(|f| chrono::NaiveDateTime::parse_from_str(text, f).ok())
            .map(|d| Value::String(d.format("%Y-%m-%dT%H:%M:%S").to_string()))
            .ok_or_else(|| format!("{text:?} is not a date and time (YYYY-MM-DDTHH:MM)")),
        PropType::Multitext | PropType::Aliases => Ok(Value::Array(
            items().into_iter().map(Value::String).collect(),
        )),
        PropType::Tags => Ok(Value::Array(
            items()
                .into_iter()
                .map(|t| Value::String(t.trim_start_matches('#').to_owned()))
                .collect(),
        )),
        PropType::Link => {
            let links: Vec<Value> = items()
                .into_iter()
                .map(|l| {
                    if l.starts_with("[[") && l.ends_with("]]") {
                        l
                    } else {
                        format!("[[{}]]", l.trim_matches(['[', ']']))
                    }
                })
                .map(Value::String)
                .collect();
            Ok(match <[Value; 1]>::try_from(links) {
                Ok([one]) => one,
                Err(many) => Value::Array(many),
            })
        }
    }
}

/// `text` with property `key` set to `value` (added when missing), the
/// rest of the frontmatter and the body kept as they are.
pub fn with_property(text: &str, key: &str, value: &Value) -> String {
    frontmatter::set_property(text, key, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inputs_become_typed_values() {
        assert_eq!(parse_input(PropType::Number, "42"), Ok(json!(42)));
        assert_eq!(parse_input(PropType::Number, "4.5"), Ok(json!(4.5)));
        assert!(parse_input(PropType::Number, "four").is_err());
        assert_eq!(parse_input(PropType::Checkbox, "yes"), Ok(json!(true)));
        assert_eq!(
            parse_input(PropType::Date, "2026-12-08"),
            Ok(json!("2026-12-08"))
        );
        assert!(parse_input(PropType::Date, "12/08/2026").is_err());
        assert_eq!(
            parse_input(PropType::Datetime, "2026-12-08T09:30"),
            Ok(json!("2026-12-08T09:30:00"))
        );
        assert_eq!(
            parse_input(PropType::Tags, "#a, b ,, c"),
            Ok(json!(["a", "b", "c"]))
        );
        assert_eq!(parse_input(PropType::Link, "Dune"), Ok(json!("[[Dune]]")));
        assert_eq!(
            parse_input(PropType::Link, "[[A]], B"),
            Ok(json!(["[[A]]", "[[B]]"]))
        );
        assert_eq!(parse_input(PropType::Text, "  "), Ok(Value::Null));
    }

    #[test]
    fn values_become_field_text() {
        assert_eq!(input_text(PropType::Tags, &json!(["#a", "b"])), "a, b");
        assert_eq!(
            input_text(PropType::Datetime, &json!("2026-12-08T09:30:00")),
            "2026-12-08T09:30"
        );
        assert_eq!(input_text(PropType::Number, &json!(3)), "3");
        assert_eq!(input_text(PropType::Text, &Value::Null), "");
    }

    #[test]
    fn round_trips_keep_the_value() {
        for (ty, v) in [
            (PropType::Multitext, json!(["x", "y"])),
            (PropType::Date, json!("2026-01-02")),
            (PropType::Link, json!("[[Note]]")),
            (PropType::Number, json!(7)),
        ] {
            assert_eq!(parse_input(ty, &input_text(ty, &v)), Ok(v));
        }
    }

    #[test]
    fn fuzzy_prefers_prefixes() {
        assert!(fuzzy("du", "[[Dune]]").unwrap() > fuzzy("du", "Product").unwrap());
        assert!(fuzzy("zz", "Dune").is_none());
    }
}
