//! Chart views and ` ```chart ` blocks over the research example vault
//! (docs/adr/0031).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use monk_vault::Vault;
use monk_vault::base::{Clock, parse_base};
use monk_vault::chart::{self, ChartBlock, ChartKind};

fn research_notes() -> Vec<monk_core::Note> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/research-vault");
    Vault::open(root).unwrap().scan().unwrap().notes
}

fn clock() -> Clock {
    Clock {
        today: "2026-12-12".into(),
        now_ms: 0,
    }
}

const SOURCES: &str = r#"
filters:
  and:
    - 'type == "Source"'
    - '!file.inFolder("Templates")'
views:
  - type: table
    name: All
  - type: chart
    name: By status
    chart: pie
    x: status
  - type: chart
    name: By year
    chart: bar
    x: year
    bins: year
    limit: 100
"#;

#[test]
fn a_chart_view_counts_sources_by_status() {
    let notes = research_notes();
    let base = parse_base(SOURCES).unwrap();
    let r = base.run(1, &notes, &clock(), None).unwrap();
    let data = r.chart.expect("a chart view gives chart data");
    assert_eq!(data.kind, ChartKind::Pie);
    assert_eq!(data.categories, ["read", "to-read", "reading"]);
    assert_eq!(data.series[0].values, [Some(5.0), Some(2.0), Some(1.0)]);
    // Its data table lists the notes with what the chart reads.
    let keys: Vec<_> = r.columns.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, ["file.name", "note.status"]);
    assert_eq!(r.rows.len(), 8);
    // A table view of the same base has no chart.
    assert!(base.run(0, &notes, &clock(), None).unwrap().chart.is_none());
}

#[test]
fn years_become_a_filled_axis() {
    let notes = research_notes();
    let r = parse_base(SOURCES)
        .unwrap()
        .run(2, &notes, &clock(), None)
        .unwrap();
    let data = r.chart.unwrap();
    assert_eq!(data.categories.first().map(String::as_str), Some("1991"));
    assert_eq!(data.categories.last().map(String::as_str), Some("2015"));
    assert_eq!(data.categories.len(), 25, "every year from 1991 to 2015");
    let total: f64 = data.series[0].values.iter().flatten().sum();
    assert_eq!(total, 8.0);
}

#[test]
fn a_chart_block_is_a_one_view_base() {
    let notes = research_notes();
    let block = "filters: 'type == \"Source\" && !file.inFolder(\"Templates\")'\n\
                 chart: stat\nstats:\n  - {label: Sources}\n  - {label: Newest, y: year, agg: max}\n";
    let ChartBlock::Base(b) = chart::parse_block(block).unwrap() else {
        panic!("not a Cypher block")
    };
    let data = b.run(0, &notes, &clock(), None).unwrap().chart.unwrap();
    let values: Vec<_> = data.stats.iter().map(|s| s.value).collect();
    assert_eq!(values, [Some(8.0), Some(2015.0)]);
}

#[test]
fn chart_blocks_are_found_in_a_note() {
    let body = "Intro\n\n```chart\nx: status\n```\n\n````md\n```chart\nnot this\n```\n````\n";
    assert_eq!(monk_vault::fenced_blocks(body, "chart"), ["x: status\n"]);
    assert!(monk_vault::fenced_blocks(body, "base").is_empty());
}
