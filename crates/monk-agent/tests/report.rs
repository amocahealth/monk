//! `create_report`: citations checked before anything is proposed, Monk's
//! frontmatter, the approval record, and `DERIVED_FROM` edges after an
//! index. The approval half needs `relate` (skipped without it).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use monk_agent::report::{self, Kind, Scope};
use monk_agent::{Decision, Outcome, Proposal, Tools, approval};
use monk_graph::{Relate, index_vault};
use monk_vault::Vault;
use serde_json::json;

fn relate_available() -> bool {
    let ok = std::process::Command::new("relate")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipping: `relate` not on PATH (install from https://relatedb.ai)");
    }
    ok
}

fn vault(dir: &Path) -> Vault {
    let root = dir.join("vault");
    for (path, text) in [
        (
            "Claims/Sleep consolidates memory.md",
            "---\ntype: Claim\nstatus: supported\n---\n# Sleep consolidates memory\n\n## Evidence\n\nTwo studies. ^two\n",
        ),
        (
            "Claims/Caffeine delays sleep.md",
            "---\ntype: Claim\nstatus: open\n---\n# Caffeine delays sleep\n",
        ),
        ("Templates/Claim.md", "---\ntype: Claim\n---\n"),
        ("Inbox.md", "# Inbox\n"),
    ] {
        let p = root.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fs::create_dir_all(root.join(".monk")).unwrap();
    Vault::open(root).unwrap()
}

fn tools(v: &Vault) -> Tools {
    let graph = Relate::new("relate", v.root().join(".monk/graph"));
    Tools::new(Vault::open(v.root()).unwrap(), graph, 10, 50, None)
}

#[test]
fn scopes_pick_notes_and_the_request_carries_monks_digest() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let notes = v.scan().unwrap().notes;
    let clock = monk_vault::base::Clock {
        today: "2026-12-12".into(),
        now_ms: 0,
    };
    let (found, total) = Scope::Folder("Claims".into())
        .resolve(&v, &notes, &clock)
        .unwrap();
    assert_eq!(total, 2);
    let (all, _) = Scope::Folder(String::new())
        .resolve(&v, &notes, &clock)
        .unwrap();
    assert!(
        all.iter().all(|n| !n.path.starts_with("Templates/")),
        "templates are never sources"
    );
    let (named, _) = Scope::Notes(vec!["Caffeine delays sleep".into()])
        .resolve(&v, &notes, &clock)
        .unwrap();
    assert_eq!(named[0].path, "Claims/Caffeine delays sleep.md");
    assert!(
        Scope::Tag("nothing".into())
            .resolve(&v, &notes, &clock)
            .is_err()
    );
    let (searched, _) = Scope::Search("caffeine".into())
        .resolve(&v, &notes, &clock)
        .unwrap();
    assert_eq!(searched.len(), 1);

    let q = report::compose(
        Kind::Briefing,
        "Sleep",
        &Scope::Folder("Claims".into()),
        &found,
        total,
        &report::outline(&v, Kind::Briefing),
    );
    assert!(q.contains("Write a briefing titled \"Sleep\""), "{q}");
    assert!(
        q.contains("- [[Claims/Sleep consolidates memory]], Claim"),
        "{q}"
    );
    assert!(q.contains("type: Claim (2 notes)"), "the digest: {q}");
    assert!(q.contains("status (text, 2 of 2)"), "{q}");
    assert!(q.contains("## Key points"), "the outline: {q}");

    // A vault's own outline replaces Monk's.
    fs::create_dir_all(v.root().join("Templates/Reports")).unwrap();
    fs::write(
        v.root().join("Templates/Reports/Briefing.md"),
        "---\ntags: [t]\n---\n## Our way\n",
    )
    .unwrap();
    assert_eq!(report::outline(&v, Kind::Briefing), "## Our way");
}

