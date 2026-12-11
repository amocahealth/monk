//! A Logseq graph folder: `pages/`, `journals/`, `assets/`, `logseq/`.
//!
//! Pages keep their outline. Page properties (`key:: value` lines at the
//! top) become frontmatter, `alias::` and `tags::` included; a block's
//! `id::` becomes a `^id` anchor, so `((uuid))` references become
//! `[[Page#^uuid]]`; `TODO`/`DONE` markers become `- [ ]`/`- [x]` tasks
//! with `SCHEDULED`/`DEADLINE` as `⏳`/`📅` dates; namespaced pages
//! (`a___b.md`) go to folders; journals become the vault's daily notes,
//! and links to journal pages follow them.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use chrono::{Datelike, NaiveDate};
use regex::{Captures, Regex};
use serde_json::Value;

use super::{
    Converted, ImportError, Out, OutKind, percent_decode, read, read_text, rewrite_links, under,
    unique, walk, with_props,
};
use crate::Vault;
use crate::periodic::{Period, Periodic};

static PROP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z0-9_-]+):: ?(.*)$").expect("valid regex"));
static BLOCK_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*id:: ([0-9a-fA-F-]{36})\s*$").expect("valid regex"));
static DATED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(SCHEDULED|DEADLINE): <(\d{4}-\d{2}-\d{2})[^>]*>\s*$").expect("valid regex")
});
static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\s*)- (TODO|DOING|NOW|LATER|WAITING|DONE|CANCELED|CANCELLED) ")
        .expect("valid regex")
});
static EMBED_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{embed \(\(([0-9a-fA-F-]{36})\)\)\}\}").expect("valid regex"));
static EMBED_PAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{embed \[\[([^\]]+)\]\]\}\}").expect("valid regex"));
static BLOCK_REF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(\(([0-9a-fA-F-]{36})\)\)").expect("valid regex"));
static TAG_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#\[\[([^\]]+)\]\]").expect("valid regex"));
static PAGE_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\]|#]+)\]\]").expect("valid regex"));
static TITLE_FORMAT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#":journal/page-title-format\s+"([^"]+)""#).expect("valid regex"));
static JOURNAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^journals/(\d{4})_(\d{2})_(\d{2})\.md$").expect("valid regex"));

/// Logseq's default journal title format.
const DEFAULT_TITLE_FORMAT: &str = "MMM do, yyyy";

struct Page {
    src: String,
    dest: String,
    props: Vec<(String, Value)>,
    lines: Vec<String>,
}

pub(crate) fn convert(vault: &Vault, src: &Path, into: &str) -> Result<Converted, ImportError> {
    let files = walk(src)?;
    let mut done = Converted::default();
    if !files
        .iter()
        .any(|f| f.starts_with("pages/") || f.starts_with("journals/"))
    {
        return Err(ImportError::Invalid(format!(
            "{} has no pages/ or journals/ folder; is it a Logseq graph?",
            src.display()
        )));
    }
    let config = crate::import::read_text(src, "logseq/config.edn").unwrap_or_default();
    let title_format = TITLE_FORMAT
        .captures(&config)
        .map_or(DEFAULT_TITLE_FORMAT.to_owned(), |c| c[1].to_owned());
    let vault_config = monk_core::Config::load(vault.root()).unwrap_or_default();
    let periodic = Periodic::load(vault.root(), &vault_config);

    let mut taken = HashSet::new();
    let mut moved: HashMap<String, String> = HashMap::new();
    // Journal titles (lower-cased) → the daily note's id.
    let mut journals: HashMap<String, String> = HashMap::new();
    let mut pages: Vec<Page> = Vec::new();
    for f in &files {
        if f.starts_with("logseq/") {
            continue;
        }
        let lower = f.to_ascii_lowercase();
        if lower.ends_with(".org") {
            done.skipped
                .push((f.clone(), "org-mode pages are not converted".into()));
            continue;
        }
        if !lower.ends_with(".md") || !(f.starts_with("pages/") || f.starts_with("journals/")) {
            let dest = unique(under(into, f), &mut taken);
            moved.insert(f.clone(), dest);
            continue;
        }
        let text = read_text(src, f)?;
        let (props, title, lines) = page_properties(&text);
        let dest = if let Some(c) = JOURNAL.captures(f) {
            let day = NaiveDate::from_ymd_opt(
                c[1].parse().unwrap_or(0),
                c[2].parse().unwrap_or(0),
                c[3].parse().unwrap_or(0),
            );
            let Some(day) = day else {
                done.skipped.push((f.clone(), "not a date".into()));
                continue;
            };
            let (path, _) = periodic.note_for(Period::Day, day);
            journals.insert(
                format_date(day, &title_format).to_lowercase(),
                path.trim_end_matches(".md").to_owned(),
            );
            path
        } else {
            let stem = f["pages/".len()..f.len() - 3].to_owned();
            let name = title.unwrap_or_else(|| percent_decode(&stem.replace("___", "/")));
            let name: Vec<String> = name.split('/').map(crate::file_stem_for).collect();
            under(into, &format!("{}.md", name.join("/")))
        };
        let dest = unique(dest, &mut taken);
        moved.insert(f.clone(), dest.clone());
        pages.push(Page {
            src: f.clone(),
            dest,
            props,
            lines,
        });
    }

    // Block ids, to where their pages go.
    let mut blocks: HashMap<String, String> = HashMap::new();
    for p in &pages {
        for l in &p.lines {
            if let Some(c) = BLOCK_ID.captures(l) {
                blocks.insert(
                    c[1].to_lowercase(),
                    p.dest.trim_end_matches(".md").to_owned(),
                );
            }
        }
    }

    for p in &pages {
        let body = convert_lines(&p.lines, &blocks, &journals);
        let body = rewrite_links(&body, &p.src, &moved);
        done.out.push(Out {
            path: p.dest.clone(),
            content: with_props(&body, &p.props).into_bytes(),
            kind: OutKind::Note,
        });
    }
    for (from, to) in &moved {
        if pages.iter().any(|p| &p.src == from) {
            continue;
        }
        done.out.push(Out {
            path: to.clone(),
            content: read(src, from)?,
            kind: OutKind::File,
        });
    }
    done.out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(done)
}

