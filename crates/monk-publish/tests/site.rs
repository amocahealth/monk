//! Building a site from a vault and exporting single notes.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use monk_core::NoteId;
use monk_publish::{MARKER, PublishError, SiteOptions, build_site, export_note};
use monk_vault::Vault;

fn vault() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |rel: &str, text: &[u8]| {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write(
        "Notes/Public.md",
        b"---\npublish: true\ntags: [garden]\n---\n# Public\n\nSee [[Other#Part two|the other]], [[Diary]] and [x](../Diary.md).\n\n%%remember the Diary password%%\n\n![[pic.png]]\n",
    );
    write("Other.md", b"---\npublish: true\n---\nBack to [[Public]].\n\n## Part two\n\n<script>alert(1)</script>\n");
    write("Diary.md", b"Very private words.\n");
    write("Draft.md", b"---\npublish: false\n---\nnot yet\n");
    write("img/pic.png", b"\x89PNG fake");
    let vault = Vault::open(root).unwrap();
    (dir, vault)
}

fn text(site: &monk_publish::Site, path: &str) -> String {
    String::from_utf8(site.files[path].clone()).unwrap()
}

#[test]
fn publishes_only_marked_notes_without_leaks() {
    let (_dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let opts = SiteOptions {
        title: "Garden".into(),
        home: Some(NoteId::from("Notes/Public")),
        all: false,
    };
    let site = build_site(&vault, &notes, &opts).unwrap();
    let urls: Vec<_> = site.pages.iter().map(|p| p.url.as_str()).collect();
    assert_eq!(urls, ["other.html", "notes-public.html"]);
    assert_eq!(site.assets, ["img/pic.png"]);
    assert_eq!(site.hidden_links, 2, "[[Diary]] and the Markdown link");

    let public = text(&site, "notes-public.html");
    assert!(
        public.contains("href=\"other.html#part-two\">the other</a>"),
        "{public}"
    );
    assert!(
        public.contains("<span class=\"unlinked\">Diary</span>"),
        "{public}"
    );
    assert!(public.contains("<img src=\"assets/pic.png\""), "{public}");
    assert!(public.contains("<span class=\"tag\">#garden</span>"));
    assert!(public.contains("Linked from (1)") && public.contains("href=\"other.html\""));
    assert_eq!(
        public.matches("<h1").count(),
        1,
        "the note's own H1 is the title"
    );
    let other = text(&site, "other.html");
    assert!(!other.contains("<script>alert"), "note HTML is escaped");

    for (path, bytes) in &site.files {
        let s = String::from_utf8_lossy(bytes);
        assert!(!s.contains("Very private"), "{path} leaks a private note");
        assert!(!s.contains("password"), "{path} leaks a comment");
        assert!(!s.contains("Diary.md"), "{path} leaks a private path");
        assert!(!s.contains("not yet"), "{path} leaks a publish: false note");
        assert!(!s.contains("https://"), "{path} loads something remote");
    }
    assert!(text(&site, "index.html").contains("All notes (2)"));
    assert!(text(&site, "search-index.js").starts_with("window.MONK_SEARCH = [{\"t\":\"Other\""));
    let graph = text(&site, "graph.html");
    assert!(
        graph.contains("\"Notes/Public\":\"notes-public.html\""),
        "graph nodes open pages"
    );
}

#[test]
fn all_publishes_unmarked_notes_but_not_opted_out_ones() {
    let (_dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let opts = SiteOptions {
        all: true,
        ..SiteOptions::default()
    };
    let site = build_site(&vault, &notes, &opts).unwrap();
    let titles: Vec<_> = site.pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["Diary", "Other", "Public"]);
    let bad_home = SiteOptions {
        home: Some(NoteId::from("Draft")),
        ..SiteOptions::default()
    };
    assert!(matches!(
        build_site(&vault, &notes, &bad_home),
        Err(PublishError::Refused(_))
    ));
}

#[test]
fn writes_only_where_it_may() {
    let (dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let site = build_site(&vault, &notes, &SiteOptions::default()).unwrap();
    let root = dir.path();
    assert!(
        site.write(&root.join("site"), root).is_err(),
        "among the notes"
    );
    assert!(site.write(root, root).is_err(), "the vault itself");
    let out = root.join(".monk/site");
    site.write(&out, root).unwrap();
    assert!(out.join(MARKER).is_file() && out.join("assets/pic.png").is_file());
    fs::write(out.join("stale.html"), "old").unwrap();
    site.write(&out, root).unwrap();
    assert!(
        !out.join("stale.html").exists(),
        "an earlier site is replaced"
    );

    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join("mine.txt"), "keep").unwrap();
    assert!(
        site.write(other.path(), root).is_err(),
        "a folder we did not make"
    );
    assert_eq!(
        fs::read_to_string(other.path().join("mine.txt")).unwrap(),
        "keep"
    );
    assert!(!Path::new(&root.join("site")).exists());
}

#[test]
fn export_is_one_self_contained_page() {
    let (_dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let page = export_note(&vault, &notes, &NoteId::from("Notes/Public")).unwrap();
    assert!(page.contains("<img src=\"data:image/png;base64,"), "{page}");
    assert!(
        page.contains("<span class=\"unlinked\">the other</span>"),
        "no links out of one page"
    );
    assert!(!page.contains("<script") && !page.contains("<link"));
    assert!(!page.contains("password"));
    // ADR 0024: the credit is a generator tag, never visible text.
    assert!(page.contains("<meta name=\"generator\" content=\"Monk by AMOCA Inc.\">"));
}

/// A vault whose published dashboard charts and lists every note with a
/// `kind`, one of them private.
fn data_vault() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |rel: &str, text: &str| fs::write(root.join(rel), text).unwrap();
    write(
        "Dashboard.md",
        "---\npublish: true\n---\n# Dashboard\n\n\
         ```chart\nfilters: 'kind != null'\nchart: timeline\nx: date\n```\n\n\
         ```base\nfilters: 'kind != null'\nviews:\n  - type: table\n    order: [file.name, kind]\n```\n\n\
         ```chart\ncypher: MATCH (n:Note) RETURN n.title AS t\nx: t\n```\n",
    );
    write(
        "Open.md",
        "---\npublish: true\nkind: paper\ndate: 2026-01-02\n---\nOpen.\n",
    );
    write(
        "Secret plan.md",
        "---\nkind: paper\ndate: 2026-02-03\n---\nPrivate.\n",
    );
    let vault = Vault::open(root).unwrap();
    (dir, vault)
}

#[test]
fn a_published_page_runs_its_views_over_published_notes_only() {
    let (_dir, vault) = data_vault();
    let notes = vault.scan().unwrap().notes;
    let site = build_site(&vault, &notes, &SiteOptions::default()).unwrap();
    let page = text(&site, "dashboard.html");
    assert!(
        page.contains("<figure class=\"chart\"><img src=\"charts/"),
        "{page}"
    );
    assert!(page.contains("As of "));
    let chart: Vec<_> = site
        .files
        .keys()
        .filter(|k| k.starts_with("charts/"))
        .collect();
    assert_eq!(chart.len(), 1, "the chart is a file of the site");
    let svg = text(&site, chart[0]);
    assert!(svg.contains(">Open</text>"), "{svg}");
    for leak in [&page, &svg] {
        assert!(
            !leak.contains("Secret plan"),
            "an unpublished note never shows"
        );
    }
    // The table view lists the published note.
    assert!(page.contains("<td>Open</td>"), "{page}");
    // A Cypher chart is never run for a site: it shows as code.
    assert!(page.contains("language-chart"), "{page}");
    assert!(!page.contains("https://"));
}

#[test]
fn an_export_draws_its_charts_inside_the_page() {
    let (_dir, vault) = data_vault();
    let notes = vault.scan().unwrap().notes;
    let opts = monk_publish::ExportOptions {
        graph: None,
        clock: Some(monk_vault::base::Clock {
            today: "2026-12-12".into(),
            now_ms: 0,
        }),
    };
    let page =
        monk_publish::export_note_with(&vault, &notes, &NoteId::from("Dashboard"), &opts).unwrap();
    assert!(
        page.contains("<img src=\"data:image/svg+xml;base64,"),
        "{page}"
    );
    assert!(page.contains("As of 2026-12-12"));
    // An export is for its owner: every note may show.
    assert!(page.contains("<td>Secret plan</td>"), "{page}");
    // Without the graph, a Cypher chart stays code.
    assert!(page.contains("language-chart"));
}

#[test]
fn a_report_becomes_a_one_page_infographic() {
    let (dir, vault) = data_vault();
    fs::create_dir_all(dir.path().join("Reports")).unwrap();
    fs::write(
        dir.path().join("Reports/Papers <2026>.md"),
        "---\ntype: Report\nkind: data-report\ngenerated_at: 2026-12-01T10:00:00\n\
         scope: \"folder: /\"\nsources:\n  - \"[[Open]]\"\n---\n# Papers <2026>\n\n\
         ## Summary\n\nTwo papers <b>so far</b> [[Open]].\n\n\
         ```chart\nfilters: 'kind == \"paper\"'\nchart: stat\nstats:\n  - label: Papers\n    y: count\n```\n\n\
         ```chart\nfilters: 'kind == \"paper\"'\nchart: bar\nx: date\n```\n\n\
         ## Key findings\n\n- Open is open [[Open]].\n- The plan is private [[Secret plan]].\n\n\
         ```chart\ncypher: MATCH (n) RETURN n\nx: n\n```\n",
    )
    .unwrap();
    let notes = vault.scan().unwrap().notes;
    let opts = monk_publish::ExportOptions {
        graph: None,
        clock: Some(monk_vault::base::Clock {
            today: "2026-12-12".into(),
            now_ms: 0,
        }),
    };
    let id = notes
        .iter()
        .find(|n| n.path.starts_with("Reports/"))
        .unwrap()
        .id
        .clone();
    let page = monk_publish::export_infographic(&vault, &notes, &id, &opts).unwrap();
    assert!(page.contains("Content-Security-Policy\" content=\"default-src 'none'"));
    assert!(
        !page.contains("https://") && !page.contains("http://"),
        "nothing remote"
    );
    assert!(!page.contains("<script"), "no script");
    assert!(
        page.contains("<div class=\"ig-kind\">Data report</div>"),
        "{page}"
    );
    assert!(
        page.contains("<h1>Papers &lt;2026&gt;</h1>"),
        "the title is escaped"
    );
    assert!(page.contains(
        "Written 2026-12-01 10:00:00 \u{b7} from folder: / \u{b7} figures as of 2026-12-12"
    ));
    assert!(
        page.contains("<section class=\"ig-summary\"><p>Two papers"),
        "{page}"
    );
    assert!(
        !page.contains("<b>so far</b>"),
        "raw HTML in a note is not kept as markup"
    );
    assert!(
        page.contains("<span class=\"n\">2</span><span class=\"l\">Papers</span>"),
        "the stat block is a tile: {page}"
    );
    assert_eq!(
        page.matches("<img src=\"data:image/svg+xml;base64,")
            .count(),
        1,
        "one chart; the Cypher one is left out"
    );
    assert!(page.contains("<h2>Key findings</h2>"));
    assert!(
        page.contains("<span class=\"unlinked\">Open</span>"),
        "citations as chips"
    );
    assert!(
        page.contains("<h2>Sources</h2>") && page.contains("<li>Open</li>"),
        "{page}"
    );

    // The model the page is written from, which the app draws too.
    let ig = monk_publish::infographic(&notes, &id, &opts).unwrap();
    assert_eq!(ig.kind.as_deref(), Some("Data report"));
    assert_eq!(
        ig.title, "Papers <2026>",
        "kept as text, escaped when written"
    );
    assert_eq!(ig.tiles.len(), 1);
    assert_eq!(
        (ig.tiles[0].value.as_str(), ig.tiles[0].label.as_str()),
        ("2", "Papers")
    );
    assert_eq!(ig.charts.len(), 1, "the Cypher chart needs a graph");
    assert_eq!(ig.findings.len(), 2);
    assert_eq!(ig.summary.len(), 1);
    let sources: Vec<_> = ig.sources.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(sources[0], "Open.md", "{sources:?}");
    assert_eq!(ig.today, "2026-12-12");
}
