//! Note types (docs/adr/0006): definitions in `.monk/types/<Type>.toml`,
//! the vault's property value types in `.obsidian/types.json`, and checking
//! notes against both.
//!
//! ```toml
//! # .monk/types/Book.toml
//! folder = "Books"                 # where `monk new Book` puts notes
//! template = "Templates/Book.md"   # what it starts from
//! icon = "book"
//!
//! [properties]
//! author = { type = "link", required = true }
//! rating = "number"
//! genres = "multitext"
//! cites = { type = "link", multiple = true, relation = "CITES" }
//! ```
//!
//! A link property may name a [`Relation`] (docs/adr/0030): what a link in
//! it means, beyond "links to".

use std::collections::BTreeMap;
use std::fs;

use monk_core::{MONK_DIR, Note, PropType, Property, TypeSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Vault;
use crate::edit::{FileOp, hash_bytes};
use crate::props::{OWN_FIELDS, infer, typed};

/// Types Monk itself writes, accepted without a definition file: the
/// agent's reports (docs/reports.md).
pub const BUILT_IN: &[&str] = &["Report"];

/// The built-in `Report` type: the reports pack's definition.
static REPORT: std::sync::LazyLock<Option<TypeDef>> = std::sync::LazyLock::new(|| {
    let text =
        include_str!("../packs/reports/types/Report.toml").replace("{{templates}}", "Templates");
    parse_type(&text, "Report", ".monk/types/Report.toml")
        .ok()
        .map(|(d, _)| d)
});

/// Obsidian's vault-wide property types.
pub const OBSIDIAN_TYPES: &str = ".obsidian/types.json";

/// A type definition, `.monk/types/<name>.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeDef {
    /// The file name without `.toml`; what `type:` names.
    pub name: String,
    /// Vault-relative path of the definition.
    pub path: String,
    /// Icon name, as written (`book`).
    pub icon: Option<String>,
    /// Folder new notes of this type go to.
    pub folder: Option<String>,
    /// Vault path of the template new notes start from.
    pub template: Option<String>,
    /// In the file's order.
    pub properties: Vec<PropDef>,
}

/// A property a type declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PropDef {
    /// The property's key.
    pub name: String,
    /// Its value type; `None` when the file gives none or one Monk does not
    /// know.
    #[serde(rename = "type")]
    pub ty: Option<PropType>,
    /// Whether every note of the type must fill it.
    pub required: bool,
    /// A `link` property holding a list of links.
    pub multiple: bool,
    /// What a link in this property means (`relation = "SUPPORTS"`); only
    /// on `link` properties.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation: Option<Relation>,
}

/// What a link in a property means, from a fixed set (docs/adr/0030). The
/// link points from the note to the target: a claim `SUPPORTS` a
/// hypothesis, an experiment `USES` a protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Relation {
    /// Evidence for the target.
    Supports,
    /// Evidence against the target.
    Opposes,
    /// Answers a question, or tests a hypothesis.
    Answers,
    /// Cites a source.
    Cites,
    /// Uses a protocol, dataset or method.
    Uses,
    /// Produced a result, dataset or figure.
    Produced,
    /// Was derived from the target (a result from data, a figure from a result).
    DerivedFrom,
    /// The same thing as the target, written elsewhere or in another field.
    SameAs,
    /// Belongs to a field of study.
    InField,
}

impl Relation {
    /// Every relation, in declaration order.
    pub const ALL: [Relation; 9] = [
        Relation::Supports,
        Relation::Opposes,
        Relation::Answers,
        Relation::Cites,
        Relation::Uses,
        Relation::Produced,
        Relation::DerivedFrom,
        Relation::SameAs,
        Relation::InField,
    ];

    /// The relationship type's name: `SUPPORTS`, `DERIVED_FROM`.
    pub fn as_str(self) -> &'static str {
        match self {
            Relation::Supports => "SUPPORTS",
            Relation::Opposes => "OPPOSES",
            Relation::Answers => "ANSWERS",
            Relation::Cites => "CITES",
            Relation::Uses => "USES",
            Relation::Produced => "PRODUCED",
            Relation::DerivedFrom => "DERIVED_FROM",
            Relation::SameAs => "SAME_AS",
            Relation::InField => "IN_FIELD",
        }
    }

    /// Read a relation, case and `-`/`_`/space ignored: `supports`,
    /// `derived-from`, `SAME_AS`.
    pub fn parse(s: &str) -> Option<Relation> {
        let want: String = s
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_uppercase();
        Relation::ALL
            .into_iter()
            .find(|r| r.as_str().replace('_', "") == want)
    }
}

