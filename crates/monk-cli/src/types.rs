//! `monk types`, `monk new` and `monk check`: note types and typed
//! properties (docs/adr/0006).

use std::path::Path;

use anyhow::{Result, bail};
use clap::ValueEnum;
use monk_core::{Config, Note};
use monk_graph::Relate;
use monk_vault::packs::{self, Pack, PackFileState};
use monk_vault::types::type_counts;
use monk_vault::{Applied, Vault};
use serde_json::json;

use super::{print_hunks, reindex};

/// The vault's notes, without those in the templates folder (`[app]
/// templates`): a template says `type: Book` on purpose, with its
/// properties still empty.
fn typed_notes(root: &Path, vault: &Vault) -> Result<Vec<Note>> {
    let templates = Config::load(root)?
        .app
        .templates
        .to_string_lossy()
        .replace('\\', "/")
        .trim_matches('/')
        .to_owned();
    let prefix = format!("{templates}/");
    Ok(vault
        .scan()?
        .notes
        .into_iter()
        .filter(|n| templates.is_empty() || !n.path.starts_with(&prefix))
        .collect())
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ReportFormat {
    Text,
    Json,
}

pub(crate) fn types(root: &Path, format: ReportFormat) -> Result<()> {
    let vault = Vault::open(root)?;
    let schema = vault.schema();
    let notes = typed_notes(root, &vault)?;
    let counts = type_counts(&schema, &notes);
    if format == ReportFormat::Json {
        let out: Vec<_> = counts
            .iter()
            .map(|(name, count)| {
                let def = schema.type_def(name);
                json!({
                    "name": name,
                    "notes": count,
                    "defined": def.is_some(),
                    "definition": def,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    if counts.is_empty() {
        println!("no types yet: give a note `type: Book`, or define one in .monk/types/Book.toml");
    }
    for (name, count) in &counts {
        let notes = if *count == 1 { "note" } else { "notes" };
        let Some(def) = schema.type_def(name) else {
            println!("{name} ({count} {notes}, no definition)");
            continue;
        };
        let mut about = Vec::new();
        if let Some(f) = &def.folder {
            about.push(format!("folder {f}"));
        }
        if let Some(t) = &def.template {
            about.push(format!("template {t}"));
        }
        let about = if about.is_empty() {
            String::new()
        } else {
            format!("  {}", about.join(", "))
        };
        println!("{name} ({count} {notes}){about}");
        let width = def
            .properties
            .iter()
            .map(|p| p.name.len())
            .max()
            .unwrap_or(0);
        for p in &def.properties {
            let mut ty = p.ty.map_or("any", |t| t.as_str()).to_owned();
            if p.multiple {
                ty.push_str(", multiple");
            }
            if p.required {
                ty.push_str(", required");
            }
            if let Some(r) = p.relation {
                ty.push_str(&format!(", {r}"));
            }
            println!("  {:width$}  {ty}", p.name);
        }
    }
    for issue in &schema.issues {
        eprintln!("warning: {}: {}", issue.path, issue.problem);
    }
    Ok(())
}

/// The pack called `name`, or the names there are.
pub(crate) fn find_pack(name: &str) -> Result<&'static Pack> {
    match packs::pack(name) {
        Some(p) => Ok(p),
        None => {
            let names: Vec<&str> = packs::PACKS.iter().map(|p| p.name).collect();
            bail!("no type pack {name:?}; there is: {}", names.join(", "))
        }
    }
}

pub(crate) fn packs() {
    for p in packs::PACKS {
        println!("{}: {}", p.name, p.description);
        println!("  {}", p.type_names().join(", "));
    }
}

pub(crate) fn add_pack(root: &Path, relate: &Relate, name: &str, apply: bool) -> Result<()> {
    let pack = find_pack(name)?;
    let vault = Vault::open(root)?;
    let plan = vault.plan_pack(pack)?;
    let mut present = 0;
    for f in &plan.files {
        match f.state {
            PackFileState::Create => println!("create {}", f.path),
            PackFileState::Kept => println!("keep   {} (the vault's own differs)", f.path),
            PackFileState::Present => present += 1,
        }
    }
    if present > 0 {
        println!("{present} file(s) already there");
    }
    if let Some((_, old, new)) = &plan.types_json {
        println!("{}", monk_vault::OBSIDIAN_TYPES);
        print_hunks(&monk_vault::diff::line_diff(old, new));
    }
    if plan.is_empty() {
        println!("the {} pack is already in this vault", pack.name);
        return Ok(());
    }
    if !apply {
        println!("run again with --apply to add it");
        return Ok(());
    }
    let mut written = 0;
    for (file, applied) in vault.apply_pack(&plan)? {
        match applied {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("skipped {file}: {why}"),
        }
    }
    println!(
        "added {written} file(s); new types: {} (`monk new Claim \"...\"`)",
        pack.type_names().join(", ")
    );
    reindex(&vault, relate);
    Ok(())
}

pub(crate) fn new_note(
    root: &Path,
    relate: &Relate,
    words: &[String],
    zettel: bool,
    vars: &[String],
    apply: bool,
) -> Result<()> {
    let app = monk_app::App::open(root)?;
    let (type_name, title) = match (zettel, words) {
        (true, words) => (None, words.join(" ")),
        (false, [t, title @ ..]) if !title.is_empty() => (Some(t.as_str()), title.join(" ")),
        (false, _) => bail!("give a type and a title: monk new Book Dune (or --zettel)"),
    };
    let answers = super::days::answers(vars, &app.template_prompts(type_name))?;
    let plan = match type_name {
        Some(t) => app.plan_typed_note(t, &title, &answers)?,
        None => app.plan_zettel(&title, &answers)?,
    };
    if plan.type_name.is_empty() {
        println!("create {}", plan.path);
    } else {
        println!("create {} ({})", plan.path, plan.type_name);
    }
    for line in plan.text.lines() {
        println!("  + {line}");
    }
    for q in &plan.unanswered {
        eprintln!("warning: no answer to {q:?} (give one with --var)");
    }
    if let Some((old, new)) = &plan.types_json {
        println!("{}", monk_vault::OBSIDIAN_TYPES);
        print_hunks(&monk_vault::diff::line_diff(old, new));
    }
    if !apply {
        println!("run again with --apply to create it");
        return Ok(());
    }
    let doc = app.create_typed_note(&plan)?;
    println!("created {}", doc.path);
    reindex(&Vault::open(root)?, relate);
    Ok(())
}

pub(crate) fn check(root: &Path, format: ReportFormat) -> Result<()> {
    let vault = Vault::open(root)?;
    let schema = vault.schema();
    let notes = typed_notes(root, &vault)?;
    let issues = schema.check(&notes);
    if format == ReportFormat::Json {
        println!("{}", serde_json::to_string_pretty(&issues)?);
    } else {
        for i in &issues {
            match &i.key {
                Some(k) => println!("{}: {k}: {}", i.path, i.problem),
                None => println!("{}: {}", i.path, i.problem),
            }
        }
        if issues.is_empty() {
            let typed = notes.iter().filter(|n| n.note_type.is_some()).count();
            println!(
                "{} notes checked ({typed} typed), {} types defined: no problems",
                notes.len(),
                schema.types.len()
            );
        }
    }
    if !issues.is_empty() {
        bail!("{} problem(s) found", issues.len());
    }
    Ok(())
}
