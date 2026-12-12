//! A report as an infographic (docs/reports.md): one self-contained page
//! with its title and kind, a summary callout, number tiles, its charts,
//! its key findings with the notes they cite as chips, and its sources.
//! Like an export it loads nothing from elsewhere ([`super::EXPORT_CSP`]),
//! and every text is escaped.

use std::collections::HashMap;

use base64::Engine;
use monk_core::{Note, NoteId};
use monk_editor::render::{Inline, Node, plain_text, render_at};
use monk_vault::chart::{ChartData, ChartKind, format_number};
use monk_vault::{Resolver, Target, Vault};
use serde_json::Value;

use crate::html::{Writer, escape};
use crate::{
    AssetTable, Attachments, EXPORT_CSP, ExportOptions, GENERATOR, PublishError, STYLE, SiteLinks,
    folder_of, strip_comments, views,
};

const CSS: &str = include_str!("infographic.css");

/// Headings whose first paragraph is the summary.
const SUMMARY: &[&str] = &["summary", "overview", "abstract", "tl;dr", "in short"];
/// Headings whose first list holds the key findings.
const FINDINGS: &[&str] = &[
    "key points",
    "key findings",
    "findings",
    "what the data says",
    "themes",
    "key concepts",
    "timeline",
    "questions",
];

fn heading_is(content: &[monk_editor::render::Inline], names: &[&str]) -> bool {
    let t = plain_text(content).trim().to_lowercase();
    names.iter().any(|n| t == *n)
}

/// The first `Paragraph` (or `List`, with `list`) after a heading in
/// `names`, before the next heading of the same or a higher level.
fn under<'n>(nodes: &'n [Node], names: &[&str], list: bool) -> Option<&'n Node> {
    let mut level = None;
    for n in nodes {
        match n {
            Node::Heading { level: l, content } => {
                if level.is_some_and(|at| *l <= at) {
                    level = None;
                }
                if level.is_none() && heading_is(content, names) {
                    level = Some(*l);
                }
            }
            Node::Paragraph(_) if level.is_some() && !list => return Some(n),
            Node::List { .. } if level.is_some() && list => return Some(n),
            _ => {}
        }
    }
    None
}

fn text_of(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(a) => {
            let parts: Vec<String> = a
                .iter()
                .filter_map(|x| x.as_str())
                .map(|s| {
                    let s = s.trim();
                    let s = s
                        .strip_prefix("[[")
                        .and_then(|s| s.strip_suffix("]]"))
                        .unwrap_or(s);
                    s.rsplit('|').next().unwrap_or(s).to_owned()
                })
                .collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        _ => None,
    }
}

/// A source's details after its title: authors and year, citekey, DOI
/// (as text: the page links nowhere), where the note has them.
fn source_detail(n: &Note) -> Vec<String> {
    let fm = &n.frontmatter;
    let mut out = Vec::new();
    let authors = text_of(fm.get("authors")).or_else(|| text_of(fm.get("author")));
    match (authors, text_of(fm.get("year"))) {
        (Some(a), Some(y)) => out.push(format!("{a} ({y})")),
        (Some(a), None) => out.push(a),
        (None, Some(y)) => out.push(format!("({y})")),
        (None, None) => {}
    }
    if let Some(k) = text_of(fm.get("citekey")) {
        out.push(format!("@{k}"));
    }
    if let Some(d) = text_of(fm.get("doi")) {
        out.push(format!("doi:{d}"));
    }
    out
}

/// A number tile: `12` `sources`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// The number, formatted.
    pub value: String,
    /// What it counts.
    pub label: String,
}

/// A note the report rests on.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRef {
    /// Its vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// Authors and year, `@citekey`, `doi:…`, where it has them.
    pub detail: Vec<String>,
}

/// What an infographic shows, worked out once for the exported page and
/// the app's view (docs/reports.md).
#[derive(Debug, Clone, PartialEq)]
pub struct Infographic {
    /// The note's vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// The report kind as people read it (`Study guide`), if it has one.
    pub kind: Option<String>,
    /// When it was written, from what, and the day the figures are from.
    pub meta: Vec<String>,
    /// The summary: `summary:`, else the Summary section's first
    /// paragraph, else the first paragraph. Empty when there is none.
    pub summary: Vec<Node>,
    /// Number tiles: its `stat` charts, else what it rests on.
    pub tiles: Vec<Tile>,
    /// Its other charts, run now.
    pub charts: Vec<ChartData>,
    /// Key findings: the items of the findings list (at most 12).
    pub findings: Vec<Vec<Node>>,
    /// Its `sources` and the notes it cites, in that order.
    pub sources: Vec<SourceRef>,
    /// The day the figures are from.
    pub today: String,
}

