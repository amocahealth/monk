//! A fixed set of questions that guards prompt, tool and model changes
//! (`monk eval`). Each case names the notes a good answer cites and terms it
//! must mention; the scorer reads the answer's `[[wikilinks]]` and paths.
//! Scoring needs no model, so it is tested offline; a live run needs a key.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use monk_core::Note;
use monk_vault::{Resolver, Target};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// The questions over `examples/vault`, built in.
pub const BUILTIN: &str = include_str!("../evals/questions.json");

/// A set of eval questions.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EvalSet {
    /// The vault the questions are about.
    #[serde(default)]
    pub vault: String,
    /// The questions.
    pub cases: Vec<Case>,
}

/// One question and what a good answer contains.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Case {
    /// A short name for the case.
    pub id: String,
    /// What is asked.
    pub question: String,
    /// Vault paths a good answer cites (any one is enough to pass).
    pub cite: Vec<String>,
    /// Terms the answer must contain, case ignored.
    #[serde(default)]
    pub mention: Vec<String>,
    /// Tools the agent must call on the way (`run_view` for a question
    /// about numbers, `create_report` for a report).
    #[serde(default)]
    pub tools: Vec<String>,
}

impl EvalSet {
    /// Parses an eval set from its JSON.
    pub fn parse(json: &str) -> Result<EvalSet, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// How one answer did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Score {
    /// The case's id.
    pub id: String,
    /// Whether every required term is there and, if the case expects any citation, at least one is.
    pub passed: bool,
    /// Expected notes the answer cited.
    pub cited: Vec<String>,
    /// Expected notes it did not.
    pub uncited: Vec<String>,
    /// Required terms it left out.
    pub missing: Vec<String>,
    /// Required tools it never called.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unused: Vec<String>,
    /// 0..1: the mean of citation recall and term recall.
    pub score: f64,
    /// Why the case got no answer (the API failed, say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

static WIKILINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\]|#^]+)").expect("valid regex"));

/// The vault paths an answer cites: its wikilinks, resolved as the vault
/// resolves them, and any note path it spells out.
pub fn citations(answer: &str, notes: &[Note]) -> BTreeSet<String> {
    let resolver = Resolver::new(notes);
    let mut out = BTreeSet::new();
    for c in WIKILINK.captures_iter(answer) {
        if let Target::Note(id) = resolver.resolve(&c[1])
            && let Some(n) = notes.iter().find(|n| n.id == id)
        {
            out.insert(n.path.clone());
        }
    }
    // A path spelled out, as a whole: `Books/Dune.md` does not cite `Dune.md`.
    // A sentence may end right after it.
    let before = |c: char| c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-');
    let after = |c: char| c.is_alphanumeric() || matches!(c, '/' | '_' | '-');
    for n in notes {
        if occurs(answer, &n.path, before, after) {
            out.insert(n.path.clone());
        }
    }
    out
}

/// Whether `needle` occurs in `hay` as a whole: the character before it is
/// not `before`, the one after it not `after`.
fn occurs(
    hay: &str,
    needle: &str,
    before: impl Fn(char) -> bool,
    after: impl Fn(char) -> bool,
) -> bool {
    if needle.is_empty() {
        return false;
    }
    hay.match_indices(needle).any(|(i, _)| {
        !hay[..i].chars().next_back().is_some_and(&before)
            && !hay[i + needle.len()..].chars().next().is_some_and(&after)
    })
}

/// A term mentioned as a word: "not" is not in "notes", "Rust" not in "trust".
fn mentions(answer_lower: &str, term: &str) -> bool {
    occurs(
        answer_lower,
        &term.to_lowercase(),
        char::is_alphanumeric,
        char::is_alphanumeric,
    )
}

/// Scores `answer` to `case`: which expected notes it cites (resolved against `notes`) and which terms it mentions.
pub fn score(case: &Case, answer: &str, notes: &[Note]) -> Score {
    let cites = citations(answer, notes);
    let (cited, uncited): (Vec<String>, Vec<String>) =
        case.cite.iter().cloned().partition(|p| cites.contains(p));
    let lower = answer.to_lowercase();
    let missing: Vec<String> = case
        .mention
        .iter()
        .filter(|t| !mentions(&lower, t))
        .cloned()
        .collect();
    let recall = |hit: usize, all: usize| {
        if all == 0 {
            1.0
        } else {
            hit as f64 / all as f64
        }
    };
    let cite_recall = recall(cited.len(), case.cite.len());
    let term_recall = recall(case.mention.len() - missing.len(), case.mention.len());
    Score {
        id: case.id.clone(),
        passed: missing.is_empty() && (case.cite.is_empty() || !cited.is_empty()),
        cited,
        uncited,
        missing,
        unused: Vec::new(),
        score: (cite_recall + term_recall) / 2.0,
        error: None,
    }
}

/// Mark the tools `case` needs that were not `called`; a case that missed
/// one does not pass.
pub fn require_tools(case: &Case, called: &[String], s: &mut Score) {
    s.unused = case
        .tools
        .iter()
        .filter(|t| !called.contains(t))
        .cloned()
        .collect();
    if !s.unused.is_empty() {
        s.passed = false;
    }
}

/// Cases passed and the mean score.
pub fn summary(scores: &[Score]) -> (usize, f64) {
    let passed = scores.iter().filter(|s| s.passed).count();
    let mean = if scores.is_empty() {
        0.0
    } else {
        scores.iter().map(|s| s.score).sum::<f64>() / scores.len() as f64
    };
    (passed, mean)
}

