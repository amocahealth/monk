//! Mission templates: the roles a mission's sub-agents play, the kinds of
//! task the planner may plan, and which kinds are reviewed and delivered.
//!
//! Built in: `book`, `screenplay`, `curriculum` (`templates/*.toml`). A
//! vault can add or override one in `.monk/missions/templates/<name>.toml`.
//! A mission keeps the text of its template, so editing a template later
//! never changes a mission under way.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::MissionError;

/// The built-in templates: name and TOML text.
pub const BUILT_IN: &[(&str, &str)] = &[
    ("book", include_str!("../templates/book.toml")),
    ("screenplay", include_str!("../templates/screenplay.toml")),
    ("curriculum", include_str!("../templates/curriculum.toml")),
];

/// Read tools on the mission's memory: every role has them.
pub const MEMORY_READ: &[&str] = &["memory_search", "memory_query", "get_artifact"];
/// Read tools on the user's vault a role may add.
pub const VAULT_READ: &[&str] = &[
    "search_notes",
    "read_note",
    "note_links",
    "graph_query",
    "recall",
    "semantic_search",
    "vault_schema",
    "run_view",
];
/// Writes to the mission's memory a role may add.
pub const MEMORY_WRITE: &[&str] = &[
    "record_facts",
    "retract_fact",
    "upsert_entities",
    "raise_issue",
    "record_decisions",
];
/// The planner's own tools.
pub const PLANNER_TOOLS: &[&str] = &["propose_tasks", "record_decisions", "upsert_entities"];
/// The one tool every working role has: hand in the piece.
pub const SUBMIT: &str = "submit_artifact";
/// The role that plans.
pub const PLANNER: &str = "planner";

/// A mission template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    /// Its name.
    pub name: String,
    /// One line about it.
    pub description: String,
    /// Packs from `examples/relate` that suit it, as a hint for `new`.
    #[serde(default)]
    pub seeds: Vec<String>,
    /// The roles; one is `planner`.
    pub roles: Vec<Role>,
    /// The kinds of task.
    pub kinds: Vec<Kind>,
}

/// A role a sub-agent plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// Its name.
    pub name: String,
    /// Its instructions, after the rules every sub-agent follows.
    pub prompt: String,
    /// Tools beyond the ones its kind of role always has.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Its effort (`low` to `max`); empty: `[mission] effort`.
    #[serde(default)]
    pub effort: String,
}

/// A kind of task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    /// Its name (lower-case letters, digits, `-`).
    pub name: String,
    /// What a task of this kind produces.
    pub description: String,
    /// The role that does it.
    pub role: String,
    /// The role that reviews what it produces, if any.
    #[serde(default)]
    pub review_by: Option<String>,
    /// Whether finished pieces become notes (`monk mission deliver`).
    #[serde(default)]
    pub deliver: bool,
    /// The delivered note's `type`.
    #[serde(default)]
    pub note_type: String,
    /// Where a delivered note goes: `{mission}`, `{title}`, `{kind}`,
    /// `{order}` and `{order:02}` are filled in.
    #[serde(default = "default_path")]
    pub path: String,
}

fn default_path() -> String {
    "Missions/{mission}/{order:02} {title}.md".into()
}

impl Template {
    /// Parse and check a template.
    pub fn parse(text: &str) -> Result<Template, MissionError> {
        let t: Template =
            toml::from_str(text).map_err(|e| MissionError::Invalid(format!("template: {e}")))?;
        t.check()?;
        Ok(t)
    }

    fn check(&self) -> Result<(), MissionError> {
        let bad = |m: String| {
            Err(MissionError::Invalid(format!(
                "template {}: {m}",
                self.name
            )))
        };
        if self.role(PLANNER).is_none() {
            return bad("needs a role named `planner`".into());
        }
        let known = |t: &str| {
            MEMORY_READ.contains(&t)
                || VAULT_READ.contains(&t)
                || MEMORY_WRITE.contains(&t)
                || PLANNER_TOOLS.contains(&t)
                || t == SUBMIT
        };
        for r in &self.roles {
            if self.roles.iter().filter(|x| x.name == r.name).count() > 1 {
                return bad(format!("role {} is named twice", r.name));
            }
            if let Some(t) = r.tools.iter().find(|t| !known(t)) {
                return bad(format!(
                    "role {}: no tool {t:?} (sub-agents never get the vault's write tools)",
                    r.name
                ));
            }
        }
        if self.kinds.is_empty() {
            return bad("needs at least one kind of task".into());
        }
        for k in &self.kinds {
            if crate::slug(&k.name) != k.name {
                return bad(format!(
                    "kind {:?}: use lower-case letters, digits and `-`",
                    k.name
                ));
            }
            if self.kinds.iter().filter(|x| x.name == k.name).count() > 1 {
                return bad(format!("kind {} is named twice", k.name));
            }
            if k.role == PLANNER || self.role(&k.role).is_none() {
                return bad(format!("kind {}: no working role {:?}", k.name, k.role));
            }
            if let Some(r) = &k.review_by
                && (r == PLANNER || self.role(r).is_none())
            {
                return bad(format!("kind {}: no reviewing role {r:?}", k.name));
            }
            if !k.path.ends_with(".md") {
                return bad(format!("kind {}: the path must end in .md", k.name));
            }
        }
        Ok(())
    }

