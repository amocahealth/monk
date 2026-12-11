//! Creating a note from a type (docs/adr/0006): its folder, its template,
//! its properties, and the property types recorded in
//! `.obsidian/types.json` so Obsidian agrees. Also unique (zettel) notes,
//! named by the time they are made.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::Local;
use monk_core::PropType;
use monk_vault::{Applied, FileOp, file_stem_for, frontmatter};
use serde_json::Value;

use monk_vault::template::{self, Fill};

/// Obsidian's unique note creator settings: `folder`, `format`, `template`.
pub(crate) const ZK_PREFIXER_JSON: &str = ".obsidian/zk-prefixer.json";

use crate::{App, AppError, Doc, slash_path};

/// What creating a typed note will write: the note, then (when the type
/// names property types `types.json` lacks) `types.json`.
#[derive(Debug, Clone)]
pub struct NewNotePlan {
    /// The type as its definition spells it (or as given, if undefined);
    /// empty for a unique note.
    pub type_name: String,
    /// Vault path of the new note.
    pub path: String,
    /// The new note's text.
    pub text: String,
    /// `types.json` before and after, when it changes.
    pub types_json: Option<(String, String)>,
    /// The writes, in order; each refuses to replace a file that changed.
    pub ops: Vec<FileOp>,
    /// The template's `{{prompt:…}}` questions that `vars` did not answer
    /// (they were left empty).
    pub unanswered: Vec<String>,
}

impl App {
    /// Plan a new note of type `type_name` called `title`. The type's
    /// folder and template are used when it is defined; the note gets
    /// `type:` and every property the type lists (empty). A note that
    /// already exists at the path is refused, never replaced. `vars`
    /// answers the template's prompts ([`App::template_prompts`]).
    pub fn plan_typed_note(
        &self,
        type_name: &str,
        title: &str,
        vars: &BTreeMap<String, String>,
    ) -> Result<NewNotePlan, AppError> {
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

        let template_path = self.type_template(type_name);
        let fill = Fill {
            title,
            note_type: Some(&name),
            vars: vars.clone(),
        };
        let (text, unanswered) = self.fill_template(template_path.as_deref(), &fill)?;
        let mut text = text.unwrap_or_else(|| format!("# {title}\n"));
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
            unanswered,
        })
    }

    /// The template a new note of `type_name` is made from: the type's,
    /// else `<templates>/<Type>.md` if there is one.
    fn type_template(&self, type_name: &str) -> Option<String> {
        let schema = self.vault.schema();
        let def = schema.type_def(type_name);
        let name = def.map_or_else(|| type_name.trim().to_owned(), |d| d.name.clone());
        def.and_then(|d| d.template.clone()).or_else(|| {
            let guess = format!("{}/{name}.md", slash_path(&self.config.app.templates));
            self.root.join(&guess).is_file().then_some(guess)
        })
    }

    /// The `{{prompt:…}}` questions of the template a new note would use:
    /// of the type `type_name`, or of a unique note when `None`.
    pub fn template_prompts(&self, type_name: Option<&str>) -> Vec<String> {
        let path = match type_name {
            Some(t) => self.type_template(t),
            None => self.zettel_settings().2,
        };
        path.and_then(|p| self.vault.read_text(&p).ok())
            .map(|(t, _)| template::prompts(&t))
            .unwrap_or_default()
    }

    /// The filled template at `path` (`None` without one), and the prompts
    /// `fill` left unanswered.
    fn fill_template(
        &self,
        path: Option<&str>,
        fill: &Fill<'_>,
    ) -> Result<(Option<String>, Vec<String>), AppError> {
        let Some(t) = path else {
            return Ok((None, Vec::new()));
        };
        let (raw, _) = self
            .vault
            .read_text(t)
            .map_err(|_| AppError::Invalid(format!("the template {t} cannot be read")))?;
        let unanswered = template::prompts(&raw)
            .into_iter()
            .filter(|q| !fill.vars.contains_key(q))
            .collect();
        Ok((
            Some(template::render_with(&raw, fill, &Local::now())),
            unanswered,
        ))
    }

    /// Folder, name format and template of unique notes:
    /// `.obsidian/zk-prefixer.json`, else `[zettel]`.
    fn zettel_settings(&self) -> (String, String, Option<String>) {
        let z = &self.config.zettel;
        let mut folder = slash_path(&z.folder);
        let mut format = z.format.clone();
        let mut tpl = None;
        if let Ok(text) = std::fs::read_to_string(self.root.join(ZK_PREFIXER_JSON))
            && let Ok(v) = serde_json::from_str::<Value>(&text)
        {
            let get = |k: &str| {
                v.get(k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
            };
            folder = get("folder").trim_matches('/').to_owned();
            if !get("format").is_empty() {
                format = get("format").to_owned();
            }
            if !get("template").is_empty() {
                let t = get("template").trim_start_matches('/');
                tpl = Some(if t.to_ascii_lowercase().ends_with(".md") {
                    t.to_owned()
                } else {
                    format!("{t}.md")
                });
            }
        }
        (folder, format, tpl)
    }

    /// Plan a unique note: named by the time (`202612091430`, Obsidian's
    /// unique note format), then `title` if given. A taken name moves on a
    /// minute.
    pub fn plan_zettel(
        &self,
        title: &str,
        vars: &BTreeMap<String, String>,
    ) -> Result<NewNotePlan, AppError> {
        let (folder, format, tpl) = self.zettel_settings();
        let title = title.trim();
        let mut at = Local::now();
        let path = loop {
            let stamp = template::format(at.date_naive(), Some(&at), &format);
            let name = if title.is_empty() {
                stamp
            } else {
                format!("{stamp} {}", file_stem_for(title))
            };
            let path = if folder.is_empty() {
                format!("{name}.md")
            } else {
                format!("{folder}/{name}.md")
            };
            if !self.root.join(&path).exists() {
                break path;
            }
            at += chrono::Duration::minutes(1);
        };
        let name = path
            .rsplit('/')
            .next()
            .and_then(|n| n.strip_suffix(".md"))
            .unwrap_or(&path)
            .to_owned();
        let fill = Fill {
            title: &name,
            note_type: None,
            vars: vars.clone(),
        };
        let (text, unanswered) = self.fill_template(tpl.as_deref(), &fill)?;
        let text = text.unwrap_or_else(|| {
            if title.is_empty() {
                String::new()
            } else {
                format!("# {title}\n")
            }
        });
        Ok(NewNotePlan {
            type_name: String::new(),
            ops: vec![FileOp::Put {
                path: path.clone(),
                base_hash: None,
                content: text.clone().into_bytes(),
            }],
            path,
            text,
            types_json: None,
            unanswered,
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
