//! A digest of a set of notes (docs/reports.md): counts by type, tag and
//! folder, and per property its value type, how many notes fill it and a
//! summary of its values. Computed here, in Rust, so that the numbers an
//! agent or a report starts from never come from a model.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use chrono::DateTime;
use monk_core::{Note, PropType};
use serde::Serialize;
use serde_json::Value;

/// How many top values, tags or folders a digest lists.
const TOP: usize = 8;

/// What a set of notes holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Digest {
    /// How many notes.
    pub notes: usize,
    /// One group per `type:` (untyped notes last), largest first.
    pub groups: Vec<Group>,
    /// The most used tags, with how many notes carry each.
    pub tags: Vec<(String, usize)>,
    /// How many distinct tags.
    pub tag_count: usize,
    /// The top-level folders, with how many notes each holds.
    pub folders: Vec<(String, usize)>,
    /// First and last modification day, `YYYY-MM-DD`.
    pub modified: Option<(String, String)>,
}

/// Notes of one type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// The type; `None` for notes without one.
    #[serde(rename = "type")]
    pub ty: Option<String>,
    /// How many notes.
    pub count: usize,
    /// Their properties, most filled first.
    pub props: Vec<PropStat>,
}

/// One property across a group.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PropStat {
    /// The frontmatter key.
    pub key: String,
    /// Its value type (the most common one, when notes disagree).
    #[serde(rename = "type")]
    pub ty: PropType,
    /// How many notes give it a value.
    pub filled: usize,
    /// What its values look like.
    pub values: Values,
}

/// A summary of a property's values.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Values {
    /// Numbers: their range, sum and mean.
    Numbers {
        /// The smallest.
        min: f64,
        /// The largest.
        max: f64,
        /// Their sum.
        sum: f64,
    },
    /// Dates: the first and last, as written.
    Dates {
        /// The earliest.
        first: String,
        /// The latest.
        last: String,
    },
    /// Checkboxes: how many are ticked.
    Checks {
        /// How many are `true`.
        yes: usize,
    },
    /// Text, lists and links: the most common values and how many differ.
    Common {
        /// The most common values (link targets without brackets).
        top: Vec<(String, usize)>,
        /// How many distinct values.
        distinct: usize,
    },
    /// No value anywhere.
    Empty,
}

fn day_of(ms: i64) -> Option<String> {
    DateTime::from_timestamp_millis(ms).map(|d| d.format("%Y-%m-%d").to_string())
}

fn plain(v: &str) -> String {
    let t = v.trim();
    let t = t
        .strip_prefix("[[")
        .and_then(|t| t.strip_suffix("]]"))
        .unwrap_or(t);
    t.split('|').next().unwrap_or(t).trim().to_owned()
}

fn top(counts: BTreeMap<String, usize>, n: usize) -> (Vec<(String, usize)>, usize) {
    let distinct = counts.len();
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(n);
    (v, distinct)
}

fn prop_stat(key: &str, values: &[(&PropType, &Value)]) -> PropStat {
    let mut types: BTreeMap<&str, (usize, PropType)> = BTreeMap::new();
    for (t, _) in values {
        types.entry(t.as_str()).or_insert((0, **t)).0 += 1;
    }
    let ty = types
        .values()
        .max_by_key(|(n, _)| *n)
        .map_or(PropType::Text, |(_, t)| *t);
    let filled: Vec<&Value> = values
        .iter()
        .map(|(_, v)| *v)
        .filter(|v| match v {
            Value::Null => false,
            Value::String(s) => !s.trim().is_empty(),
            Value::Array(a) => !a.is_empty(),
            _ => true,
        })
        .collect();
    let summary = match ty {
        _ if filled.is_empty() => Values::Empty,
        PropType::Number => {
            let nums: Vec<f64> = filled.iter().filter_map(|v| v.as_f64()).collect();
            if nums.is_empty() {
                Values::Empty
            } else {
                Values::Numbers {
                    min: nums.iter().copied().fold(f64::INFINITY, f64::min),
                    max: nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    sum: nums.iter().sum(),
                }
            }
        }
        PropType::Date | PropType::Datetime => {
            let mut ds: Vec<&str> = filled.iter().filter_map(|v| v.as_str()).collect();
            ds.sort_unstable();
            match (ds.first(), ds.last()) {
                (Some(f), Some(l)) => Values::Dates {
                    first: (*f).to_owned(),
                    last: (*l).to_owned(),
                },
                _ => Values::Empty,
            }
        }
        PropType::Checkbox => Values::Checks {
            yes: filled.iter().filter(|v| v.as_bool() == Some(true)).count(),
        },
        _ => {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for v in &filled {
                match v {
                    Value::Array(items) => {
                        for i in items {
                            let s = i.as_str().map_or_else(|| i.to_string(), plain);
                            *counts.entry(s).or_default() += 1;
                        }
                    }
                    Value::String(s) => *counts.entry(plain(s)).or_default() += 1,
                    other => *counts.entry(other.to_string()).or_default() += 1,
                }
            }
            let (top, distinct) = top(counts, TOP);
            Values::Common { top, distinct }
        }
    };
    PropStat {
        key: key.to_owned(),
        ty,
        filled: filled.len(),
        values: summary,
    }
}

