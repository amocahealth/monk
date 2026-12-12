//! The agent's VFS tools (docs/vfs.md): reading a note by its outline and
//! sections, and the writes that go through the graph or the refactoring
//! (graph_write, rename_heading, rename_note, fix_links). Each write is a
//! proposal, written only once approved. Needs `relate` (skipped
//! without it).

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use monk_agent::approval::settle;
use monk_agent::{Decision, Outcome, Proposal, Tools};
use monk_graph::{Relate, sync_vault};
use monk_vault::Vault;
use serde_json::{Value, json};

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

struct Fixture {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    graph: Relate,
    tools: Tools,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join(".monk")).unwrap();
        fs::create_dir_all(root.join("Books")).unwrap();
        fs::write(
            root.join("Books/Dune.md"),
            "---\nstatus: reading\n---\n# Dune\nBy [[Frank Herbert]].\n\n## Plot\n\nSpice on Arrakis.\n\n### Houses\n\nAtreides.\n\n## Themes\n\nEcology.\n",
        )
        .unwrap();
        fs::write(
            root.join("Frank Herbert.md"),
            "# Frank Herbert\nWrote [[Dune#Plot|the plot]].\n",
        )
        .unwrap();
        let graph = Relate::new("relate", root.join(".monk/graph"));
        let f = Fixture {
            tools: Tools::new(
                Vault::open(&root).unwrap(),
                graph.clone().read_only(),
                10,
                50,
                None,
            ),
            _dir: dir,
            root,
            graph,
        };
        f.index();
        f
    }

    fn index(&self) {
        let notes = Vault::open(&self.root).unwrap().scan().unwrap().notes;
        sync_vault(&self.graph, &notes).unwrap();
    }

    fn call(&mut self, tool: &str, input: Value) -> Outcome {
        self.tools.refresh();
        self.tools.call(tool, &input).unwrap()
    }

    /// Approve a proposal as the chat would, and re-index.
    fn approve(&self, p: &Proposal) {
        let vault = Vault::open(&self.root).unwrap();
        settle(&vault, &self.graph, "test", p, &Decision::Approve).unwrap();
        self.index();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
}

fn done(o: Outcome) -> String {
    match o {
        Outcome::Done(t) => t,
        other => panic!("not done: {other:?}"),
    }
}

fn proposed(o: Outcome) -> Proposal {
    match o {
        Outcome::Propose(p) => p,
        other => panic!("not a proposal: {other:?}"),
    }
}

#[test]
fn a_long_note_is_read_by_outline_and_section() {
    if !relate_available() {
        return;
    }
    let mut f = Fixture::new();
    let outline = done(f.call("note_outline", json!({"note": "Dune"})));
    assert!(
        outline.contains("Plot") && outline.contains("Houses"),
        "{outline}"
    );
    let plot = done(f.call("read_section", json!({"note": "Dune", "heading": "plot"})));
    assert!(
        plot.contains("Spice on Arrakis.") && plot.contains("Atreides."),
        "{plot}"
    );
    assert!(
        !plot.contains("Ecology."),
        "the section ends at the next ## : {plot}"
    );
    let missing = f.call("read_section", json!({"note": "Dune", "heading": "Nope"}));
    assert!(matches!(missing, Outcome::Failed(_)));
}

#[test]
fn a_graph_write_is_a_proposal_written_once_approved() {
    if !relate_available() {
        return;
    }
    let mut f = Fixture::new();
    let before = f.read("Books/Dune.md");
    let p = proposed(f.call(
        "graph_write",
        json!({
            "cypher": "MATCH (n:Note {id: 'Books/Dune'}) SET n.p_status = $s",
            "params_json": "{\"s\": \"finished\"}",
            "reason": "You finished it.",
        }),
    ));
    assert_eq!(p.tool(), "graph_write");
    assert_eq!(f.read("Books/Dune.md"), before, "nothing before approval");
    f.approve(&p);
    assert!(f.read("Books/Dune.md").contains("status: finished"));
    let log = f.read(".monk/agent/approvals.jsonl");
    assert!(
        log.contains("\"graph_write\"") && log.contains("approved"),
        "{log}"
    );

    // A write that does not round-trip comes back as an error to fix.
    match f.call(
        "graph_write",
        json!({"cypher": "MATCH (n:Note) SET n.word_count = 1", "params_json": "{}", "reason": "r"}),
    ) {
        Outcome::Failed(why) => assert!(why.contains("derives"), "{why}"),
        other => panic!("{other:?}"),
    }
    // Working memory has its own tool.
    match f.call(
        "graph_write",
        json!({"cypher": "CREATE (:Entity {key: 'a:b', kind: 'a', name: 'b'})", "params_json": "{}", "reason": "r"}),
    ) {
        Outcome::Failed(why) => assert!(why.contains("remember"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn renames_keep_every_link_true() {
    if !relate_available() {
        return;
    }
    let mut f = Fixture::new();
    let p = proposed(f.call(
        "rename_heading",
        json!({"note": "Dune", "heading": "Plot", "to": "Story", "reason": "clearer"}),
    ));
    f.approve(&p);
    assert!(f.read("Books/Dune.md").contains("## Story\n"));
    assert!(
        f.read("Frank Herbert.md")
            .contains("[[Dune#Story|the plot]]")
    );

    let p = proposed(f.call(
        "rename_note",
        json!({"note": "Frank Herbert", "to": "People/Frank Herbert.md", "reason": "tidy"}),
    ));
    f.approve(&p);
    assert!(Path::new(&f.root.join("People/Frank Herbert.md")).exists());
    assert!(f.read("Books/Dune.md").contains("[[Frank Herbert]]"));

    // Renamed outside Monk, to a new file name: fix_links finds the old name.
    fs::rename(
        f.root.join("People/Frank Herbert.md"),
        f.root.join("People/F. Herbert.md"),
    )
    .unwrap();
    f.index();
    let p = proposed(f.call("fix_links", json!({"reason": "renamed in Finder"})));
    f.approve(&p);
    assert!(
        f.read("Books/Dune.md").contains("[[F. Herbert]]"),
        "{}",
        f.read("Books/Dune.md")
    );
    // Nothing left to fix.
    assert!(matches!(
        f.call("fix_links", json!({"reason": "again"})),
        Outcome::Done(_)
    ));
}