impl std::fmt::Display for Relation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TypeDef {
    /// The declared property named `key` (any case).
    pub fn property(&self, key: &str) -> Option<&PropDef> {
        self.properties
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(key))
    }
}

impl PropDef {
    /// The name `.obsidian/types.json` uses for this property's type:
    /// Obsidian has no `link`, so a link is `text` (`multitext` when
    /// `multiple`).
    pub fn obsidian_type(&self) -> Option<&'static str> {
        Some(obsidian_name(self.ty?, self.multiple))
    }
}

fn obsidian_name(ty: PropType, multiple: bool) -> &'static str {
    match ty {
        PropType::Link if multiple => "multitext",
        PropType::Link => "text",
        other => other.as_str(),
    }
}

/// A definition or settings file that could not be read, or a property a
/// note does not fill as its type expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckIssue {
    /// The note or file the issue is in.
    pub path: String,
    /// The property, when the issue is about one.
    pub key: Option<String>,
    /// What is wrong, in words.
    pub problem: String,
}

/// Everything that types a vault's properties, read once per scan.
#[derive(Debug, Default, Clone)]
pub struct Schema {
    /// `.obsidian/types.json`'s `types`, as written.
    pub vault_types: Vec<(String, PropType)>,
    /// Sorted by name.
    pub types: Vec<TypeDef>,
    /// Files that could not be read, and why.
    pub issues: Vec<CheckIssue>,
    /// `types.json`'s text and parsed value, for writing it back.
    types_json: Option<(String, Value)>,
    /// Daily-note settings, which put notes on days.
    pub periodic: crate::periodic::Periodic,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeFile {
    icon: Option<String>,
    folder: Option<String>,
    template: Option<String>,
    #[serde(default)]
    properties: toml::Table,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PropFile {
    #[serde(rename = "type")]
    ty: Option<String>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    multiple: bool,
    relation: Option<String>,
}

impl Vault {
    /// The vault's type definitions and property types. Never fails: a file
    /// that cannot be read is an issue, and the rest still apply.
    pub fn schema(&self) -> Schema {
        let config = monk_core::Config::load(self.root()).unwrap_or_default();
        let mut schema = Schema {
            periodic: crate::periodic::Periodic::load(self.root(), &config),
            ..Schema::default()
        };
        let json_path = self.root().join(OBSIDIAN_TYPES);
        match fs::read_to_string(&json_path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => {
                    if let Some(Value::Object(types)) = value.get("types") {
                        for (key, ty) in types {
                            match ty.as_str().and_then(PropType::parse) {
                                Some(t) => schema.vault_types.push((key.clone(), t)),
                                None => schema.issues.push(CheckIssue {
                                    path: OBSIDIAN_TYPES.into(),
                                    key: Some(key.clone()),
                                    problem: format!("unknown property type {ty}"),
                                }),
                            }
                        }
                    }
                    schema.types_json = Some((text, value));
                }
                Err(e) => schema.issues.push(CheckIssue {
                    path: OBSIDIAN_TYPES.into(),
                    key: None,
                    problem: format!("not valid JSON: {e}"),
                }),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => schema.issues.push(CheckIssue {
                path: OBSIDIAN_TYPES.into(),
                key: None,
                problem: e.to_string(),
            }),
        }

        let dir = self.root().join(MONK_DIR).join("types");
        let Ok(entries) = fs::read_dir(&dir) else {
            return schema;
        };
        let mut files: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.is_file())
            .collect();
        files.sort();
        for file in files {
            let Some(name) = file.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let path = format!("{MONK_DIR}/types/{name}.toml");
            match read_type(&file, name, &path) {
                Ok((def, issues)) => {
                    schema.issues.extend(issues);
                    schema.types.push(def);
                }
                Err(problem) => schema.issues.push(CheckIssue {
                    path,
                    key: None,
                    problem,
                }),
            }
        }
        schema.types.sort_by_key(|t| t.name.to_lowercase());
        schema
    }
}

fn read_type(
    file: &std::path::Path,
    name: &str,
    path: &str,
) -> Result<(TypeDef, Vec<CheckIssue>), String> {
    let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
    parse_type(&text, name, path)
}

/// A type definition from its TOML text: the definition, and problems with
/// single properties (which are left out). `Err` when the file as a whole
/// cannot be read.
pub(crate) fn parse_type(
    text: &str,
    name: &str,
    path: &str,
) -> Result<(TypeDef, Vec<CheckIssue>), String> {
    let parsed: TypeFile = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let mut issues = Vec::new();
    let mut properties = Vec::new();
    for (key, spec) in parsed.properties {
        let spec = match spec {
            toml::Value::String(ty) => PropFile {
                ty: Some(ty),
                required: false,
                multiple: false,
                relation: None,
            },
            other => match other.try_into::<PropFile>() {
                Ok(p) => p,
                Err(e) => {
                    issues.push(CheckIssue {
                        path: path.to_owned(),
                        key: Some(key),
                        problem: e.message().to_owned(),
                    });
                    continue;
                }
            },
        };
        let ty = match spec.ty.as_deref() {
            None => None,
            Some(t) => match PropType::parse(t) {
                Some(t) => Some(t),
                None => {
                    issues.push(CheckIssue {
                        path: path.to_owned(),
                        key: Some(key.clone()),
                        problem: format!("unknown property type {t:?}"),
                    });
                    None
                }
            },
        };
        let relation = match spec.relation.as_deref() {
            None => None,
            Some(r) => match (Relation::parse(r), ty) {
                (Some(rel), Some(PropType::Link)) => Some(rel),
                (Some(_), _) => {
                    issues.push(CheckIssue {
                        path: path.to_owned(),
                        key: Some(key.clone()),
                        problem: format!("relation {r:?} needs type = \"link\""),
                    });
                    None
                }
                (None, _) => {
                    let known: Vec<&str> = Relation::ALL.iter().map(|r| r.as_str()).collect();
                    issues.push(CheckIssue {
                        path: path.to_owned(),
                        key: Some(key.clone()),
                        problem: format!("unknown relation {r:?}; known: {}", known.join(", ")),
                    });
                    None
                }
            },
        };
        properties.push(PropDef {
            name: key,
            ty,
            required: spec.required,
            multiple: spec.multiple,
            relation,
        });
    }
    let clean = |s: Option<String>| {
        s.map(|s| s.trim().trim_matches('/').to_owned())
            .filter(|s| !s.is_empty())
    };
    Ok((
        TypeDef {
            name: name.to_owned(),
            path: path.to_owned(),
            icon: parsed.icon,
            folder: clean(parsed.folder),
            template: clean(parsed.template),
            properties,
        },
        issues,
    ))
}

impl Schema {
    /// The definition of type `name`, case ignored: the vault's, else a
    /// [`BUILT_IN`] one (so a report's `sources` are `DERIVED_FROM` links
    /// in any vault).
    pub fn type_def(&self, name: &str) -> Option<&TypeDef> {
        self.types
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                REPORT
                    .as_ref()
                    .filter(|r| r.name.eq_ignore_ascii_case(name.trim()))
            })
    }

    /// The vault-wide type of property `key`, case ignored.
    pub fn vault_type(&self, key: &str) -> Option<PropType> {
        self.vault_types
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, t)| *t)
    }

    /// Type `note`'s properties: `types.json` first, then the note type's
    /// definition (which may narrow `text` or `multitext` to `link`), then
    /// the value. A defined type's name is spelled as its definition
    /// spells it.
    pub fn apply(&self, note: &mut Note) {
        let def = note.note_type.as_deref().and_then(|t| self.type_def(t));
        if let Some(d) = def {
            note.note_type = Some(d.name.clone());
        }
        if let Value::Object(map) = &note.frontmatter {
            note.props = self.typed_props(map, def);
        }
        self.periodic.apply(note);
    }

    fn typed_props(
        &self,
        map: &serde_json::Map<String, Value>,
        def: Option<&TypeDef>,
    ) -> Vec<Property> {
        map.iter()
            .filter(|(k, _)| !OWN_FIELDS.contains(&k.to_ascii_lowercase().as_str()))
            .map(|(key, raw)| {
                let prop_def = def.and_then(|d| d.property(key));
                let declared = prop_def.and_then(|p| p.ty);
                let (ty, source) = match (self.vault_type(key), declared) {
                    (Some(PropType::Text | PropType::Multitext), Some(PropType::Link)) => {
                        (PropType::Link, TypeSource::Type)
                    }
                    (Some(v), _) => (v, TypeSource::Vault),
                    (None, Some(d)) => (d, TypeSource::Type),
                    (None, None) => (infer(raw), TypeSource::Inferred),
                };
                let mut p = typed(key, raw, ty, source);
                if ty == PropType::Link {
                    p.relation = prop_def
                        .and_then(|d| d.relation)
                        .map(|r| r.as_str().to_owned());
                }
                p
            })
            .collect()
    }

    /// The write that records `def`'s property types in
    /// `.obsidian/types.json`, for the ones it does not list yet; `None`
    /// when there is nothing to add. Keys already there are never changed.
    pub fn types_json_update(&self, def: &TypeDef) -> Option<(FileOp, String, String)> {
        self.types_json_update_all(&[def])
    }

    /// [`Schema::types_json_update`] for several definitions in one write.
    /// A key two of them declare takes the first one's type.
    pub fn types_json_update_all(&self, defs: &[&TypeDef]) -> Option<(FileOp, String, String)> {
        let mut seen = std::collections::BTreeSet::new();
        let missing: Vec<(&str, &str)> = defs
            .iter()
            .flat_map(|d| &d.properties)
            .filter(|p| self.vault_type(&p.name).is_none())
            .filter(|p| seen.insert(p.name.to_ascii_lowercase()))
            .filter_map(|p| Some((p.name.as_str(), p.obsidian_type()?)))
            .collect();
        if missing.is_empty() {
            return None;
        }
        let (old_text, mut value) = match &self.types_json {
            Some((text, value)) => (text.clone(), value.clone()),
            None => (String::new(), Value::Object(Default::default())),
        };
        let root = value.as_object_mut()?;
        let types = root
            .entry("types")
            .or_insert_with(|| Value::Object(Default::default()))
            .as_object_mut()?;
        for (key, ty) in missing {
            types.insert(key.to_owned(), Value::String(ty.to_owned()));
        }
        let new_text = serde_json::to_string_pretty(&value).ok()?;
        let op = FileOp::Put {
            path: OBSIDIAN_TYPES.into(),
            base_hash: self
                .types_json
                .as_ref()
                .map(|(text, _)| hash_bytes(text.as_bytes())),
            content: new_text.clone().into_bytes(),
        };
        Some((op, old_text, new_text))
    }

    /// Problems with the schema and with `notes` (a scan, typed by
    /// [`Schema::apply`]): unreadable definitions, definitions that
    /// disagree with `types.json`, notes of an undefined type (when the
    /// vault defines any), missing required properties and values that do
    /// not fit their type.
    pub fn check(&self, notes: &[Note]) -> Vec<CheckIssue> {
        let mut out = self.issues.clone();
        for def in &self.types {
            for p in &def.properties {
                let (Some(vault), Some(want)) = (self.vault_type(&p.name), p.obsidian_type())
                else {
                    continue;
                };
                if vault.as_str() != want && p.ty != Some(vault) {
                    out.push(CheckIssue {
                        path: def.path.clone(),
                        key: Some(p.name.clone()),
                        problem: format!(
                            "{} says {}, {OBSIDIAN_TYPES} says {vault}; {vault} wins",
                            def.name,
                            p.ty.map_or("?", PropType::as_str)
                        ),
                    });
                }
            }
        }
        for note in notes {
            let def = note.note_type.as_deref().and_then(|t| self.type_def(t));
            if let (Some(t), None, false) = (&note.note_type, def, self.types.is_empty())
                && !BUILT_IN.iter().any(|b| b.eq_ignore_ascii_case(t.trim()))
            {
                out.push(CheckIssue {
                    path: note.path.clone(),
                    key: Some("type".into()),
                    problem: format!("type {t:?} has no definition in {MONK_DIR}/types/"),
                });
            }
            if let Some(def) = def {
                for p in def.properties.iter().filter(|p| p.required) {
                    let filled = note
                        .props
                        .iter()
                        .find(|q| q.key.eq_ignore_ascii_case(&p.name))
                        .is_some_and(|q| !q.value.is_null());
                    if !filled {
                        out.push(CheckIssue {
                            path: note.path.clone(),
                            key: Some(p.name.clone()),
                            problem: format!("{} requires {}", def.name, p.name),
                        });
                    }
                }
            }
            for p in note.props.iter().filter(|p| !p.valid) {
                out.push(CheckIssue {
                    path: note.path.clone(),
                    key: Some(p.key.clone()),
                    problem: format!("should be {}, is {}", article(p.ty), p.value),
                });
            }
        }
        out
    }
}