impl Digest {
    /// The digest of `notes`.
    pub fn of<'a>(notes: impl IntoIterator<Item = &'a Note>) -> Digest {
        let notes: Vec<&Note> = notes.into_iter().collect();
        let mut by_type: BTreeMap<Option<String>, Vec<&Note>> = BTreeMap::new();
        let mut tags: BTreeMap<String, usize> = BTreeMap::new();
        let mut folders: BTreeMap<String, usize> = BTreeMap::new();
        let mut mtimes: Vec<i64> = Vec::new();
        for n in &notes {
            by_type
                .entry(n.note_type.clone().filter(|t| !t.trim().is_empty()))
                .or_default()
                .push(n);
            for t in &n.tags {
                *tags.entry(t.clone()).or_default() += 1;
            }
            let folder = match n.path.split_once('/') {
                Some((f, _)) => f.to_owned(),
                None => "(top level)".to_owned(),
            };
            *folders.entry(folder).or_default() += 1;
            mtimes.extend(n.mtime);
        }
        let mut groups: Vec<Group> = by_type
            .into_iter()
            .map(|(ty, members)| {
                let mut keys: Vec<String> = Vec::new();
                let mut values: BTreeMap<String, Vec<(&PropType, &Value)>> = BTreeMap::new();
                for n in &members {
                    for p in &n.props {
                        if !values.contains_key(&p.key) {
                            keys.push(p.key.clone());
                        }
                        values
                            .entry(p.key.clone())
                            .or_default()
                            .push((&p.ty, &p.value));
                    }
                }
                let mut props: Vec<PropStat> = keys
                    .iter()
                    .map(|k| prop_stat(k, values.get(k).map_or(&[][..], Vec::as_slice)))
                    .collect();
                props.sort_by_key(|p| std::cmp::Reverse(p.filled));
                Group {
                    ty,
                    count: members.len(),
                    props,
                }
            })
            .collect();
        groups.sort_by(|a, b| {
            a.ty.is_none()
                .cmp(&b.ty.is_none())
                .then(b.count.cmp(&a.count))
                .then_with(|| a.ty.cmp(&b.ty))
        });
        let (tags, tag_count) = top(tags, TOP * 2);
        let (folders, _) = top(folders, TOP * 2);
        let modified = match (mtimes.iter().min(), mtimes.iter().max()) {
            (Some(a), Some(b)) => day_of(*a).zip(day_of(*b)),
            _ => None,
        };
        Digest {
            notes: notes.len(),
            groups,
            tags,
            tag_count,
            folders,
            modified,
        }
    }

    /// The digest as plain text, for a prompt or a terminal.
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let _ = write!(o, "{} note(s)", self.notes);
        if let Some((a, b)) = &self.modified {
            let _ = write!(o, ", modified {a} to {b}");
        }
        o.push('\n');
        for g in &self.groups {
            match &g.ty {
                Some(t) => {
                    let _ = writeln!(o, "\ntype: {t} ({} notes)", g.count);
                }
                None => {
                    let _ = writeln!(o, "\nno type ({} notes)", g.count);
                }
            }
            for p in g.props.iter().take(20) {
                let _ = write!(
                    o,
                    "  {} ({}, {} of {})",
                    p.key,
                    p.ty.as_str(),
                    p.filled,
                    g.count
                );
                match &p.values {
                    Values::Numbers { min, max, sum } => {
                        let mean = sum / p.filled.max(1) as f64;
                        let _ = write!(
                            o,
                            ": {} to {}, sum {}, mean {}",
                            crate::chart::format_number(*min),
                            crate::chart::format_number(*max),
                            crate::chart::format_number(*sum),
                            crate::chart::format_number(mean)
                        );
                    }
                    Values::Dates { first, last } => {
                        let _ = write!(o, ": {first} to {last}");
                    }
                    Values::Checks { yes } => {
                        let _ = write!(o, ": {yes} ticked");
                    }
                    Values::Common { top, distinct } if *distinct > 0 => {
                        let shown: Vec<String> =
                            top.iter().map(|(v, n)| format!("{v:?} {n}")).collect();
                        let _ = write!(o, ": {}", shown.join(", "));
                        if *distinct > top.len() {
                            let _ = write!(o, " ({distinct} distinct)");
                        }
                    }
                    _ => {}
                }
                o.push('\n');
            }
            if g.props.len() > 20 {
                let _ = writeln!(o, "  ({} more properties)", g.props.len() - 20);
            }
        }
        if !self.tags.is_empty() {
            let shown: Vec<String> = self.tags.iter().map(|(t, n)| format!("#{t} {n}")).collect();
            let _ = writeln!(
                o,
                "\ntags ({} distinct): {}",
                self.tag_count,
                shown.join(", ")
            );
        }
        if !self.folders.is_empty() {
            let shown: Vec<String> = self
                .folders
                .iter()
                .map(|(f, n)| format!("{f} {n}"))
                .collect();
            let _ = writeln!(o, "folders: {}", shown.join(", "));
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_note;
    use std::path::Path;

    #[test]
    fn a_digest_counts_types_properties_and_tags() {
        let notes = vec![
            parse_note(
                Path::new("Books/Dune.md"),
                "---\ntype: Book\nrating: 5\nread: 2024-03-01\nauthor: \"[[Herbert]]\"\ntags: [scifi]\n---\n",
            ),
            parse_note(
                Path::new("Books/Hyperion.md"),
                "---\ntype: Book\nrating: 4\nread: 2025-01-09\nauthor: \"[[Simmons]]\"\nowned: true\ntags: [scifi, space]\n---\n",
            ),
            parse_note(Path::new("Inbox.md"), "plain\n"),
        ];
        let d = Digest::of(&notes);
        assert_eq!(d.notes, 3);
        assert_eq!(d.groups.len(), 2);
        let books = &d.groups[0];
        assert_eq!((books.ty.as_deref(), books.count), (Some("Book"), 2));
        let rating = books.props.iter().find(|p| p.key == "rating").unwrap();
        assert_eq!(
            rating.values,
            Values::Numbers {
                min: 4.0,
                max: 5.0,
                sum: 9.0
            }
        );
        let author = books.props.iter().find(|p| p.key == "author").unwrap();
        assert_eq!(author.ty, PropType::Link);
        assert!(
            matches!(&author.values, Values::Common { distinct: 2, top } if top[0].0 == "Herbert")
        );
        assert_eq!(d.tags[0], ("scifi".to_owned(), 2));
        assert_eq!(d.folders[0], ("Books".to_owned(), 2));
        assert_eq!(d.groups[1].ty, None);
        let text = d.to_text();
        assert!(text.contains("type: Book (2 notes)"), "{text}");
        assert!(
            text.contains("rating (number, 2 of 2): 4 to 5, sum 9, mean 4.5"),
            "{text}"
        );
        assert!(
            text.contains("read (date, 2 of 2): 2024-03-01 to 2025-01-09"),
            "{text}"
        );
        assert!(
            text.contains("owned (checkbox, 1 of 2): 1 ticked"),
            "{text}"
        );
        assert!(text.contains("#scifi 2"), "{text}");
    }
}
