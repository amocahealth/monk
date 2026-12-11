//! Claims and evidence behind the window (docs/research.md): the balance
//! of each claim and hypothesis, the contradictions (less the dismissed
//! ones), questions, provenance, and new research notes linked to the
//! one open.
//!
//! Dismissals are Monk's own state, in `.monk/research/dismissed.toml`,
//! not vault notes: dismissing changes no note.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use monk_research::discourse::{self, Balance, Contradiction, Question, Step};
use monk_vault::{FileOp, frontmatter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::research::Plan;
use crate::{App, AppError};

/// What the user dismissed, by key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dismissed {
    /// [`Contradiction::key`]s.
    #[serde(default)]
    pub contradictions: BTreeSet<String>,
    /// Bridge keys (docs/research.md, Bridges).
    #[serde(default)]
    pub bridges: BTreeSet<String>,
}

/// The contradictions to show, and how many were dismissed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contradictions {
    /// Not dismissed, most severe first.
    pub open: Vec<Contradiction>,
    /// Dismissed ones, kept for "Show dismissed".
    pub dismissed: Vec<Contradiction>,
}

impl App {
    /// Every claim and hypothesis, weighed.
    pub fn claims(&self) -> Vec<Balance> {
        self.with_corpus(discourse::balances)
    }

    /// The balance of the note at `path`, if it is in the vault.
    pub fn balance_of(&self, path: &str) -> Option<Balance> {
        self.with_corpus(|c| Some(discourse::balance(c, c.index_of(path)?)))
    }

    /// Every `Question` and what answers it.
    pub fn questions(&self) -> Vec<Question> {
        self.with_corpus(discourse::questions)
    }

    /// The question at `path`.
    pub fn question_of(&self, path: &str) -> Option<Question> {
        self.with_corpus(|c| Some(discourse::question(c, c.index_of(path)?)))
    }

    /// Where the note at `path` comes from.
    pub fn provenance(&self, path: &str) -> Option<Step> {
        self.with_corpus(|c| {
            Some(discourse::provenance(
                c,
                c.index_of(path)?,
                discourse::MAX_DEPTH,
            ))
        })
    }

    /// The vault's contradictions, split by whether they were dismissed.
    pub fn contradictions(&self) -> Contradictions {
        let dismissed = self.dismissed();
        let (gone, open) = self
            .with_corpus(discourse::contradictions)
            .into_iter()
            .partition(|c| dismissed.contradictions.contains(&c.key()));
        Contradictions {
            open,
            dismissed: gone,
        }
    }

    fn dismissed_path(&self) -> PathBuf {
        self.state_dir().join("research").join("dismissed.toml")
    }

    /// What was dismissed; nothing when the file is missing or unreadable.
    pub fn dismissed(&self) -> Dismissed {
        std::fs::read_to_string(self.dismissed_path())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Dismiss contradiction `key` (or bring it back with `on = false`).
    pub fn dismiss_contradiction(&self, key: &str, on: bool) -> Result<(), AppError> {
        self.edit_dismissed(|d| set(&mut d.contradictions, key, on))
    }

    /// Dismiss bridge `key` (or bring it back with `on = false`).
    pub fn dismiss_bridge(&self, key: &str, on: bool) -> Result<(), AppError> {
        self.edit_dismissed(|d| set(&mut d.bridges, key, on))
    }

    fn edit_dismissed(&self, f: impl FnOnce(&mut Dismissed)) -> Result<(), AppError> {
        let mut d = self.dismissed();
        f(&mut d);
        let text = toml::to_string(&d).map_err(|e| AppError::Invalid(e.to_string()))?;
        let text = format!(
            "# Contradictions and bridges dismissed in Monk's research views.\n# Delete a line to see it again.\n{text}"
        );
        crate::panes::write_atomic(&self.dismissed_path(), text.as_bytes())
    }

    /// Plan a new note of `type_name` called `title`, linked through
    /// `links` (`(property, vault path)`): "+ Evidence for" makes an
    /// `Evidence` note with `supports: [[the claim]]`.
    pub fn plan_research_note(
        &self,
        type_name: &str,
        title: &str,
        links: &[(&str, &str)],
    ) -> Result<Plan, AppError> {
        let mut p = self.plan_typed_note(type_name, title, &BTreeMap::new())?;
        for (prop, target) in links {
            let link = Value::String(format!("[[{}]]", link_name(target)));
            p.text = frontmatter::set_property(&p.text, prop, &Value::Array(vec![link]));
        }
        if let Some(FileOp::Put { content, .. }) = p.ops.first_mut() {
            *content = p.text.clone().into_bytes();
        }
        let about = links
            .iter()
            .map(|(prop, target)| format!("{prop} {}", link_name(target)))
            .collect::<Vec<_>>()
            .join(", ");
        let summary = match about.is_empty() {
            true => format!("A new {} note", p.type_name),
            false => format!("A new {} note: {about}", p.type_name),
        };
        Ok(self.plan_of(
            format!("New {}: {title}", p.type_name),
            summary,
            p.ops,
            Vec::new(),
        ))
    }
}

fn set(keys: &mut BTreeSet<String>, key: &str, on: bool) {
    if on {
        keys.insert(key.to_owned());
    } else {
        keys.remove(key);
    }
}

/// How a wikilink names the note at `path`: its file name, without `.md`.
fn link_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn vault() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        crate::init_research_vault(dir.path()).unwrap();
        let w = |p: &str, t: &str| {
            let p = dir.path().join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap();
        };
        w(
            "Claims/Sleep helps.md",
            "---\ntype: Claim\nconfidence: high\n---\n# Sleep helps\n",
        );
        w(
            "Evidence/For.md",
            "---\ntype: Evidence\nstrength: strong\nsupports: [\"[[Sleep helps]]\"]\n---\n# For\n",
        );
        w(
            "Evidence/Against.md",
            "---\ntype: Evidence\nstrength: strong\nopposes: [\"[[Sleep helps]]\"]\n---\n# Against\n",
        );
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    #[test]
    fn claims_are_weighed_and_contradictions_dismissed() {
        let (_dir, app) = vault();
        let claims = app.claims();
        assert_eq!(claims.len(), 1);
        assert_eq!((claims[0].for_weight(), claims[0].against_weight()), (3, 3));

        let c = app.contradictions();
        assert_eq!(c.open.len(), 1);
        let key = c.open[0].key();
        app.dismiss_contradiction(&key, true).unwrap();
        let c = app.contradictions();
        assert!(c.open.is_empty());
        assert_eq!(c.dismissed.len(), 1);
        assert!(
            fs::read_to_string(app.state_dir().join("research/dismissed.toml"))
                .unwrap()
                .contains(&key)
        );
        app.dismiss_contradiction(&key, false).unwrap();
        assert_eq!(app.contradictions().open.len(), 1);
    }

    #[test]
    fn new_evidence_links_to_its_claim_and_waits_for_review() {
        let (dir, app) = vault();
        let plan = app
            .plan_research_note(
                "Evidence",
                "Recall test",
                &[("supports", "Claims/Sleep helps.md")],
            )
            .unwrap();
        assert_eq!(plan.files[0].path, "Evidence/Recall test.md");
        assert!(
            !dir.path().join("Evidence/Recall test.md").exists(),
            "a plan writes nothing"
        );
        app.apply_plan(&plan).unwrap();
        let text = fs::read_to_string(dir.path().join("Evidence/Recall test.md")).unwrap();
        assert!(
            text.contains("supports:\n  - \"[[Sleep helps]]\""),
            "{text}"
        );
        assert_eq!(app.claims()[0].support.len(), 2);
    }
}