/// Work out the infographic of note `id` (a report, or any note). Charts
/// run over `notes`, and Cypher charts on `opts.graph` when there is one.
pub fn infographic(
    notes: &[Note],
    id: &NoteId,
    opts: &ExportOptions<'_>,
) -> Result<Infographic, PublishError> {
    let note = notes
        .iter()
        .find(|n| &n.id == id)
        .ok_or_else(|| PublishError::Refused(format!("no note {id}")))?;
    let resolver = Resolver::new(notes);
    let clock = opts.clock.clone().unwrap_or_else(views::now);
    let today = clock.today.clone();
    let views = views::Views {
        notes,
        this: note,
        clock,
        graph: opts.graph,
    };
    let body = strip_comments(&note.body);
    let nodes = render_at(&body, 0);
    let fm = &note.frontmatter;

    let kind = text_of(fm.get("kind")).map(|k| kind_label(&k));
    let mut meta = Vec::new();
    if let Some(at) = text_of(fm.get("generated_at")) {
        meta.push(format!("Written {}", at.replace('T', " ")));
    }
    if let Some(scope) = text_of(fm.get("scope")) {
        meta.push(format!("from {scope}"));
    }
    meta.push(format!("figures as of {today}"));

    let summary = match text_of(fm.get("summary")) {
        Some(s) => vec![Node::Paragraph(vec![Inline::Text(s)])],
        None => under(&nodes, SUMMARY, false)
            .or_else(|| nodes.iter().find(|n| matches!(n, Node::Paragraph(_))))
            .cloned()
            .into_iter()
            .collect(),
    };

    // Tiles and charts: the note's chart and base blocks, run now.
    let mut tiles = Vec::new();
    let mut charts = Vec::new();
    for n in &nodes {
        let Node::Code {
            lang: Some(lang),
            code,
        } = n
        else {
            continue;
        };
        let Some(views::Shown::Chart(data)) = views.run(lang, code) else {
            continue;
        };
        if data.kind == ChartKind::Stat {
            for s in &data.stats {
                tiles.push(Tile {
                    value: s.value.map_or_else(|| "\u{2013}".to_owned(), format_number),
                    label: s.label.clone(),
                });
            }
        } else if !data.is_empty() {
            charts.push(data);
        }
    }

    let cited = monk_vault::citations::check(&body, notes);
    let mut rests_on: Vec<&Note> = Vec::new();
    let listed: Vec<String> = match fm.get("sources") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    };
    for s in listed {
        let key = s.trim().trim_start_matches("[[").trim_end_matches("]]");
        let key = key.split(['|', '#']).next().unwrap_or(key);
        if let Target::Note(id) = resolver.resolve(key)
            && let Some(n) = notes.iter().find(|n| n.id == id)
            && !rests_on.iter().any(|o| o.path == n.path)
        {
            rests_on.push(n);
        }
    }
    for c in &cited.sources {
        if let Some(n) = notes.iter().find(|n| n.path == c.path)
            && !rests_on.iter().any(|o| o.path == n.path)
        {
            rests_on.push(n);
        }
    }
    // Without stat blocks: what the report rests on.
    if tiles.is_empty() {
        let tile = |value: usize, label: &str| Tile {
            value: value.to_string(),
            label: label.into(),
        };
        tiles.push(tile(rests_on.len(), "sources"));
        tiles.push(tile(
            cited.sources.iter().map(|c| c.count).sum(),
            "citations",
        ));
        if !charts.is_empty() {
            tiles.push(tile(charts.len(), "figures"));
        }
    }

    let findings = match under(&nodes, FINDINGS, true)
        .or_else(|| nodes.iter().find(|n| matches!(n, Node::List { .. })))
    {
        Some(Node::List { items, .. }) => {
            items.iter().take(12).map(|i| i.children.clone()).collect()
        }
        _ => Vec::new(),
    };

    Ok(Infographic {
        path: note.path.clone(),
        title: note.title.clone(),
        kind,
        meta,
        summary,
        tiles,
        charts,
        findings,
        sources: rests_on
            .iter()
            .map(|n| SourceRef {
                path: n.path.clone(),
                title: n.title.clone(),
                detail: source_detail(n),
            })
            .collect(),
        today,
    })
}

