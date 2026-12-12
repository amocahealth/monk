//! Cypher write-back (docs/vfs.md): each row of the round-trip table, and
//! each refusal, against a real `relate` (skipped when it is not
//! installed). Run through `relate serve` too:
//! `MONK_RELATE_SERVE=1 cargo test -p monk-graph --test writeback`.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use monk_graph::vfs::{WritePlan, plan_write};
use monk_graph::{Params, Relate, params, sync_vault};
use monk_vault::{Applied, Vault};

fn relate_available() -> bool {
    let ok = Command::new("relate")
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
    root: PathBuf,
    relate: Relate,
}

const DUNE: &str = "---
type: Book
tags: [book]
author: \"[[Frank Herbert]]\"
rating: 4
---
# Dune

## Plot

See [[Arrakis]] and [[Frank Herbert|Frank]]. #scifi

- [ ] reread
";

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join(".monk/types")).unwrap();
        fs::write(
            root.join(".monk/types/Claim.toml"),
            "[properties]\nsupports = { type = \"link\", multiple = true, relation = \"SUPPORTS\" }\n",
        )
        .unwrap();
        fs::write(root.join("Dune.md"), DUNE).unwrap();
        fs::write(
            root.join("Frank Herbert.md"),
            "# Frank Herbert\n\nWrote [[Dune#Plot]].\n",
        )
        .unwrap();
        fs::write(
            root.join("Claim.md"),
            "---\ntype: Claim\n---\nDeserts shape people.\n",
        )
        .unwrap();
        let relate = Relate::new("relate", dir.path().join("graph"));
        let f = Fixture {
            _dir: dir,
            root,
            relate,
        };
        f.sync();
        f
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.root).unwrap()
    }

    fn sync(&self) {
        sync_vault(&self.relate, &self.vault().scan().unwrap().notes).unwrap();
    }

    fn plan(&self, cypher: &str, params: &Params) -> WritePlan {
        let scan = self.vault().scan().unwrap();
        plan_write(
            &self.vault(),
            &scan.notes,
            &scan.files,
            &self.relate,
            cypher,
            params,
        )
        .unwrap()
    }

    /// Plan, check it applies, apply it, and re-project the vault.
    fn write(&self, cypher: &str, params: &Params) -> WritePlan {
        let plan = self.plan(cypher, params);
        assert!(
            plan.is_applicable(),
            "not applicable: {:?} / {}",
            plan.refused,
            plan.summary()
        );
        let vault = self.vault();
        for op in &plan.ops {
            assert_eq!(vault.apply_op(op).unwrap(), Applied::Written);
        }
        for p in &plan.patches {
            assert_eq!(vault.apply_patch(p).unwrap(), Applied::Written);
        }
        self.sync();
        plan
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }

    fn count(&self, cypher: &str) -> i64 {
        self.relate.query(cypher, &Params::new()).unwrap()[0]
            .values()
            .next()
            .unwrap()
            .as_i64()
            .unwrap()
    }

    /// The vault's files and the graph's note count are as they were.
    fn untouched(&self) {
        assert_eq!(self.read("Dune.md"), DUNE);
        assert!(!self.root.join(".trash").exists());
    }
}

#[test]
fn a_property_set_in_cypher_is_a_frontmatter_edit() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    let plan = f.write(
        "MATCH (n:Note {id: 'Dune'}) SET n.p_rating = $r, n.p_status = 'read' REMOVE n.type",
        &params! { "r" => 5 },
    );
    assert_eq!(plan.patches.len(), 1);
    let text = f.read("Dune.md");
    assert!(text.contains("rating: 5"), "{text}");
    assert!(text.contains("status: read"), "{text}");
    assert!(!text.contains("type: Book"), "{text}");
    assert!(text.ends_with("- [ ] reread\n"), "the body is kept: {text}");
    // The graph converges from the file.
    assert_eq!(
        f.count(
            "MATCH (n:Note {id: 'Dune'}) WHERE n.p_rating = 5 AND n.type IS NULL RETURN count(n)"
        ),
        1
    );
}