/// Page properties from the top lines, the `title::` if any, and the rest.
fn page_properties(text: &str) -> (Vec<(String, Value)>, Option<String>, Vec<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut props = Vec::new();
    let mut title = None;
    let mut i = 0;
    while let Some(c) = lines.get(i).and_then(|l| PROP.captures(l)) {
        let (key, raw) = (c[1].to_lowercase(), c[2].trim().to_owned());
        i += 1;
        let names = || -> Value {
            Value::Array(
                raw.split(',')
                    .map(|s| {
                        s.trim()
                            .trim_start_matches('#')
                            .trim_start_matches("[[")
                            .trim_end_matches("]]")
                            .trim()
                    })
                    .filter(|s| !s.is_empty())
                    .map(|s| Value::String(s.to_owned()))
                    .collect(),
            )
        };
        match key.as_str() {
            "title" => title = Some(raw),
            "collapsed" | "filters" => {}
            "alias" => props.push(("aliases".into(), names())),
            "tags" => {
                let Value::Array(tags) = names() else {
                    unreachable!()
                };
                let tags = tags
                    .into_iter()
                    .filter_map(|t| t.as_str().map(|s| Value::String(s.replace(' ', "-"))))
                    .collect();
                props.push(("tags".into(), Value::Array(tags)));
            }
            _ => props.push((c[1].to_owned(), Value::String(raw))),
        }
    }
    let rest = lines[i..]
        .iter()
        .skip_while(|l| l.trim().is_empty())
        .map(|l| (*l).to_owned())
        .collect();
    (props, title, rest)
}