/// The note `id` (a report, or any note) as an infographic page.
pub fn export_infographic(
    vault: &Vault,
    notes: &[Note],
    id: &NoteId,
    opts: &ExportOptions<'_>,
) -> Result<String, PublishError> {
    let ig = infographic(notes, id, opts)?;
    let note = notes
        .iter()
        .find(|n| &n.id == id)
        .ok_or_else(|| PublishError::Refused(format!("no note {id}")))?;
    let resolver = Resolver::new(notes);
    let attachments = Attachments::of(vault)?;
    let urls = HashMap::new();
    let mut assets = AssetTable::default();
    let mut clock = opts.clock.clone().unwrap_or_else(views::now);
    clock.today = ig.today.clone();
    let mut links = SiteLinks {
        vault,
        resolver: &resolver,
        urls: &urls,
        attachments: &attachments,
        dir: folder_of(&note.path).to_owned(),
        assets: &mut assets,
        hidden: 0,
        inline: true,
        views: Some(views::Views {
            notes,
            this: note,
            clock,
            graph: opts.graph,
        }),
        charts: Vec::new(),
    };

    let mut out = String::from("<header class=\"ig-head\">\n");
    if let Some(k) = &ig.kind {
        out.push_str(&format!("<div class=\"ig-kind\">{}</div>\n", escape(k)));
    }
    out.push_str(&format!("<h1>{}</h1>\n", escape(&ig.title)));
    out.push_str(&format!(
        "<div class=\"ig-meta\">{}</div>\n</header>\n",
        escape(&ig.meta.join(" \u{b7} "))
    ));
    if !ig.summary.is_empty() {
        let mut w = Writer::new(&mut links);
        w.nodes(&ig.summary);
        out.push_str(&format!(
            "<section class=\"ig-summary\">{}</section>\n",
            w.out
        ));
    }
    out.push_str("<section class=\"ig-tiles\">\n");
    for t in &ig.tiles {
        out.push_str(&format!(
            "<div class=\"ig-tile\"><span class=\"n\">{}</span><span class=\"l\">{}</span></div>\n",
            escape(&t.value),
            escape(&t.label)
        ));
    }
    out.push_str("</section>\n");
    if !ig.charts.is_empty() {
        out.push_str("<section class=\"ig-charts\">\n");
        for data in &ig.charts {
            let svg = views::chart_svg(data);
            let src = format!(
                "data:image/svg+xml;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(svg.as_bytes())
            );
            out.push_str(&views::chart_figure(data, &src, &ig.today));
        }
        out.push_str("</section>\n");
    }
    if !ig.findings.is_empty() {
        out.push_str(
            "<section class=\"ig-section\"><h2>Key findings</h2>\n<ul class=\"ig-findings\">\n",
        );
        for item in &ig.findings {
            let mut w = Writer::new(&mut links);
            w.nodes(item);
            out.push_str(&format!("<li>{}</li>\n", w.out));
        }
        out.push_str("</ul></section>\n");
    }
    if !ig.sources.is_empty() {
        out.push_str("<section class=\"ig-section\"><h2>Sources</h2>\n<ol class=\"ig-sources\">\n");
        for s in &ig.sources {
            out.push_str(&format!("<li>{}", escape(&s.title)));
            for d in &s.detail {
                out.push_str(&format!(" <span class=\"k\">{}</span>", escape(d)));
            }
            out.push_str("</li>\n");
        }
        out.push_str("</ol></section>\n");
    }

    let title = escape(&ig.title);
    Ok(format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{EXPORT_CSP}\">\n\
         <meta name=\"generator\" content=\"{GENERATOR}\">\n\
         <title>{title}</title>\n<style>\n{STYLE}{CSS}</style>\n</head>\n\
         <body class=\"export infographic\">\n<main>\n{out}</main>\n</body>\n</html>\n"
    ))
}

/// A report kind as people read it: `study-guide` is `Study guide`.
fn kind_label(kind: &str) -> String {
    match kind.trim().to_lowercase().replace(['_', ' '], "-").as_str() {
        "faq" => "FAQ".into(),
        other => {
            let words = other.replace('-', " ");
            let mut c = words.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        }
    }
}
