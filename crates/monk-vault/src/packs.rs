//! Type packs: ready-made sets of type definitions and their templates
//! that Monk can add to a vault (`monk types add research`, `monk init
//! --preset research`). A pack only ever creates files: a definition or
//! template the vault already has is kept as it is. The property types it
//! declares are added to `.obsidian/types.json`, keys already there left
//! alone. Everything goes through [`Vault::apply_op`], hash-checked, with
//! history.
//!
//! The research pack (docs/adr/0030, docs/research.md) models sources,
//! claims, evidence, questions, experiments, data and concepts. The
//! reports pack (docs/reports.md) has only the `Report` type, which the
//! research pack also carries.

use std::fs;

use crate::Vault;
use crate::edit::{Applied, EditError, FileOp};
use crate::types::{CheckIssue, TypeDef, parse_type};

/// Placeholder in a pack's type definitions for the vault's templates folder.
const TEMPLATES: &str = "{{templates}}";

/// One type of a pack: its name, definition and template.
struct PackType {
    name: &'static str,
    definition: &'static str,
    template: &'static str,
}

/// A set of types Monk can add to a vault.
pub struct Pack {
    /// What `monk types add` takes: `research`.
    pub name: &'static str,
    /// One line on what it is for.
    pub description: &'static str,
    types: &'static [PackType],
}

macro_rules! pack_type {
    ($pack:literal, $name:literal) => {
        PackType {
            name: $name,
            definition: include_str!(concat!("../packs/", $pack, "/types/", $name, ".toml")),
            template: include_str!(concat!("../packs/", $pack, "/templates/", $name, ".md")),
        }
    };
}

/// Every pack Monk ships.
pub static PACKS: &[Pack] = &[
    Pack {
        name: "research",
        description: "Sources, authors, concepts and fields; questions, hypotheses, claims and evidence; experiments, protocols, datasets, results and figures",
        types: &[
            pack_type!("research", "Source"),
            pack_type!("research", "Author"),
            pack_type!("research", "Concept"),
            pack_type!("research", "Field"),
            pack_type!("research", "Question"),
            pack_type!("research", "Hypothesis"),
            pack_type!("research", "Claim"),
            pack_type!("research", "Evidence"),
            pack_type!("research", "Experiment"),
            pack_type!("research", "Protocol"),
            pack_type!("research", "Dataset"),
            pack_type!("research", "Result"),
            pack_type!("research", "Figure"),
            pack_type!("research", "Report"),
        ],
    },
    Pack {
        name: "reports",
        description: "Reports the agent writes from your notes, each citing the notes it was made from",
        types: &[pack_type!("reports", "Report")],
    },
];

/// The pack called `name`, case ignored.
pub fn pack(name: &str) -> Option<&'static Pack> {
    PACKS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
}

impl Pack {
    /// Its types' names, in the pack's order.
    pub fn type_names(&self) -> Vec<&'static str> {
        self.types.iter().map(|t| t.name).collect()
    }

    /// Its files for a vault whose templates folder is `templates`:
    /// `(vault path, text)`, each definition followed by its template.
    fn files(&self, templates: &str) -> Vec<(String, String)> {
        let folder = self.template_folder(templates);
        self.types
            .iter()
            .flat_map(|t| {
                [
                    (
                        format!("{}/types/{}.toml", monk_core::MONK_DIR, t.name),
                        t.definition.replace(TEMPLATES, templates),
                    ),
                    (format!("{folder}/{}.md", t.name), t.template.to_owned()),
                ]
            })
            .collect()
    }

    /// Where its templates go: `<templates>/<Pack>`, e.g. `Templates/Research`.
    fn template_folder(&self, templates: &str) -> String {
        let mut name = self.name.to_owned();
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        format!("{templates}/{name}")
    }

    /// Its type definitions, as a vault whose templates folder is
    /// `templates` reads them, and any problem reading them (a pack's own
    /// tests keep this empty).
    pub fn definitions(&self, templates: &str) -> (Vec<TypeDef>, Vec<CheckIssue>) {
        let mut defs = Vec::new();
        let mut issues = Vec::new();
        for (path, text) in self.files(templates) {
            let Some(name) = path
                .strip_prefix(&format!("{}/types/", monk_core::MONK_DIR))
                .and_then(|n| n.strip_suffix(".toml"))
            else {
                continue;
            };
            match parse_type(&text, name, &path) {
                Ok((def, more)) => {
                    defs.push(def);
                    issues.extend(more);
                }
                Err(problem) => issues.push(CheckIssue {
                    path,
                    key: None,
                    problem,
                }),
            }
        }
        (defs, issues)
    }
}

