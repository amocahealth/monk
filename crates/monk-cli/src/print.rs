//! Printing results: base tables, index outcomes, patches and diffs.

use crate::cli::BaseFormat;
use anyhow::Result;
use monk_graph::IndexOutcome;
use monk_vault::Patch;

pub(crate) fn print_base(r: &monk_vault::base::BaseResult, format: BaseFormat) -> Result<()> {
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
    let cell = |v: &serde_json::Value| match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a
            .iter()
            .map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_owned))
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    };
    // A summaries line under the columns: `Average: 4` where a column has
    // one, empty elsewhere.
    let summary_cells = |sums: &[monk_vault::base::Summary]| -> Option<Vec<String>> {
        if sums.is_empty() {
            return None;
        }
        Some(
            r.columns
                .iter()
                .map(|c| {
                    sums.iter()
                        .filter(|s| s.key == c.key)
                        .map(|s| format!("{}: {}", s.name, cell(&s.value)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .collect(),
        )
    };
    let shown = |key: &str| r.columns.iter().any(|c| c.key == key);
    match format {
        BaseFormat::Svg => match &r.chart {
            Some(data) => print!("{}", monk_app::charts::draw(data, Some(false)).svg),
            None => anyhow::bail!("-f svg is for chart views (`type: chart`)"),
        },
        BaseFormat::Json => println!("{}", serde_json::to_string_pretty(r)?),
        BaseFormat::Csv => {
            let esc = |s: String| {
                if s.contains([',', '"', '\n']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s
                }
            };
            let head: Vec<_> = r.columns.iter().map(|c| esc(c.label.clone())).collect();
            println!("{}", head.join(","));
            for row in &r.rows {
                let cells: Vec<_> = r
                    .columns
                    .iter()
                    .map(|c| esc(cell(&row.values[&c.key])))
                    .collect();
                println!("{}", cells.join(","));
            }
            if let Some(sums) = summary_cells(&r.summaries) {
                let cells: Vec<_> = sums.into_iter().map(esc).collect();
                println!("{}", cells.join(","));
            }
        }
        BaseFormat::Table => {
            let view = &r.views[r.view];
            println!(
                "{} ({}): {} of {} notes",
                view.name,
                view.kind,
                r.rows.len(),
                r.total
            );
            // Lines of the grid: a row of cells, or a group heading.
            enum Line {
                Cells(Vec<String>),
                Rule,
                Heading(String),
            }
            let row_cells = |i: usize| -> Vec<String> {
                r.columns
                    .iter()
                    .map(|c| cell(&r.rows[i].values[&c.key]).chars().take(40).collect())
                    .collect()
            };
            let mut lines = vec![
                Line::Cells(r.columns.iter().map(|c| c.label.clone()).collect()),
                Line::Rule,
            ];
            if r.groups.is_empty() {
                lines.extend((0..r.rows.len()).map(|i| Line::Cells(row_cells(i))));
            } else {
                for g in &r.groups {
                    lines.push(Line::Heading(format!("{} ({})", g.label, g.rows.len())));
                    lines.extend(summary_cells(&g.summaries).map(Line::Cells));
                    lines.extend(g.rows.iter().map(|&i| Line::Cells(row_cells(i))));
                }
            }
            if let Some(sums) = summary_cells(&r.summaries) {
                lines.push(Line::Rule);
                lines.push(Line::Cells(sums));
            }
            let widths: Vec<usize> = (0..r.columns.len())
                .map(|i| {
                    lines
                        .iter()
                        .filter_map(|l| match l {
                            Line::Cells(c) => Some(c[i].chars().count()),
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            for line in &lines {
                match line {
                    Line::Cells(cells) => {
                        let cells: Vec<String> = cells
                            .iter()
                            .zip(&widths)
                            .map(|(c, w)| format!("{c:<w$}"))
                            .collect();
                        println!("{}", cells.join("  ").trim_end());
                    }
                    Line::Rule => {
                        let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
                        println!("{}", rule.join("  "));
                    }
                    Line::Heading(h) => println!("# {h}"),
                }
            }
            for s in r.summaries.iter().filter(|s| !shown(&s.key)) {
                println!("{} {}: {}", s.key, s.name, cell(&s.value));
            }
            if view.date.is_some() {
                println!();
                for d in &r.days {
                    let titles: Vec<&str> =
                        d.rows.iter().map(|&i| r.rows[i].title.as_str()).collect();
                    println!("{}  {}", d.date, titles.join(", "));
                }
                if !r.undated.is_empty() {
                    let titles: Vec<&str> = r
                        .undated
                        .iter()
                        .map(|&i| r.rows[i].title.as_str())
                        .collect();
                    println!("no date     {}", titles.join(", "));
                }
            }
        }
    }
    Ok(())
}

/// A file-name-safe version of a note id: `Projects/My Note` -> `projects-my-note`.
/// A chart's numbers, SVG or JSON (`monk chart`), to `out` or stdout.
pub(crate) fn print_chart(
    out: &monk_app::charts::ChartOut,
    format: crate::cli::ChartFormat,
    to: Option<&std::path::Path>,
) -> Result<()> {
    use crate::cli::ChartFormat;
    for w in &out.warnings {
        eprintln!("warning: {w}");
    }
    let text = match format {
        ChartFormat::Svg => out.svg.clone(),
        ChartFormat::Json => serde_json::to_string_pretty(&out.data)? + "\n",
        ChartFormat::Table => {
            let (head, rows) = &out.table;
            let widths: Vec<usize> = (0..head.len())
                .map(|i| {
                    std::iter::once(&head[i])
                        .chain(rows.iter().map(|r| &r[i]))
                        .map(|c| c.chars().count())
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            let line = |cells: &[String]| -> String {
                cells
                    .iter()
                    .zip(&widths)
                    .map(|(c, w)| format!("{c:<w$}"))
                    .collect::<Vec<_>>()
                    .join("  ")
                    .trim_end()
                    .to_owned()
            };
            let mut t = String::new();
            if let Some(title) = &out.data.title {
                t.push_str(title);
                t.push('\n');
            }
            t.push_str(&line(head));
            t.push('\n');
            t.push_str(
                &widths
                    .iter()
                    .map(|w| "-".repeat(*w))
                    .collect::<Vec<_>>()
                    .join("  "),
            );
            t.push('\n');
            for r in rows {
                t.push_str(&line(r));
                t.push('\n');
            }
            t
        }
    };
    match to {
        Some(path) => {
            std::fs::write(path, text)?;
            eprintln!("wrote {}", path.display());
        }
        None => print!("{text}"),
    }
    Ok(())
}

pub(crate) fn slug(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() { "note".into() } else { s }
}

pub(crate) fn print_outcome(o: &IndexOutcome) {
    for issue in &o.issues {
        eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
    }
    for (path, why) in &o.bad_canvases {
        eprintln!("warning: skipped {path}: not a canvas ({why})");
    }
    let r = &o.report;
    println!(
        "indexed {} notes: {} added, {} updated, {} unchanged, {} removed, {} renamed",
        o.notes.len(),
        r.added,
        r.updated,
        r.unchanged,
        r.removed,
        r.renamed.len()
    );
    if r.rebuilt && r.unchanged + r.updated + r.removed + r.renamed.len() > 0 {
        println!("rewrote every note and link: the graph was indexed by another version of Monk");
    }
    print_renames(&r.renamed, &r.edited_renames);
}

pub(crate) fn print_renames(renamed: &[(String, String)], edited_renames: &[String]) {
    for (from, to) in renamed {
        let edited = if edited_renames.contains(to) {
            " (edited)"
        } else {
            ""
        };
        println!("  renamed {from} -> {to}{edited}");
    }
}

/// Print each patch as diff hunks; returns `+added -removed` lines, for
/// the summary line.
pub(crate) fn print_patches(patches: &[Patch]) -> String {
    for patch in patches {
        println!("{}", patch.path);
        print_hunks(&patch.hunks);
    }
    let (a, r) = patches
        .iter()
        .map(Patch::counts)
        .fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
    format!("+{a} -{r} line(s)")
}

/// Unified-diff hunks with line numbers: the old number for a removed line,
/// the new one for added and context lines.
pub(crate) fn print_hunks(hunks: &[monk_vault::diff::Hunk]) {
    use monk_vault::diff::DiffLine;
    for h in hunks {
        println!(
            "  @@ -{},{} +{},{} @@",
            h.old_start, h.old_len, h.new_start, h.new_len
        );
        for (n, line) in h.numbered() {
            let (sign, text) = match line {
                DiffLine::Context(t) => (' ', t),
                DiffLine::Removed(t) => ('-', t),
                DiffLine::Added(t) => ('+', t),
            };
            println!("  {n:>5} {sign} {text}");
        }
    }
}

pub(crate) fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map_or_else(
        || "????-??-?? ??:??:??".to_owned(),
        |t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        },
    )
}
