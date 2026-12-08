//! Creating a note from a type (docs/adr/0006): its folder, its template,
//! its properties, and the property types recorded in
//! `.obsidian/types.json` so Obsidian agrees.

use std::path::Path;

use chrono::Local;
use monk_core::PropType;
use monk_vault::{Applied, FileOp, file_stem_for, frontmatter};
use serde_json::Value;

use crate::{App, AppError, Doc, slash_path, template};

/// What creating a typed note will write: the note, then (when the type
/// names property types `types.json` lacks) `types.json`.
#[derive(Debug, Clone)]
pub struct NewNotePlan {
    /// The type as its definition spells it (or as given, if undefined).
    pub type_name: String,
    pub path: String,
    pub text: String,
    /// `types.json` before and after, when it changes.
    pub types_json: Option<(String, String)>,
    /// The writes, in order; each refuses to replace a file that changed.
    pub ops: Vec<FileOp>,
}

impl App {
    /// Plan a new note of type `type_name` called `title`. The type's
    /// folder and template are used when it is defined; the note gets
    /// `type:` and every property the type lists (empty). A note that
    /// already exists at the path is refused, never replaced.
    pub fn plan_typed_note(&self, type_name: &str, title: &str) -> Result<NewNotePlan, AppError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(AppError::Invalid("give the new note a title".into()));
        }
        let schema = self.vault.schema();
        let def = schema.type_def(type_name);
        let name = def.map_or_else(|| type_name.trim().to_owned(), |d| d.name.clone());
        if name.is_empty() {
            return Err(AppError::Invalid("give a type".into()));
        }
        let folder = def.and_then(|d| d.folder.clone()).unwrap_or_default();
        let stem = file_stem_for(title);
        let path = if folder.is_empty() {
            format!("{stem}.md")
        } else {
            format!("{folder}/{stem}.md")
        };
        if self.vault.read_text(&path).is_ok() || self.root.join(&path).exists() {
            return Err(AppError::Invalid(format!("{path} already exists")));
        }

        // The type's template, else `<templates>/<Type>.md` if there is one.
        let template_path = def.and_then(|d| d.template.clone()).or_else(|| {
            let guess = format!("{}/{name}.md", slash_path(&self.config.app.templates));
            self.root.join(&guess).is_file().then_some(guess)
        });
        let mut text = match &template_path {
            Some(t) => {
                let (raw, _) = self.vault.read_text(t).map_err(|_| {
                    AppError::Invalid(format!("the {name} template {t} cannot be read"))
                })?;
                template::render(&raw, title, &Local::now())
            }
            None => format!("# {title}\n"),
        };
        text = frontmatter::set_property(&text, "type", &Value::String(name.clone()));
        if let Some(def) = def {
            let have = monk_vault::parse_note(Path::new(&path), &text).frontmatter;
            for p in &def.properties {
                let present = have
                    .as_object()
                    .is_some_and(|m| m.keys().any(|k| k.eq_ignore_ascii_case(&p.name)));
                if !present {
                    let empty = match p.ty {
                        Some(t) if t.is_list() || (t == PropType::Link && p.multiple) => {
                            Value::Array(Vec::new())
                        }
                        _ => Value::Null,
                    };
                    text = frontmatter::set_property(&text, &p.name, &empty);
                }
            }
        }

        let mut ops = vec![FileOp::Put {
            path: path.clone(),
            base_hash: None,
            content: text.clone().into_bytes(),
        }];
        let mut types_json = None;
        if let Some((op, old, new)) = def.and_then(|d| schema.types_json_update(d)) {
            ops.push(op);
            types_json = Some((old, new));
        }
        Ok(NewNotePlan {
            type_name: name,
            path,
            text,
            types_json,
            ops,
        })
    }

    /// Carry out a [`NewNotePlan`]. The note is created only if its path is
    /// still free; `types.json` only if it has not changed since.
    pub fn create_typed_note(&self, plan: &NewNotePlan) -> Result<Doc, AppError> {
        let mut ops = plan.ops.iter();
        if let Some(note) = ops.next()
            && let Applied::Skipped(why) = self.vault.apply_op(note)?
        {
            return Err(AppError::Invalid(format!(
                "{} not created: {why}",
                plan.path
            )));
        }
        for op in ops {
            if let Applied::Skipped(why) = self.vault.apply_op(op)? {
                return Err(AppError::Invalid(format!(
                    "{} created, but {} was not updated: {why}",
                    plan.path,
                    monk_vault::OBSIDIAN_TYPES
                )));
            }
        }
        self.note_written(&plan.path, &plan.text);
        self.read(&plan.path)
    }
}