/// What adding a pack does to one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackFileState {
    /// Not in the vault: created.
    Create,
    /// Already in the vault, the same: nothing to do.
    Present,
    /// Already in the vault, different: kept as it is.
    Kept,
}

/// One file of a pack, in a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackFile {
    /// Vault path.
    pub path: String,
    /// What happens to it.
    pub state: PackFileState,
    /// The pack's text for it.
    pub text: String,
}

/// What adding a pack to a vault would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackPlan {
    /// The pack's name.
    pub pack: &'static str,
    /// Every file of the pack, in order.
    pub files: Vec<PackFile>,
    /// The write to `.obsidian/types.json` for the property types the vault
    /// does not list yet: the write, its old text and its new text.
    pub types_json: Option<(FileOp, String, String)>,
}

impl PackPlan {
    /// The writes, in order: new files, then `.obsidian/types.json`.
    pub fn ops(&self) -> Vec<FileOp> {
        let mut ops: Vec<FileOp> = self
            .files
            .iter()
            .filter(|f| f.state == PackFileState::Create)
            .map(|f| FileOp::Put {
                path: f.path.clone(),
                base_hash: None,
                content: f.text.clone().into_bytes(),
            })
            .collect();
        ops.extend(self.types_json.iter().map(|(op, _, _)| op.clone()));
        ops
    }

    /// Whether there is nothing to write.
    pub fn is_empty(&self) -> bool {
        self.ops().is_empty()
    }
}

impl Vault {
    /// The vault's templates folder (`[app] templates`, `Templates` when
    /// unset), without leading or trailing slashes.
    pub fn templates_folder(&self) -> String {
        let config = monk_core::Config::load(self.root()).unwrap_or_default();
        let folder = config
            .app
            .templates
            .to_string_lossy()
            .replace('\\', "/")
            .trim_matches('/')
            .to_owned();
        if folder.is_empty() {
            "Templates".into()
        } else {
            folder
        }
    }

    /// Plan adding `pack`: which files it creates and which the vault
    /// already has, and the property types it adds to
    /// `.obsidian/types.json`. Writes nothing.
    pub fn plan_pack(&self, pack: &'static Pack) -> Result<PackPlan, EditError> {
        let templates = self.templates_folder();
        let mut files = Vec::new();
        for (path, text) in pack.files(&templates) {
            let full = self.root().join(&path);
            let state = match fs::read(&full) {
                Ok(have) if have == text.as_bytes() => PackFileState::Present,
                Ok(_) => PackFileState::Kept,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => PackFileState::Create,
                Err(source) => return Err(EditError::Io { path: full, source }),
            };
            files.push(PackFile { path, state, text });
        }
        // The property types of the definitions that will be the vault's:
        // the pack's, except where the vault keeps its own.
        let kept: Vec<&str> = files
            .iter()
            .filter(|f| f.state == PackFileState::Kept)
            .map(|f| f.path.as_str())
            .collect();
        let (defs, _) = pack.definitions(&templates);
        let defs: Vec<&TypeDef> = defs
            .iter()
            .filter(|d| !kept.contains(&d.path.as_str()))
            .collect();
        let types_json = self.schema().types_json_update_all(&defs);
        Ok(PackPlan {
            pack: pack.name,
            files,
            types_json,
        })
    }

