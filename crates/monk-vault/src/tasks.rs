//! Tasks: `- [ ]` list items, with the Tasks plugin's emoji dates
//! (`📅 2026-12-10`) and Dataview fields (`[due:: 2026-12-10]`); finding
//! them (`monk tasks`) and marking one done by a reviewed patch
//! (`monk done`).

use std::sync::LazyLock;

use monk_core::{Note, Task, TaskStatus};
use regex::Regex;

use crate::Patch;

static TASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\s*>)*\s*(?:[-*+]|\d+[.)])\s+\[(.)\](?:\s+(.*?))?\s*$").expect("valid regex")
});
static EMOJI_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(📅|⏳|🛫|✅)\x{FE0F}?\s*(\d{4}-\d{2}-\d{2})").expect("valid regex")
});
static FIELD_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\[(]?\b(due|scheduled|start|completion)::\s*(\d{4}-\d{2}-\d{2})[\])]?")
        .expect("valid regex")
});
static BLOCK_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)\^([A-Za-z0-9-]+)$").expect("valid regex"));

/// The tasks in a note's full text (frontmatter included, so line numbers
/// are the file's), skipping fenced code.
pub fn parse_tasks(text: &str) -> Vec<Task> {
    let skip = crate::parse::frontmatter_block(text).map_or(0, |(_, body)| {
        let offset = body.as_ptr() as usize - text.as_ptr() as usize;
        text[..offset].matches('\n').count()
    });
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    let mut in_comment = false;
    for (i, line) in text.lines().enumerate().skip(skip) {
        // `%%comments%%` hide tasks; a line that starts inside one is not
        // a task.
        let commented = in_comment;
        if fence.is_none() {
            let code_free = crate::parse::INLINE_CODE.replace_all(line, "");
            in_comment ^= code_free.matches("%%").count() % 2 == 1;
        }
        let trimmed = line.trim_start().trim_start_matches(['>', ' ']);
        let first = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let marker: String = first
            .map(|f| trimmed.chars().take_while(|&c| c == f).collect())
            .unwrap_or_default();
        match &fence {
            Some(open) => {
                if marker.len() >= 3 && marker.starts_with(open.as_str()) {
                    fence = None;
                }
                continue;
            }
            None if marker.len() >= 3 => {
                fence = Some(marker);
                continue;
            }
            None => {}
        }
        if commented {
            continue;
        }
        let Some(cap) = TASK.captures(line) else {
            continue;
        };
        let mark = cap[1].chars().next().unwrap_or(' ');
        let text = cap.get(2).map_or("", |m| m.as_str()).to_owned();
        let mut task = Task {
            line: i + 1,
            mark: mark.to_string(),
            status: TaskStatus::of(mark),
            due: None,
            scheduled: None,
            start: None,
            done: None,
            block: BLOCK_ID.captures(&text).map(|c| c[1].to_owned()),
            text,
        };
        for c in EMOJI_DATE.captures_iter(&task.text) {
            let slot = match &c[1] {
                "📅" => &mut task.due,
                "⏳" => &mut task.scheduled,
                "🛫" => &mut task.start,
                _ => &mut task.done,
            };
            slot.get_or_insert_with(|| c[2].to_owned());
        }
        for c in FIELD_DATE.captures_iter(&task.text) {
            let slot = match &c[1] {
                "due" => &mut task.due,
                "scheduled" => &mut task.scheduled,
                "start" => &mut task.start,
                _ => &mut task.done,
            };
            slot.get_or_insert_with(|| c[2].to_owned());
        }
        out.push(task);
    }
    out
}

/// What `monk tasks` was asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskQuery {
    /// `status:todo`, `status:done`, … ; `open` (the default) is anything
    /// not done or cancelled, `all` is everything.
    pub status: Option<String>,
    /// `due:...`: which due dates to keep.
    pub due: Option<DueFilter>,
    /// `path:Projects` keeps tasks in notes under that path.
    pub path: Option<String>,
    /// Other words: all must be in the task's text (any case).
    pub words: Vec<String>,
}

/// A `due:` filter. Dates are `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq)]
pub enum DueFilter {
    /// `due:DATE`: due that day.
    On(String),
    /// `due:before:DATE`: due before that day.
    Before(String),
    /// `due:after:DATE`: due after that day.
    After(String),
    /// `due:none`
    None,
    /// `due:any`
    Any,
}

const STATUSES: &[&str] = &[
    "open",
    "all",
    "todo",
    "done",
    "in_progress",
    "cancelled",
    "other",
];