fn article(ty: PropType) -> String {
    match ty {
        PropType::Text => "text".into(),
        PropType::Multitext => "a list".into(),
        PropType::Tags => "a list of tags".into(),
        PropType::Aliases => "a list of aliases".into(),
        PropType::Link => "a [[link]] (or a list of them)".into(),
        PropType::Datetime => "a date and time (YYYY-MM-DDTHH:MM)".into(),
        PropType::Date => "a date (YYYY-MM-DD)".into(),
        t => format!("a {t}"),
    }
}

/// Every type in use or defined, with how many notes have it.
pub fn type_counts(schema: &Schema, notes: &[Note]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> =
        schema.types.iter().map(|t| (t.name.clone(), 0)).collect();
    for t in notes.iter().filter_map(|n| n.note_type.as_ref()) {
        *counts.entry(t.clone()).or_default() += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::parse_note;

    fn vault_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let p = dir.path().join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    const BOOK: &str = r#"
folder = "Books/"
template = "Templates/Book.md"
icon = "book"

[properties]
author = { type = "link", required = true }
rating = "number"
finished = "date"
genres = { type = "list" }
"#;

    #[test]
    fn reads_definitions_and_reports_bad_ones() {
        let (_dir, vault) = vault_with(&[
            (".monk/types/Book.toml", BOOK),
            (".monk/types/Bad.toml", "folder = 3"),
            (
                ".monk/types/Odd.toml",
                "[properties]\nx = \"colour\"\ny = { kind = 1 }",
            ),
            (
                ".obsidian/types.json",
                r#"{"types": {"rating": "number", "mood": "feelings"}, "other": 1}"#,
            ),
        ]);
        let s = vault.schema();
        let book = s.type_def("book").unwrap();
        assert_eq!(book.name, "Book");
        assert_eq!(book.folder.as_deref(), Some("Books"));
        let names: Vec<_> = book
            .properties
            .iter()
            .map(|p| (p.name.as_str(), p.ty, p.required))
            .collect();
        assert_eq!(
            names,
            [
                ("author", Some(PropType::Link), true),
                ("rating", Some(PropType::Number), false),
                ("finished", Some(PropType::Date), false),
                ("genres", Some(PropType::Multitext), false),
            ]
        );
        let problems: Vec<_> = s
            .issues
            .iter()
            .map(|i| (i.path.as_str(), i.key.as_deref()))
            .collect();
        assert_eq!(
            problems,
            [
                (".obsidian/types.json", Some("mood")),
                (".monk/types/Bad.toml", None),
                (".monk/types/Odd.toml", Some("x")),
                (".monk/types/Odd.toml", Some("y")),
            ]
        );
        assert_eq!(s.vault_type("Rating"), Some(PropType::Number));
    }

    #[test]
    fn types_apply_in_order_and_check_finds_problems() {
        let (_dir, vault) = vault_with(&[
            (".monk/types/Book.toml", BOOK),
            (
                ".obsidian/types.json",
                r#"{"types": {"rating": "text", "author": "text"}}"#,
            ),
        ]);
        let s = vault.schema();
        let mut good = parse_note(
            Path::new("Books/Dune.md"),
            "---\ntype: book\nauthor: \"[[Frank Herbert]]\"\nrating: 5\nfinished: 2026-11-28\nmood: 2026-01-01\n---\n",
        );
        s.apply(&mut good);
        assert_eq!(good.note_type.as_deref(), Some("Book"));
        let props: Vec<_> = good
            .props
            .iter()
            .map(|p| (p.key.as_str(), p.ty, p.source, p.value.clone(), p.valid))
            .collect();
        assert_eq!(
            props,
            [
                (
                    "author",
                    PropType::Link,
                    TypeSource::Type,
                    json!("Frank Herbert"),
                    true
                ),
                // types.json wins over the definition.
                (
                    "rating",
                    PropType::Text,
                    TypeSource::Vault,
                    json!("5"),
                    true
                ),
                (
                    "finished",
                    PropType::Date,
                    TypeSource::Type,
                    json!("2026-11-28"),
                    true
                ),
                (
                    "mood",
                    PropType::Date,
                    TypeSource::Inferred,
                    json!("2026-01-01"),
                    true
                ),
            ]
        );

        let mut bad = parse_note(
            Path::new("Books/Bad.md"),
            "---\ntype: Book\nfinished: soon\n---\n",
        );
        s.apply(&mut bad);
        let mut other = parse_note(Path::new("X.md"), "---\ntype: Movie\n---\n");
        s.apply(&mut other);
        // A report needs no definition: Monk writes them, and knows what
        // their `sources` mean.
        let mut report = parse_note(
            Path::new("Reports/R.md"),
            "---\ntype: report\nsources: [\"[[Books/Good]]\"]\n---\n",
        );
        s.apply(&mut report);
        assert_eq!(report.note_type.as_deref(), Some("Report"));
        assert_eq!(report.props[0].relation.as_deref(), Some("DERIVED_FROM"));
        let issues: Vec<_> = s
            .check(&[good, bad, other, report])
            .into_iter()
            .map(|i| (i.path, i.key.unwrap_or_default()))
            .collect();
        assert_eq!(
            issues,
            [
                (".monk/types/Book.toml".to_owned(), "rating".to_owned()),
                ("Books/Bad.md".to_owned(), "author".to_owned()),
                ("Books/Bad.md".to_owned(), "finished".to_owned()),
                ("X.md".to_owned(), "type".to_owned()),
            ]
        );
    }

    #[test]
    fn types_json_gains_missing_keys_and_keeps_the_rest() {
        let (_dir, vault) = vault_with(&[
            (".monk/types/Book.toml", BOOK),
            (
                ".obsidian/types.json",
                "{\n  \"types\": {\n    \"rating\": \"number\"\n  },\n  \"future\": [1, 2]\n}",
            ),
        ]);
        let s = vault.schema();
        let (op, _, new) = s.types_json_update(s.type_def("Book").unwrap()).unwrap();
        assert_eq!(
            new,
            "{\n  \"types\": {\n    \"rating\": \"number\",\n    \"author\": \"text\",\n    \"finished\": \"date\",\n    \"genres\": \"multitext\"\n  },\n  \"future\": [\n    1,\n    2\n  ]\n}"
        );
        assert!(matches!(
            op,
            FileOp::Put {
                base_hash: Some(_),
                ..
            }
        ));
        vault.apply_op(&op).unwrap();
        let s = vault.schema();
        assert!(s.types_json_update(s.type_def("Book").unwrap()).is_none());

        // Without a types.json, one is created.
        let (_dir, vault) = vault_with(&[(".monk/types/Book.toml", BOOK)]);
        let s = vault.schema();
        let (op, old, _) = s.types_json_update(s.type_def("Book").unwrap()).unwrap();
        assert!(old.is_empty());
        assert!(matches!(
            op,
            FileOp::Put {
                base_hash: None,
                ..
            }
        ));
    }

    #[test]
    fn relations_are_read_on_link_properties_only() {
        assert_eq!(Relation::parse("derived-from"), Some(Relation::DerivedFrom));
        assert_eq!(Relation::parse(" Same_As "), Some(Relation::SameAs));
        assert_eq!(Relation::parse("refutes"), None);
        let text = r#"
[properties]
cites = { type = "link", multiple = true, relation = "cites" }
note = { type = "text", relation = "SUPPORTS" }
odd = { type = "link", relation = "REFUTES" }
"#;
        let (def, issues) = parse_type(text, "Claim", ".monk/types/Claim.toml").unwrap();
        assert_eq!(
            def.property("cites").unwrap().relation,
            Some(Relation::Cites)
        );
        assert_eq!(def.property("note").unwrap().relation, None);
        assert_eq!(def.property("odd").unwrap().relation, None);
        let problems: Vec<_> = issues.iter().map(|i| i.key.as_deref().unwrap()).collect();
        assert_eq!(problems, ["note", "odd"]);
        assert!(issues[1].problem.contains("known: SUPPORTS"), "{issues:?}");
    }
}