    /// Carry out `plan`: create its new files and update
    /// `.obsidian/types.json`, each hash-checked. A file that appeared
    /// since the plan was made is skipped, not replaced.
    pub fn apply_pack(&self, plan: &PackPlan) -> Result<Vec<(String, Applied)>, EditError> {
        plan.ops()
            .iter()
            .map(|op| {
                let path = match op {
                    FileOp::Put { path, .. } => path.clone(),
                    other => format!("{other:?}"),
                };
                Ok((path, self.apply_op(op)?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use monk_core::PropType;

    use super::*;
    use crate::parse_note;
    use crate::types::Relation;

    fn research() -> &'static Pack {
        pack("Research").unwrap()
    }

    #[test]
    fn the_research_pack_reads_cleanly() {
        let (defs, issues) = research().definitions("Templates");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(defs.len(), 14);
        let claim = defs.iter().find(|d| d.name == "Claim").unwrap();
        assert_eq!(claim.folder.as_deref(), Some("Claims"));
        assert_eq!(
            claim.template.as_deref(),
            Some("Templates/Research/Claim.md")
        );
        let supports = claim.property("supports").unwrap();
        assert_eq!(
            (supports.ty, supports.multiple, supports.relation),
            (Some(PropType::Link), true, Some(Relation::Supports))
        );
        // A property name means one Obsidian type across the pack, since
        // `.obsidian/types.json` is vault-wide.
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        for d in &defs {
            for p in &d.properties {
                let ty = p.obsidian_type().unwrap();
                let first = *seen.entry(p.name.as_str()).or_insert(ty);
                assert_eq!(first, ty, "{} in {}", p.name, d.name);
            }
        }
        // Every relation in the set is used somewhere.
        for r in Relation::ALL {
            assert!(
                defs.iter()
                    .flat_map(|d| &d.properties)
                    .any(|p| p.relation == Some(r)),
                "{r} unused"
            );
        }
    }

    #[test]
    fn templates_name_their_type() {
        for t in research().types {
            let note = parse_note(std::path::Path::new("t.md"), t.template);
            assert_eq!(note.note_type.as_deref(), Some(t.name), "{}", t.name);
        }
    }

    #[test]
    fn adding_a_pack_creates_only_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".monk/types")).unwrap();
        fs::create_dir_all(root.join(".obsidian")).unwrap();
        fs::write(root.join(".monk/types/Claim.toml"), "folder = \"Mine\"\n").unwrap();
        fs::write(
            root.join(".obsidian/types.json"),
            "{\"types\": {\"status\": \"text\"}}",
        )
        .unwrap();
        let vault = Vault::open(root).unwrap();

        let plan = vault.plan_pack(research()).unwrap();
        let state = |p: &str| plan.files.iter().find(|f| f.path == p).unwrap().state;
        assert_eq!(state(".monk/types/Claim.toml"), PackFileState::Kept);
        assert_eq!(state(".monk/types/Source.toml"), PackFileState::Create);
        assert_eq!(state("Templates/Research/Claim.md"), PackFileState::Create);
        let (_, old, new) = plan.types_json.clone().unwrap();
        assert!(old.contains("status"));
        assert!(new.contains("\"doi\": \"text\"") && new.contains("\"cites\": \"multitext\""));
        // Claim's own properties are the vault's: `confidence` is only Claim's.
        assert!(!new.contains("confidence"));

        let applied = vault.apply_pack(&plan).unwrap();
        assert_eq!(applied.len(), 27 + 1);
        assert!(applied.iter().all(|(_, a)| *a == Applied::Written));
        assert_eq!(
            fs::read_to_string(root.join(".monk/types/Claim.toml")).unwrap(),
            "folder = \"Mine\"\n"
        );
        let schema = vault.schema();
        assert_eq!(schema.types.len(), 14);
        assert_eq!(
            schema.type_def("Source").unwrap().template.as_deref(),
            Some("Templates/Research/Source.md")
        );

        // Adding it again does nothing.
        let again = vault.plan_pack(research()).unwrap();
        assert!(again.is_empty(), "{:?}", again.ops());
    }

    #[test]
    fn templates_follow_the_vaults_templates_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = monk_core::Config::default();
        cfg.app.templates = "_meta/templates/".into();
        cfg.save(dir.path()).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let plan = vault.plan_pack(research()).unwrap();
        assert!(
            plan.files
                .iter()
                .any(|f| f.path == "_meta/templates/Research/Source.md")
        );
        let source = plan
            .files
            .iter()
            .find(|f| f.path == ".monk/types/Source.toml")
            .unwrap();
        assert!(
            source
                .text
                .contains("template = \"_meta/templates/Research/Source.md\"")
        );
    }
}