#[test]
fn tags_round_trip_through_the_frontmatter_only() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    f.write(
        "MATCH (n:Note {id: 'Dune'}) MERGE (t:Tag {name: 'classic'}) CREATE (n)-[:TAGGED]->(t)",
        &Params::new(),
    );
    assert!(f.read("Dune.md").contains("- classic"));
    f.write(
        "MATCH (:Note {id: 'Dune'})-[r:TAGGED]->(:Tag {name: 'book'}) DELETE r",
        &Params::new(),
    );
    let text = f.read("Dune.md");
    assert!(!text.contains("- book"), "{text}");
    // #scifi is written in the body: refused, nothing written.
    let before = f.read("Dune.md");
    let plan = f.plan(
        "MATCH (:Note {id: 'Dune'})-[r:TAGGED]->(:Tag {name: 'scifi'}) DELETE r",
        &Params::new(),
    );
    assert!(!plan.is_applicable());
    assert!(
        plan.refused[0].reason.contains("body"),
        "{:?}",
        plan.refused
    );
    assert_eq!(f.read("Dune.md"), before);
}

#[test]
fn links_are_appended_unlinked_and_typed() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    // A new link in the body, to a note that does not exist yet.
    f.write(
        "MATCH (n:Note {id: 'Frank Herbert'}) MERGE (m:Missing {name: 'Children of Dune'}) \
         CREATE (n)-[:LINKS_TO {kind: 'link'}]->(m)",
        &Params::new(),
    );
    assert!(
        f.read("Frank Herbert.md")
            .ends_with("[[Children of Dune]]\n")
    );
    // Unlinked on its line: the alias stays as text.
    f.write(
        "MATCH (:Note {id: 'Dune'})-[r:LINKS_TO]->(:Note {id: 'Frank Herbert'}) WHERE r.via IS NULL DELETE r",
        &Params::new(),
    );
    let dune = f.read("Dune.md");
    assert!(dune.contains("See [[Arrakis]] and Frank. #scifi"), "{dune}");
    assert!(dune.contains("author: \"[[Frank Herbert]]\""), "{dune}");
    // A typed relation goes to the property its type declares.
    f.write(
        "MATCH (c:Note {id: 'Claim'}), (d:Note {id: 'Dune'}) CREATE (c)-[:SUPPORTS]->(d)",
        &Params::new(),
    );
    assert!(
        f.read("Claim.md").contains("supports:\n  - \"[[Dune]]\"")
            || f.read("Claim.md").contains("[[Dune]]")
    );
    assert_eq!(
        f.count("MATCH (:Note {id: 'Claim'})-[r:SUPPORTS {via: 'supports'}]->(:Note {id: 'Dune'}) RETURN count(r)"),
        1
    );
    // And comes out of it.
    f.write(
        "MATCH (:Note {id: 'Claim'})-[r:SUPPORTS]->() DELETE r",
        &Params::new(),
    );
    assert!(!f.read("Claim.md").contains("[[Dune]]"));
}

#[test]
fn notes_are_created_renamed_and_trashed() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    let plan = f.write(
        "CREATE (n:Note {id: 'Ideas/Spice', title: 'Spice', tags: ['idea'], body: $body})",
        &params! { "body" => "The spice must flow." },
    );
    assert_eq!(plan.summary(), "1 new note(s)");
    let text = f.read("Ideas/Spice.md");
    assert!(
        text.contains("title: Spice") && text.contains("- idea"),
        "{text}"
    );
    assert!(text.ends_with("The spice must flow.\n"), "{text}");

    // A rename keeps every link reaching it (here by file name, so no
    // note needs a rewrite).
    let plan = f.write(
        "MATCH (n:Note {id: 'Frank Herbert'}) SET n.id = 'People/Frank Herbert'",
        &Params::new(),
    );
    assert_eq!(plan.summary(), "1 rename(s)");
    assert!(f.root.join("People/Frank Herbert.md").exists());
    assert_eq!(
        f.count("MATCH (:Note {id: 'Dune'})-[:LINKS_TO]->(:Note {id: 'People/Frank Herbert'}) RETURN count(*)"),
        2
    );

    // A delete goes to the trash, and says who links to it.
    let plan = f.write(
        "MATCH (n:Note {id: 'Dune'}) DETACH DELETE n",
        &Params::new(),
    );
    assert!(
        plan.notices
            .iter()
            .any(|n| n.contains("People/Frank Herbert")),
        "{:?}",
        plan.notices
    );
    assert!(!f.root.join("Dune.md").exists());
    assert!(f.root.join(".trash/Dune.md").exists());
}