    /// The role named `name`.
    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|r| r.name == name)
    }

    /// The kind named `name`.
    pub fn kind(&self, name: &str) -> Option<&Kind> {
        self.kinds.iter().find(|k| k.name == name)
    }

    /// The tools role `name` may use: the memory reads, then the planner's
    /// tools or `submit_artifact`, then the role's own.
    pub fn tools_of(&self, name: &str) -> Vec<String> {
        let mut out: Vec<String> = MEMORY_READ.iter().map(|s| (*s).to_owned()).collect();
        if name == PLANNER {
            out.extend(PLANNER_TOOLS.iter().map(|s| (*s).to_owned()));
        } else {
            out.push(SUBMIT.to_owned());
        }
        if let Some(r) = self.role(name) {
            for t in &r.tools {
                if !out.contains(t) {
                    out.push(t.clone());
                }
            }
        }
        out
    }
}

/// Where a vault's own templates are.
pub fn dir(vault_root: &Path) -> PathBuf {
    crate::mission::missions_dir(vault_root).join("templates")
}

/// The template `name` and its text: the vault's own, else a built-in one.
pub fn find(vault_root: &Path, name: &str) -> Result<(Template, String), MissionError> {
    let own = dir(vault_root).join(format!("{name}.toml"));
    let text = if own.is_file() {
        std::fs::read_to_string(&own).map_err(crate::error::io(&own))?
    } else if let Some((_, t)) = BUILT_IN.iter().find(|(n, _)| *n == name) {
        (*t).to_owned()
    } else {
        let names: Vec<String> = list(vault_root).into_iter().map(|t| t.0).collect();
        return Err(MissionError::Invalid(format!(
            "no mission template {name:?}; there are: {}",
            names.join(", ")
        )));
    };
    Ok((Template::parse(&text)?, text))
}

/// Every template: name, description, and whether the vault defines it.
pub fn list(vault_root: &Path) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir(vault_root)) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("toml")
                && let Ok(text) = std::fs::read_to_string(&p)
                && let Ok(t) = Template::parse(&text)
            {
                out.push((t.name, t.description, true));
            }
        }
    }
    for (name, text) in BUILT_IN {
        if !out.iter().any(|o| o.0 == *name)
            && let Ok(t) = Template::parse(text)
        {
            out.push(((*name).to_owned(), t.description, false));
        }
    }
    out.sort();
    out
}

/// A delivered note's path from a kind's pattern.
pub fn fill_path(pattern: &str, mission: &str, title: &str, kind: &str, order: i64) -> String {
    let safe = |s: &str| -> String {
        let cleaned: String = s
            .chars()
            .map(|c| match c {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
                c if c.is_control() => ' ',
                c => c,
            })
            .collect();
        let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        let trimmed = joined.trim_matches('.').trim();
        if trimmed.is_empty() {
            "Untitled".into()
        } else {
            trimmed.chars().take(100).collect()
        }
    };
    pattern
        .replace("{mission}", &safe(mission))
        .replace("{title}", &safe(title))
        .replace("{kind}", &safe(kind))
        .replace("{order:02}", &format!("{order:02}"))
        .replace("{order}", &order.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_templates_parse() {
        for (name, text) in BUILT_IN {
            let t = Template::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(&t.name, name);
            assert!(
                t.kinds.iter().any(|k| k.deliver),
                "{name} delivers something"
            );
            assert!(!t.tools_of(PLANNER).contains(&SUBMIT.to_owned()));
            for k in &t.kinds {
                assert!(t.tools_of(&k.role).contains(&SUBMIT.to_owned()));
            }
        }
    }

    #[test]
    fn templates_cannot_grant_vault_writes() {
        let text = BUILT_IN[0]
            .1
            .replacen("tools = [", "tools = [\"create_note\", ", 1);
        let e = Template::parse(&text).unwrap_err();
        assert!(e.to_string().contains("create_note"), "{e}");
    }

    #[test]
    fn paths_are_filled_and_safe() {
        assert_eq!(
            fill_path(
                "Books/{mission}/{order:02} {title}.md",
                "The Lighthouse Archive",
                "Fresh Ink: part 1/2",
                "chapter",
                4
            ),
            "Books/The Lighthouse Archive/04 Fresh Ink part 1 2.md"
        );
        assert_eq!(fill_path("{title}.md", "m", "..", "k", 1), "Untitled.md");
    }
}
