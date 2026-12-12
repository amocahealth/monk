//! What the agent panel does with an answer (docs/reports.md): a
//! ` ```base ` or ` ```chart ` block goes into the open note or into a
//! `.base` file of its own, and the whole answer can become a note. Each
//! is a user action; the files are shown as a plan before anything is
//! written.

use monk_vault::FileOp;
use monk_vault::citations;

use crate::research::Plan;
use crate::{App, AppError, clock};

/// Where and what to insert to put a fenced block at the end of `text`,
/// after a blank line: `(byte offset, text)`.
pub fn append_block(text: &str, lang: &str, code: &str) -> (usize, String) {
    let sep = match () {
        _ if text.trim().is_empty() => "",
        _ if text.ends_with("\n\n") => "",
        _ if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let code = code.trim_end_matches('\n');
    (text.len(), format!("{sep}```{lang}\n{code}\n```\n"))
}

use monk_agent::report::file_stem;

impl App {
    /// A vault path in `folder` for `stem` + `ext` that no file has.
    fn free_path(&self, folder: &str, stem: &str, ext: &str) -> String {
        let at = |n: usize| {
            let name = if n == 1 {
                format!("{stem}{ext}")
            } else {
                format!("{stem} {n}{ext}")
            };
            if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            }
        };
        (1..)
            .map(at)
            .find(|p| !self.root().join(p).exists())
            .unwrap_or_else(|| at(1))
    }

    /// Save a ` ```base ` or ` ```chart ` block from an answer as a
    /// `.base` file at the vault's top level, named after its title. A
    /// `cypher:` chart has no base form and is refused.
    pub fn plan_save_base(&self, lang: &str, code: &str) -> Result<Plan, AppError> {
        let text = match lang {
            "chart" => monk_vault::chart::block_to_base(code)?,
            "base" => {
                monk_vault::base::parse_base(code)?;
                let mut t = code.trim_end().to_owned();
                t.push('\n');
                t
            }
            other => {
                return Err(AppError::Invalid(format!(
                    "only base and chart blocks can be saved as .base, not {other}"
                )));
            }
        };
        let b = monk_vault::base::parse_base(&text)?;
        let name = b.views.first().map_or("View", |v| v.name.as_str());
        let path = self.free_path("", &file_stem(name, "View"), ".base");
        let op = FileOp::Put {
            path: path.clone(),
            base_hash: None,
            content: text.into_bytes(),
        };
        Ok(self.plan_of(
            format!("Save {path}"),
            "a view from the agent's answer".into(),
            vec![op],
            Vec::new(),
        ))
    }

    /// Save an answer as a new note in `Answers/`: the question, the day,
    /// and the notes it cites as `sources`.
    pub fn plan_answer_note(&self, question: &str, answer: &str) -> Result<Plan, AppError> {
        let answer = answer.trim();
        if answer.is_empty() {
            return Err(AppError::Invalid("the answer is empty".into()));
        }
        let check = citations::check(answer, &self.notes());
        let q = |s: &str| serde_json::Value::from(s).to_string();
        let mut text = format!(
            "---\nquestion: {}\nanswered: {}\ngenerator: monk agent\n",
            q(question.trim()),
            clock().today
        );
        if !check.sources.is_empty() {
            text.push_str("sources:\n");
            for c in &check.sources {
                let link = format!("[[{}]]", c.path.trim_end_matches(".md"));
                text.push_str(&format!("  - {}\n", q(&link)));
            }
        }
        text.push_str("---\n\n");
        text.push_str(answer);
        text.push('\n');
        let path = self.free_path("Answers", &file_stem(question, "Answer"), ".md");
        let notes = check
            .broken
            .iter()
            .map(|b| format!("{} does not resolve: {}", b.text, b.why))
            .collect();
        let op = FileOp::Put {
            path: path.clone(),
            base_hash: None,
            content: text.into_bytes(),
        };
        Ok(self.plan_of(
            format!("Save {path}"),
            format!("the answer, citing {} note(s)", check.sources.len()),
            vec![op],
            notes,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_go_at_the_end_after_a_blank_line() {
        let (at, text) = append_block("# Note\nText", "chart", "chart: pie\nx: status\n");
        assert_eq!(at, 11);
        assert_eq!(text, "\n\n```chart\nchart: pie\nx: status\n```\n");
        assert_eq!(
            append_block("", "base", "views: []").1,
            "```base\nviews: []\n```\n"
        );
        assert!(append_block("a\n\n", "base", "x").1.starts_with("```"));
    }
}
