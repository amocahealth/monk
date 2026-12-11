//! Search across files (Ctrl+Shift+F in a project), and replace across
//! files as a reviewed change: every file's diff is shown first, then each
//! is written hash-checked with its old version in the history.
//!
//! The files searched are the ones the file tree lists: `.gitignore` is
//! respected. Files over [`monk_vault::MAX_TEXT_BYTES`], binary files and
//! files that are not UTF-8 are skipped.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use monk_vault::diff::{Hunk, line_diff};
use regex::{NoExpand, Regex};
use serde::Serialize;

use crate::{App, AppError};

/// At most this many matching lines are reported in all.
pub const MAX_HITS: usize = 5_000;

/// At most this many matching lines are reported per file.
pub const MAX_HITS_PER_FILE: usize = 500;

/// Longer lines are cut to this many bytes around their first match.
const MAX_LINE: usize = 240;

/// One matching line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineHit {
    /// 1-based line number.
    pub line: usize,
    /// 1-based column (in characters) of the first match in the line.
    pub column: usize,
    /// The line, or a window of it around the matches.
    pub text: String,
    /// The matches in `text`, as byte ranges.
    pub ranges: Vec<(usize, usize)>,
}

/// A file with matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileHits {
    /// Folder-relative, `/`-separated.
    pub path: String,
    /// Its matching lines, in order.
    pub lines: Vec<LineHit>,
}

/// How a search ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Files read.
    pub files: usize,
    /// Matching lines reported.
    pub hits: usize,
    /// It stopped early: [`MAX_HITS`] was reached, or it was cancelled.
    pub stopped: bool,
}

/// Search every listed file under `root` for `re`, on several threads.
/// `on_file` gets each file with matches as soon as it is read (in no
/// particular order). Setting `stop` ends the search early.
pub fn search(
    root: &Path,
    re: &Regex,
    stop: &AtomicBool,
    on_file: &(dyn Fn(FileHits) + Sync),
) -> Summary {
    let files = AtomicUsize::new(0);
    let hits = AtomicUsize::new(0);
    monk_vault::project::each_file(root, &|rel, full| {
        if stop.load(Ordering::Relaxed) || hits.load(Ordering::Relaxed) >= MAX_HITS {
            return false;
        }
        let Some(text) = read_text(full) else {
            return true;
        };
        files.fetch_add(1, Ordering::Relaxed);
        let lines = search_text(&text, re);
        if !lines.is_empty() {
            let before = hits.fetch_add(lines.len(), Ordering::Relaxed);
            let room = MAX_HITS.saturating_sub(before);
            let mut lines = lines;
            lines.truncate(room);
            if !lines.is_empty() {
                on_file(FileHits {
                    path: rel.to_owned(),
                    lines,
                });
            }
        }
        true
    });
    let hits = hits.load(Ordering::Relaxed).min(MAX_HITS);
    Summary {
        files: files.load(Ordering::Relaxed),
        hits,
        stopped: stop.load(Ordering::Relaxed) || hits >= MAX_HITS,
    }
}

/// A file's text, if it is a text file small enough to search.
fn read_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > monk_vault::MAX_TEXT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The lines of `text` that `re` matches, at most [`MAX_HITS_PER_FILE`].
pub fn search_text(text: &str, re: &Regex) -> Vec<LineHit> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let ranges: Vec<(usize, usize)> = re
            .find_iter(line)
            .filter(|m| !m.is_empty())
            .map(|m| (m.start(), m.end()))
            .collect();
        if ranges.is_empty() {
            continue;
        }
        out.push(cut(line, i + 1, ranges));
        if out.len() >= MAX_HITS_PER_FILE {
            break;
        }
    }
    out
}

/// A window of a long line around its first match, the ranges moved to
/// match.
fn cut(line: &str, number: usize, ranges: Vec<(usize, usize)>) -> LineHit {
    let column = line[..ranges[0].0].chars().count() + 1;
    let trimmed = line.trim_end();
    if trimmed.len() <= MAX_LINE {
        let ranges = ranges
            .into_iter()
            .map(|(a, b)| (a.min(trimmed.len()), b.min(trimmed.len())))
            .filter(|(a, b)| a < b)
            .collect();
        return LineHit {
            line: number,
            column,
            text: trimmed.to_owned(),
            ranges,
        };
    }
    let first = ranges[0].0;
    let mut from = first.saturating_sub(MAX_LINE / 4);
    while !trimmed.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (from + MAX_LINE).min(trimmed.len());
    while !trimmed.is_char_boundary(to) {
        to -= 1;
    }
    let lead = if from > 0 { "…" } else { "" };
    let text = format!("{lead}{}", &trimmed[from..to]);
    let shift = lead.len();
    let ranges = ranges
        .into_iter()
        .filter(|&(a, b)| a >= from && b <= to)
        .map(|(a, b)| (a - from + shift, b - from + shift))
        .collect();
    LineHit {
        line: number,
        column,
        text,
        ranges,
    }
}

/// One file's part of a replace across files, for review.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileChange {
    /// Folder-relative path.
    pub path: String,
    /// Hash of the text the change was planned on; the write checks it.
    pub base_hash: String,
    /// The text after the replace.
    pub text: String,
    /// How many matches were replaced.
    pub count: usize,
    /// The change, line by line, for review.
    pub hunks: Vec<Hunk>,
}

/// What [`App::replace_in_files`] did with each file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Replaced {
    /// Files written.
    pub written: Vec<String>,
    /// Files left alone, with why (changed since the review, say).
    pub skipped: Vec<(String, String)>,
}