#[test]
fn broken_citations_are_sent_back_and_good_reports_are_proposed() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let mut t = tools(&v);
    let names: Vec<_> = t
        .definitions()
        .iter()
        .map(|d| d["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(names.contains(&"create_report".to_owned()));

    let input = |body: &str| {
        json!({
            "title": "Sleep: a briefing",
            "kind": "briefing",
            "scope": "folder: Claims",
            "sources": ["Sleep consolidates memory", "Claims/Caffeine delays sleep.md"],
            "body": body,
            "reason": "asked for a briefing",
        })
    };
    let bad = t
        .call(
            "create_report",
            &input("Memory [[Sleep consolidates memory#Nope]], see [[Ghost]]."),
        )
        .unwrap();
    let Outcome::Failed(why) = bad else {
        panic!("{bad:?}")
    };
    assert!(
        why.contains("[[Ghost]]") && why.contains("no heading \"Nope\""),
        "{why}"
    );

    let wrong_kind = t
        .call("create_report", &json!({"title": "X", "kind": "poem", "scope": "", "sources": ["Inbox"], "body": "x", "reason": "r"}))
        .unwrap();
    assert!(matches!(wrong_kind, Outcome::Failed(w) if w.contains("study-guide")));

    let good = t
        .call(
            "create_report",
            &input(
                "## Summary\n\nSleep helps memory [[Sleep consolidates memory#Evidence]] \
                 [[Sleep consolidates memory#^two]]; caffeine delays it [[Caffeine delays sleep]]. \
                 The inbox is empty [[Inbox]].",
            ),
        )
        .unwrap();
    let Outcome::Propose(Proposal::Create {
        path,
        content,
        reason,
    }) = &good
    else {
        panic!("{good:?}")
    };
    assert_eq!(path, "Reports/Sleep a briefing.md");
    assert!(
        content.starts_with("---\ntype: Report\nkind: briefing\ngenerated_at: "),
        "{content}"
    );
    assert!(content.contains("scope: \"folder: Claims\"\n"), "{content}");
    assert!(
        content.contains("sources:\n  - \"[[Claims/Sleep consolidates memory]]\"\n  - \"[[Claims/Caffeine delays sleep]]\"\n"),
        "{content}"
    );
    assert!(
        content.contains("\n# Sleep: a briefing\n\n## Summary"),
        "{content}"
    );
    assert!(reason.contains("outside its sources: Inbox.md"), "{reason}");
    assert!(!v.root().join(path).exists(), "nothing written yet");

    if !relate_available() {
        return;
    }
    let graph = Relate::new("relate", v.root().join(".monk/graph"));
    let Outcome::Propose(p) = good else {
        unreachable!()
    };
    approval::settle(&v, &graph, "test", &p, &Decision::Approve).unwrap();
    assert!(v.root().join("Reports/Sleep a briefing.md").exists());
    let log = fs::read_to_string(v.root().join(".monk/agent/approvals.jsonl")).unwrap();
    assert!(
        log.contains("Reports/Sleep a briefing.md") && log.contains("approved"),
        "{log}"
    );

    // The same title again is an edit, not a second file.
    t.refresh();
    let again = t.call("create_report", &input("Again [[Inbox]].")).unwrap();
    assert!(matches!(again, Outcome::Failed(w) if w.contains("propose_edit")));

    index_vault(&v, &graph, 0).unwrap();
    let rows = graph
        .read_only()
        .query(
            "MATCH (r:Note {path: $p})-[:DERIVED_FROM]->(s:Note) RETURN s.path AS path ORDER BY path",
            &monk_graph::params! {"p" => "Reports/Sleep a briefing.md"},
        )
        .unwrap();
    let derived: Vec<_> = rows.iter().map(|r| r["path"].as_str().unwrap()).collect();
    assert_eq!(
        derived,
        [
            "Claims/Caffeine delays sleep.md",
            "Claims/Sleep consolidates memory.md"
        ]
    );
}

struct ApproveAll;

impl monk_agent::Approver for ApproveAll {
    fn decide(&mut self, _: &Proposal) -> Decision {
        Decision::Approve
    }
}

/// A report queued over MCP is dated when it was asked for, not when it is
/// reviewed: a source edited while it waited shows as changed.
#[test]
fn a_queued_report_is_dated_when_it_was_asked_for() {
    if !relate_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let root = v.root().to_path_buf();
    let input = json!({
        "title": "Caffeine",
        "kind": "briefing",
        "scope": "",
        "sources": ["Caffeine delays sleep"],
        "body": "Caffeine delays sleep [[Caffeine delays sleep]].",
        "reason": "asked",
    });
    let id = monk_agent::pending::save(&root, "create_report", &input, "test").unwrap();

    // Asked for two hours ago; the source was edited an hour ago, while the
    // call waited.
    let asked = chrono::Utc::now() - chrono::Duration::hours(2);
    let file = root.join(format!(".monk/agent/pending/{id}.json"));
    let mut queued: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    queued["at"] = json!(asked.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    fs::write(&file, serde_json::to_vec(&queued).unwrap()).unwrap();
    let edited = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options()
        .append(true)
        .open(root.join("Claims/Caffeine delays sleep.md"))
        .unwrap()
        .set_modified(edited)
        .unwrap();

    let graph = Relate::new("relate", root.join(".monk/graph"));
    let mut t = tools(&v);
    let reviewed = monk_agent::pending::review(&mut t, &graph, &mut ApproveAll).unwrap();
    assert_eq!(reviewed.len(), 1);

    let notes = v.scan().unwrap().notes;
    let r = notes
        .iter()
        .find(|n| n.path == "Reports/Caffeine.md")
        .unwrap();
    let want = asked
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string();
    assert_eq!(r.frontmatter["generated_at"], json!(want));
    let c = report::check(r, &notes);
    assert_eq!(c.stale, ["Claims/Caffeine delays sleep.md"]);
}