impl TaskQuery {
    /// Read `status:done due:before:2026-12-31 call sam`. Dates may be
    /// `today`, `tomorrow` or `yesterday`, given today's date.
    pub fn parse(q: &str, today: &str) -> Result<TaskQuery, String> {
        let day = |d: &str| -> Result<String, String> {
            let shift = |n: i64| {
                crate::expr::parse_date(today)
                    .map(|ms| crate::expr::date_string(ms + n * 86_400_000))
                    .ok_or_else(|| format!("not a date: {today}"))
            };
            match d {
                "today" => shift(0),
                "tomorrow" => shift(1),
                "yesterday" => shift(-1),
                d => crate::expr::parse_date(d)
                    .map(crate::expr::date_string)
                    .ok_or_else(|| format!("not a date: {d}")),
            }
        };
        let mut out = TaskQuery::default();
        for word in q.split_whitespace() {
            if let Some(s) = word.strip_prefix("status:") {
                let s = s.replace('-', "_").to_lowercase();
                if !STATUSES.contains(&s.as_str()) {
                    return Err(format!(
                        "status is one of {}, not {s:?}",
                        STATUSES.join(", ")
                    ));
                }
                out.status = Some(s);
            } else if let Some(d) = word.strip_prefix("due:") {
                out.due = Some(match d {
                    "none" => DueFilter::None,
                    "any" => DueFilter::Any,
                    d => match (d.strip_prefix("before:"), d.strip_prefix("after:")) {
                        (Some(b), _) => DueFilter::Before(day(b)?),
                        (_, Some(a)) => DueFilter::After(day(a)?),
                        _ => DueFilter::On(day(d)?),
                    },
                });
            } else if let Some(p) = word.strip_prefix("path:") {
                out.path = Some(p.to_lowercase());
            } else {
                out.words.push(word.to_lowercase());
            }
        }
        Ok(out)
    }

    /// Whether `task`, in `note`, passes every filter.
    pub fn matches(&self, note: &Note, task: &Task) -> bool {
        let status_ok = match self.status.as_deref().unwrap_or("open") {
            "open" => !task.status.is_closed(),
            "all" => true,
            s => task.status.as_str() == s,
        };
        let due_ok = match (&self.due, task.due.as_deref()) {
            (None, _) => true,
            (Some(DueFilter::None), d) => d.is_none(),
            (Some(DueFilter::Any), d) => d.is_some(),
            (Some(DueFilter::On(x)), Some(d)) => d == x,
            (Some(DueFilter::Before(x)), Some(d)) => d < x.as_str(),
            (Some(DueFilter::After(x)), Some(d)) => d > x.as_str(),
            (Some(_), None) => false,
        };
        let path_ok = self
            .path
            .as_ref()
            .is_none_or(|p| note.path.to_lowercase().starts_with(p.as_str()));
        let text = task.text.to_lowercase();
        status_ok && due_ok && path_ok && self.words.iter().all(|w| text.contains(w.as_str()))
    }
}

/// Every task of `notes` that `query` keeps, soonest due first (no due date
/// last), then by note and line.
pub fn find<'a>(notes: &'a [Note], query: &TaskQuery) -> Vec<(&'a Note, &'a Task)> {
    let mut out: Vec<_> = notes
        .iter()
        .flat_map(|n| n.tasks.iter().map(move |t| (n, t)))
        .filter(|(n, t)| query.matches(n, t))
        .collect();
    out.sort_by(|a, b| {
        (a.1.due.is_none(), &a.1.due, &a.0.path, a.1.line).cmp(&(
            b.1.due.is_none(),
            &b.1.due,
            &b.0.path,
            b.1.line,
        ))
    });
    out
}