impl App {
    /// Plan replacing every match of `re` in `paths` with `with`: one
    /// change per file that would change, nothing written. With
    /// `expand`, `$1` and `${name}` in `with` are the pattern's groups.
    pub fn plan_replace(
        &self,
        paths: &[String],
        re: &Regex,
        with: &str,
        expand: bool,
    ) -> Result<Vec<FileChange>, AppError> {
        let mut out = Vec::new();
        for path in paths {
            let (text, hash) = self.vault.read_text(path)?;
            let count = re.find_iter(&text).filter(|m| !m.is_empty()).count();
            if count == 0 {
                continue;
            }
            let new = if expand {
                re.replace_all(&text, with)
            } else {
                re.replace_all(&text, NoExpand(with))
            };
            if new == text {
                continue;
            }
            out.push(FileChange {
                path: path.clone(),
                base_hash: hash,
                hunks: line_diff(&text, &new),
                text: new.into_owned(),
                count,
            });
        }
        Ok(out)
    }

    /// Write the reviewed `changes`. Each file is written only if it still
    /// has the text the change was planned on, with the version it
    /// replaces saved to the history first.
    pub fn replace_in_files(&self, changes: &[FileChange]) -> Replaced {
        let mut done = Replaced {
            written: Vec::new(),
            skipped: Vec::new(),
        };
        for c in changes {
            match self.vault.replace(&c.path, &c.base_hash, &c.text) {
                Ok(monk_vault::Applied::Written) => done.written.push(c.path.clone()),
                Ok(monk_vault::Applied::Skipped(why)) => done.skipped.push((c.path.clone(), why)),
                Err(e) => done.skipped.push((c.path.clone(), e.to_string())),
            }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;

    fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        for (p, text) in files {
            let path = dir.path().join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let data = tempfile::tempdir().unwrap();
        let app = App::open_project_in(dir.path(), data.path()).unwrap();
        (dir, data, app)
    }

    fn collect(root: &Path, re: &Regex) -> (Vec<FileHits>, Summary) {
        let found = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let sum = search(root, re, &stop, &|f| found.lock().unwrap().push(f));
        let mut found = found.into_inner().unwrap();
        found.sort_by(|a, b| a.path.cmp(&b.path));
        (found, sum)
    }

    #[test]
    fn search_finds_lines_in_listed_text_files_only() {
        let (dir, _data, _app) = project(&[
            (".gitignore", "target/\n"),
            ("src/main.rs", "fn main() {\n    let total = 1;\n}\n"),
            ("src/lib.rs", "// total of totals\n"),
            ("target/out.rs", "let total = 2;\n"),
            ("blob.bin", "total\0\0"),
        ]);
        let re = Regex::new("total").unwrap();
        let (found, sum) = collect(dir.path(), &re);
        let paths: Vec<&str> = found.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["src/lib.rs", "src/main.rs"]);
        assert_eq!(found[0].lines[0].ranges, [(3, 8), (12, 17)]);
        assert_eq!((found[1].lines[0].line, found[1].lines[0].column), (2, 9));
        assert_eq!(found[1].lines[0].text, "    let total = 1;");
        assert_eq!(sum.hits, 2);
        assert!(!sum.stopped);
    }

    #[test]
    fn a_long_line_is_cut_around_its_match() {
        let line = format!("{}needle{}", "a".repeat(400), "b".repeat(400));
        let re = Regex::new("needle").unwrap();
        let hit = &search_text(&line, &re)[0];
        assert!(hit.text.len() <= MAX_LINE + "…".len());
        let (a, b) = hit.ranges[0];
        assert_eq!(&hit.text[a..b], "needle");
    }

    #[test]
    fn hits_stop_at_the_cap() {
        let text = "x\n".repeat(MAX_HITS_PER_FILE + 10);
        let re = Regex::new("x").unwrap();
        assert_eq!(search_text(&text, &re).len(), MAX_HITS_PER_FILE);
    }

    #[test]
    fn replace_across_files_is_planned_then_written_hash_checked() {
        let (dir, _data, app) = project(&[
            ("a.rs", "let old_name = 1;\nold_name + 1\n"),
            ("b.rs", "nothing here\n"),
            ("c.rs", "fn old_name() {}\n"),
        ]);
        let paths = ["a.rs", "b.rs", "c.rs"].map(String::from);
        let re = Regex::new(r"old_(\w+)").unwrap();
        let plan = app.plan_replace(&paths, &re, "new_$1", true).unwrap();
        assert_eq!(plan.len(), 2, "b.rs has no match");
        assert_eq!(plan[0].count, 2);
        assert_eq!(plan[0].text, "let new_name = 1;\nnew_name + 1\n");
        assert!(!plan[0].hunks.is_empty());
        // Nothing is written by planning.
        assert_eq!(
            fs::read_to_string(dir.path().join("a.rs")).unwrap(),
            "let old_name = 1;\nold_name + 1\n"
        );
        // c.rs changes after the review: it is skipped, not overwritten.
        fs::write(dir.path().join("c.rs"), "fn old_name() { 1 }\n").unwrap();
        let done = app.replace_in_files(&plan);
        assert_eq!(done.written, ["a.rs"]);
        assert_eq!(done.skipped.len(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("c.rs")).unwrap(),
            "fn old_name() { 1 }\n"
        );
        // The replaced version is in the history, outside the folder.
        let snaps = app.vault.history().of("a.rs").unwrap();
        assert_eq!(snaps[0].reason, "replace");

        // Plain text: `$1` is written as is.
        let re = Regex::new(&regex::escape("new_name")).unwrap();
        let plan = app
            .plan_replace(&["a.rs".into()], &re, "$1", false)
            .unwrap();
        assert_eq!(plan[0].text, "let $1 = 1;\n$1 + 1\n");
    }
}