#[test]
fn headings_and_tasks_are_written_where_they_are() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    // A heading renamed: the link to it follows.
    f.write(
        "MATCH (h:Heading {id: 'Dune#Plot'}) SET h.text = 'Story'",
        &Params::new(),
    );
    assert!(f.read("Dune.md").contains("## Story\n"));
    assert!(f.read("Frank Herbert.md").contains("[[Dune#Story]]"));
    // Its level.
    f.write(
        "MATCH (h:Heading {id: 'Dune#Story'}) SET h.level = 3",
        &Params::new(),
    );
    assert!(f.read("Dune.md").contains("\n### Story\n"));
    // A new section.
    f.write(
        "MATCH (n:Note {id: 'Frank Herbert'}) CREATE (n)-[:HAS_HEADING]->(:Heading {text: 'Books', level: 2})",
        &Params::new(),
    );
    assert!(f.read("Frank Herbert.md").ends_with("\n\n## Books\n"));
    // A task done.
    f.write(
        "MATCH (:Note {id: 'Dune'})-[:HAS_TASK]->(t:Task) SET t.status = 'done'",
        &Params::new(),
    );
    assert!(f.read("Dune.md").contains("- [x] reread"));
}

#[test]
fn writes_that_do_not_round_trip_are_refused_and_write_nothing() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    for (cypher, why) in [
        ("MATCH (n:Note) SET n.word_count = 0", "derives"),
        ("MATCH (n:Note {id: 'Dune'}) SET n:Favourite", "labels"),
        (
            "MATCH (n:Note {id: 'Dune'}) SET n = {id: 'Dune'}",
            "wholesale",
        ),
        ("CREATE (:Tag {name: 'lonely'})", "end of a tag"),
        (
            "MATCH (:Note {id: 'Dune'})-[r:HAS_TASK]->() DELETE r",
            "derived",
        ),
        (
            "MATCH (n:Note {id: 'Dune'}) SET n.id = 'Dune 2', n.p_rating = 1",
            "write of its own",
        ),
        (
            "MATCH (n:Note {id: 'Dune'}) SET n.p_x = 1 CREATE (:Entity {key: 'person:x', kind: 'person', name: 'x'})",
            "split",
        ),
    ] {
        let plan = f.plan(cypher, &Params::new());
        assert!(!plan.is_applicable(), "{cypher}");
        assert!(
            plan.refused.iter().any(|r| r.reason.contains(why)),
            "{cypher}: {:?}",
            plan.refused
        );
        f.untouched();
    }
    // The graph was rolled back every time.
    assert_eq!(
        f.count("MATCH (n:Note) WHERE n.word_count = 0 RETURN count(n)"),
        0
    );
    assert_eq!(f.count("MATCH (t:Tag {name: 'lonely'}) RETURN count(t)"), 0);
    assert_eq!(
        f.count("MATCH (n) WHERE n.`__keys` IS NOT NULL RETURN count(n)"),
        0
    );
}

#[test]
fn working_memory_alone_commits_to_the_graph() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    let plan = f.plan(
        "CREATE (:Entity {key: 'person:paul', kind: 'person', name: 'Paul'})",
        &Params::new(),
    );
    assert!(plan.graph_only && plan.refused.is_empty());
    // The dry run wrote nothing: the caller commits it.
    assert_eq!(f.count("MATCH (e:Entity) RETURN count(e)"), 0);
}

#[test]
fn a_graph_behind_its_files_is_refused() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    fs::write(f.root.join("Dune.md"), format!("{DUNE}\nMore.\n")).unwrap();
    let plan = f.plan(
        "MATCH (n:Note {id: 'Dune'}) SET n.p_rating = 1",
        &Params::new(),
    );
    assert!(!plan.is_applicable());
    assert!(
        plan.refused.iter().any(|r| r.reason.contains("behind")),
        "{:?}",
        plan.refused
    );
}

#[test]
fn bookkeeping_names_and_scripts_are_refused_before_running() {
    if !relate_available() {
        return;
    }
    let f = Fixture::new();
    let scan = f.vault().scan().unwrap();
    for cypher in [
        "MATCH (n) REMOVE n.`__keys`",
        "MATCH (n) SET n.x = 1; MATCH (m) DELETE m",
        ".commit",
    ] {
        assert!(
            plan_write(
                &f.vault(),
                &scan.notes,
                &scan.files,
                &f.relate,
                cypher,
                &Params::new()
            )
            .is_err(),
            "{cypher}"
        );
    }
}