/// The patch that marks `task` (of the note whose current text is `text`)
/// done: `[ ]` becomes `[x]` and, with `done_date`, `✅ <today>` is added
/// before any block id. `None` when the line no longer holds that task.
pub fn done_patch(
    path: &str,
    text: &str,
    task: &Task,
    today: &str,
    done_date: bool,
) -> Option<Patch> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let raw = lines.get(task.line - 1)?;
    let body = raw.trim_end_matches(['\n', '\r']);
    let ending = &raw[body.len()..];
    let cap = TASK.captures(body)?;
    let mark = cap.get(1)?;
    if cap.get(2).map_or("", |m| m.as_str()) != task.text {
        return None;
    }
    let mut new = format!("{}x{}", &body[..mark.start()], &body[mark.end()..]);
    if done_date && !task.text.contains('✅') {
        let stamp = format!("✅ {today}");
        new = match BLOCK_ID.find(&new) {
            Some(b) => format!(
                "{} {stamp}{}",
                new[..b.start()].trim_end(),
                &new[b.start()..]
            ),
            None => format!("{} {stamp}", new.trim_end()),
        };
    }
    new.push_str(ending);
    lines[task.line - 1] = &new;
    let new_text: String = lines.concat();
    Some(Patch::new(path, text, new_text))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const NOTE: &str = "---\ntitle: Plan\nlist:\n  - [ ] not a task\n---\n# Plan\n\n- [ ] Call Sam 📅 2026-12-10\n- [x] Book flights ✅ 2026-12-01\n  * [/] Pack ⏳ 2026-12-09 🛫 2026-12-08 ^pack-1\n1. [-] Old idea\n> - [?] Quoted [due:: 2026-12-11]\n- [ ]\n- [ ]no space\n\n```\n- [ ] in code\n```\n~~~md\n- [ ] in tildes\n~~~\n- [ ] Due field due:: 2026-12-12 and (start:: 2026-12-01)\n";

    #[test]
    fn parse_table() {
        let tasks = parse_tasks(NOTE);
        let got: Vec<_> = tasks
            .iter()
            .map(|t| {
                (
                    t.line,
                    t.mark.as_str(),
                    t.status.as_str(),
                    t.due.as_deref(),
                    t.scheduled.as_deref(),
                    t.start.as_deref(),
                    t.done.as_deref(),
                    t.block.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (8, " ", "todo", Some("2026-12-10"), None, None, None, None),
                (9, "x", "done", None, None, None, Some("2026-12-01"), None),
                (
                    10,
                    "/",
                    "in_progress",
                    None,
                    Some("2026-12-09"),
                    Some("2026-12-08"),
                    None,
                    Some("pack-1")
                ),
                (11, "-", "cancelled", None, None, None, None, None),
                (12, "?", "other", Some("2026-12-11"), None, None, None, None),
                (13, " ", "todo", None, None, None, None, None),
                (
                    22,
                    " ",
                    "todo",
                    Some("2026-12-12"),
                    None,
                    Some("2026-12-01"),
                    None,
                    None
                ),
            ]
        );
        assert_eq!(tasks[0].text, "Call Sam 📅 2026-12-10");
        let note = crate::parse_note(Path::new("Plan.md"), NOTE);
        assert_eq!(note.tasks, tasks);
    }

    #[test]
    fn queries() {
        let note = crate::parse_note(Path::new("Projects/Plan.md"), NOTE);
        let notes = [note];
        let titles = |q: &str| -> Vec<usize> {
            let q = TaskQuery::parse(q, "2026-12-09").unwrap();
            find(&notes, &q).iter().map(|(_, t)| t.line).collect()
        };
        assert_eq!(titles(""), [8, 12, 22, 10, 13]);
        assert_eq!(titles("status:done"), [9]);
        assert_eq!(titles("status:all due:any"), [8, 12, 22]);
        assert_eq!(titles("due:before:2026-12-11"), [8]);
        assert_eq!(titles("due:after:today"), [8, 12, 22]);
        assert_eq!(titles("due:tomorrow"), [8]);
        assert_eq!(titles("due:none status:in-progress"), [10]);
        assert_eq!(titles("CALL sam"), [8]);
        assert_eq!(titles("path:projects/ call"), [8]);
        assert_eq!(titles("path:inbox"), Vec::<usize>::new());
        assert!(TaskQuery::parse("status:maybe", "2026-12-09").is_err());
        assert!(TaskQuery::parse("due:soon", "2026-12-09").is_err());
    }

    #[test]
    fn done_patches() {
        let tasks = parse_tasks(NOTE);
        let p = done_patch("Plan.md", NOTE, &tasks[0], "2026-12-09", true).unwrap();
        assert!(
            p.new_text
                .contains("\n- [x] Call Sam 📅 2026-12-10 ✅ 2026-12-09\n")
        );
        assert_eq!(p.counts(), (1, 1));
        let p = done_patch("Plan.md", NOTE, &tasks[2], "2026-12-09", true).unwrap();
        assert!(
            p.new_text
                .contains("\n  * [x] Pack ⏳ 2026-12-09 🛫 2026-12-08 ✅ 2026-12-09 ^pack-1\n")
        );
        let p = done_patch("Plan.md", NOTE, &tasks[3], "2026-12-09", false).unwrap();
        assert!(p.new_text.contains("\n1. [x] Old idea\n"));
        // CRLF stays CRLF.
        let crlf = "- [ ] a\r\n- [ ] b\r\n";
        let t = parse_tasks(crlf);
        let p = done_patch("a.md", crlf, &t[1], "2026-12-09", false).unwrap();
        assert_eq!(p.new_text, "- [ ] a\r\n- [x] b\r\n");
        // The line changed since the scan: no patch.
        let moved = NOTE.replace("Call Sam", "Call Kim");
        assert!(done_patch("Plan.md", &moved, &tasks[0], "2026-12-09", true).is_none());
    }
}