fn convert_lines(
    lines: &[String],
    blocks: &HashMap<String, String>,
    journals: &HashMap<String, String>,
) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        if line.trim() == "collapsed:: true" {
            continue;
        }
        if let Some(c) = BLOCK_ID.captures(line) {
            if let Some(last) = out.last_mut() {
                last.push_str(&format!(" ^{}", c[1].to_lowercase()));
            }
            continue;
        }
        if let Some(c) = DATED.captures(line) {
            if let Some(last) = out.last_mut() {
                let mark = if &c[1] == "SCHEDULED" { "⏳" } else { "📅" };
                last.push_str(&format!(" {mark} {}", &c[2]));
            }
            continue;
        }
        let line = MARKER.replace(line, |c: &Captures<'_>| {
            let mark = match &c[2] {
                "DONE" => "x",
                "DOING" | "NOW" => "/",
                "CANCELED" | "CANCELLED" => "-",
                _ => " ",
            };
            format!("{}- [{mark}] ", &c[1])
        });
        let block = |id: &str| {
            blocks
                .get(&id.to_lowercase())
                .map(|page| format!("{page}#^{}", id.to_lowercase()))
        };
        let line = EMBED_BLOCK.replace_all(&line, |c: &Captures<'_>| match block(&c[1]) {
            Some(t) => format!("![[{t}]]"),
            None => c[0].to_owned(),
        });
        let line = EMBED_PAGE.replace_all(&line, |c: &Captures<'_>| format!("![[{}]]", &c[1]));
        let line = BLOCK_REF.replace_all(&line, |c: &Captures<'_>| match block(&c[1]) {
            Some(t) => format!("[[{t}]]"),
            None => c[0].to_owned(),
        });
        let line = TAG_LINK.replace_all(&line, |c: &Captures<'_>| {
            format!("#{}", c[1].trim().replace(' ', "-"))
        });
        let line = PAGE_LINK.replace_all(&line, |c: &Captures<'_>| {
            match journals.get(&c[1].trim().to_lowercase()) {
                Some(id) => format!("[[{id}|{}]]", &c[1]),
                None => c[0].to_owned(),
            }
        });
        out.push(line.into_owned());
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// `day` in a date-fns format as Logseq uses for journal titles.
fn format_date(day: NaiveDate, fmt: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let ordinal = |d: u32| {
        let suffix = match (d % 10, d % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        format!("{d}{suffix}")
    };
    let month = MONTHS[day.month0() as usize];
    let weekday = DAYS[day.weekday().num_days_from_monday() as usize];
    let tokens: [(&str, String); 11] = [
        ("yyyy", format!("{:04}", day.year())),
        ("MMMM", month.to_owned()),
        ("EEEE", weekday.to_owned()),
        ("MMM", month[..3].to_owned()),
        ("EEE", weekday[..3].to_owned()),
        ("yy", format!("{:02}", day.year() % 100)),
        ("MM", format!("{:02}", day.month())),
        ("dd", format!("{:02}", day.day())),
        ("do", ordinal(day.day())),
        ("M", day.month().to_string()),
        ("d", day.day().to_string()),
    ];
    let mut out = String::new();
    let mut rest = fmt;
    'outer: while !rest.is_empty() {
        if let Some(q) = rest.strip_prefix('\'') {
            let end = q.find('\'').unwrap_or(q.len());
            out.push_str(&q[..end]);
            rest = q.get(end + 1..).unwrap_or("");
            continue;
        }
        for (t, v) in &tokens {
            if let Some(r) = rest.strip_prefix(t) {
                out.push_str(v);
                rest = r;
                continue 'outer;
            }
        }
        let c = rest.chars().next().expect("not empty");
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn journal_titles() {
        let d = NaiveDate::from_ymd_opt(2024, 1, 2).unwrap();
        assert_eq!(format_date(d, DEFAULT_TITLE_FORMAT), "Jan 2nd, 2024");
        assert_eq!(format_date(d, "yyyy-MM-dd"), "2024-01-02");
        assert_eq!(
            format_date(d, "EEEE, MMMM d 'of' yyyy"),
            "Tuesday, January 2 of 2024"
        );
        assert_eq!(
            format_date(NaiveDate::from_ymd_opt(2024, 1, 12).unwrap(), "do"),
            "12th"
        );
    }

    #[test]
    fn logseq_graph_becomes_notes() {
        let dir = tempfile::tempdir().unwrap();
        let (src, vault_root) = (dir.path().join("graph"), dir.path().join("vault"));
        fs::create_dir_all(vault_root.join(".monk")).unwrap();
        let files = [
            (
                "logseq/config.edn",
                "{:journal/page-title-format \"MMM do, yyyy\"}",
            ),
            (
                "pages/Dune.md",
                "alias:: Arrakis, [[Desert Planet]]\ntags:: book, [[sci fi]]\nrating:: 5\n\n- A classic.\n  id:: 6650a1b2-0000-4000-8000-000000000001\n- TODO reread\n  SCHEDULED: <2024-02-01 Thu>\n- DONE buy it\n- See ![map](../assets/map.png)\ncollapsed:: true\n",
            ),
            (
                "pages/books___Hyperion.md",
                "- Read on [[Jan 2nd, 2024]] #[[space opera]]\n- Quote: ((6650a1b2-0000-4000-8000-000000000001))\n- {{embed ((6650a1b2-0000-4000-8000-000000000001))}}\n- {{embed [[Dune]]}}\n",
            ),
            ("pages/Notes.org", "* org"),
            ("journals/2024_01_02.md", "- Started [[books/Hyperion]]\n"),
            ("assets/map.png", "PNG"),
        ];
        for (p, t) in files {
            let path = src.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, t).unwrap();
        }
        let vault = Vault::open(&vault_root).unwrap();
        let done = convert(&vault, &src, "Logseq").unwrap();
        let get = |p: &str| {
            let o = done.out.iter().find(|o| o.path == p).unwrap_or_else(|| {
                panic!(
                    "no {p}: {:?}",
                    done.out.iter().map(|o| &o.path).collect::<Vec<_>>()
                )
            });
            String::from_utf8(o.content.clone()).unwrap()
        };
        assert_eq!(
            get("Logseq/Dune.md"),
            "---\naliases:\n  - Arrakis\n  - Desert Planet\ntags:\n  - book\n  - sci-fi\nrating: \"5\"\n---\n- A classic. ^6650a1b2-0000-4000-8000-000000000001\n- [ ] reread ⏳ 2024-02-01\n- [x] buy it\n- See ![[Logseq/assets/map.png]]\n"
        );
        assert_eq!(
            get("Logseq/books/Hyperion.md"),
            "- Read on [[Daily/2024-01-02|Jan 2nd, 2024]] #space-opera\n- Quote: [[Logseq/Dune#^6650a1b2-0000-4000-8000-000000000001]]\n- ![[Logseq/Dune#^6650a1b2-0000-4000-8000-000000000001]]\n- ![[Dune]]\n"
        );
        assert_eq!(get("Daily/2024-01-02.md"), "- Started [[books/Hyperion]]\n");
        assert_eq!(get("Logseq/assets/map.png"), "PNG");
        assert_eq!(
            done.skipped,
            [(
                "pages/Notes.org".to_owned(),
                "org-mode pages are not converted".to_owned()
            )]
        );
    }
}