/// Ask every case (or the one named `only`) in a fresh session and score
/// the answers against `notes` (the vault's scan). `done` hears each result
/// as it comes. Writes are whatever the agent's approver decides; `monk
/// eval` rejects them all.
pub fn run(
    agent: &mut crate::Agent,
    set: &EvalSet,
    only: Option<&str>,
    notes: &[Note],
    done: &mut dyn FnMut(&Case, &str, &Score),
) -> Result<Vec<Score>, crate::AgentError> {
    /// Hears only which tools were called.
    #[derive(Default)]
    struct Silent(Vec<String>);
    impl crate::Events for Silent {}
    impl crate::Display for Silent {
        fn tool(&mut self, name: &str, _input: &serde_json::Value) {
            self.0.push(name.to_owned());
        }
    }
    let mut out = Vec::new();
    for case in set.cases.iter().filter(|c| only.is_none_or(|o| o == c.id)) {
        let mut session = agent.start(&format!("eval: {}", case.id))?;
        let mut heard = Silent::default();
        let s = match agent.ask(&mut session, &case.question, &mut heard) {
            Ok(turn) => {
                let mut s = score(case, &turn.text, notes);
                require_tools(case, &heard.0, &mut s);
                done(case, &turn.text, &s);
                s
            }
            // No case can pass without credentials: stop.
            Err(e @ crate::AgentError::Credentials(_)) => return Err(e),
            // One failed call costs that case, not the run.
            Err(e) => {
                let mut s = score(case, "", notes);
                s.passed = false;
                s.score = 0.0;
                s.error = Some(e.to_string());
                done(case, "", &s);
                s
            }
        };
        out.push(s);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn notes() -> Vec<Note> {
        [
            ("Books/Dune.md", "# Dune\n"),
            ("People/Frank Herbert.md", "# Frank Herbert\n"),
            ("Reading list.md", "# Reading list\n"),
        ]
        .iter()
        .map(|(p, t)| monk_vault::parse_note(Path::new(p), t))
        .collect()
    }

    #[test]
    fn the_builtin_set_parses_and_names_real_notes() {
        let set = EvalSet::parse(BUILTIN).unwrap();
        assert!(set.cases.len() >= 15);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/vault");
        for c in &set.cases {
            // A case checks citations, or that the right tool was used.
            assert!(!c.cite.is_empty() || !c.tools.is_empty(), "{}", c.id);
            for p in &c.cite {
                assert!(root.join(p).is_file(), "{}: no {p} in examples/vault", c.id);
            }
        }
        let ids: BTreeSet<&str> = set.cases.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), set.cases.len(), "ids are unique");
    }

    #[test]
    fn a_case_can_require_a_tool() {
        let case = Case {
            id: "chart".into(),
            question: "How many?".into(),
            cite: Vec::new(),
            mention: Vec::new(),
            tools: vec!["run_view".into()],
        };
        let mut s = score(&case, "Four.", &notes());
        assert!(s.passed);
        require_tools(&case, &["search_notes".into()], &mut s);
        assert!(!s.passed);
        assert_eq!(s.unused, ["run_view"]);
        let mut s = score(&case, "Four.", &notes());
        require_tools(&case, &["vault_schema".into(), "run_view".into()], &mut s);
        assert!(s.passed && s.unused.is_empty());
    }

    #[test]
    fn citations_resolve_like_the_vault() {
        let n = notes();
        let c = citations(
            "By [[Frank Herbert|Herbert]], see [[Dune#Plot]] and Reading list.md. [[Nowhere]]",
            &n,
        );
        assert_eq!(
            c.into_iter().collect::<Vec<_>>(),
            [
                "Books/Dune.md",
                "People/Frank Herbert.md",
                "Reading list.md"
            ]
        );
    }

    #[test]
    fn scores_need_terms_and_one_citation() {
        let n = notes();
        let case = Case {
            id: "dune".into(),
            question: "Who wrote Dune?".into(),
            cite: vec!["Books/Dune.md".into(), "People/Frank Herbert.md".into()],
            mention: vec!["Frank Herbert".into()],
            tools: Vec::new(),
        };
        let good = score(&case, "frank herbert wrote it ([[Dune]]).", &n);
        assert!(good.passed);
        assert_eq!(good.uncited, ["People/Frank Herbert.md"]);
        assert!((good.score - 0.75).abs() < 1e-9);
        let uncited = score(&case, "Frank Herbert.", &n);
        assert!(!uncited.passed && uncited.score == 0.5);
        let wrong = score(&case, "Asimov wrote it, see [[Dune]].", &n);
        assert!(!wrong.passed && wrong.missing == ["Frank Herbert"]);
        assert!((wrong.score - 0.25).abs() < 1e-9);
        let (passed, mean) = summary(&[good, uncited, wrong]);
        assert_eq!(passed, 1);
        assert!((mean - 0.5).abs() < 1e-9);
        // Words, not substrings: "notes" does not mention "not".
        let missing = Case {
            id: "missing".into(),
            question: "?".into(),
            cite: vec![],
            mention: vec!["not".into()],
            tools: vec![],
        };
        assert!(!score(&missing, "Your notes in [[Dune]] cover it.", &n).passed);
        assert!(score(&missing, "There is NOT a note on that.", &n).passed);
        // A path cites only itself, whole.
        let c = citations("See Books/Dune.md.", &n);
        assert_eq!(c.into_iter().collect::<Vec<_>>(), ["Books/Dune.md"]);
        let root = vec![monk_vault::parse_note(Path::new("Dune.md"), "# Dune\n")];
        assert!(citations("See Books/Dune.md.", &root).is_empty());
        let (passed, mean) = summary(&[]);
        assert_eq!((passed, mean), (0, 0.0));
    }
}
