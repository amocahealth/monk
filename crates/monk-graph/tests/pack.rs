//! Composable packs against a real `relate` (skipped without it): every
//! pack in `examples/relate` builds and keeps the contract, the composed
//! queries answer, and composing is order-independent, closed and
//! idempotent, keeps typed values, and reports conflicts and missing
//! requirements.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use monk_graph::pack::{self, ComposeOptions, PackError, Prefer};
use monk_graph::{Params, Relate, params};
use serde_json::Value;

const PACKS: &[&str] = &[
    "mission-core",
    "story-craft",
    "novel",
    "screenplay",
    "math-foundations",
    "quantum-physics",
    "university-program",
];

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

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/relate")
}

fn bin() -> &'static Path {
    Path::new("relate")
}

fn build(name: &str, dir: &Path) -> PathBuf {
    let out = dir.join(format!("{name}.rl"));
    pack::build(bin(), &examples().join(name), &out, false)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    out
}

fn compose(inputs: &[&Path], out: &Path, name: &str) {
    let inputs: Vec<PathBuf> = inputs.iter().map(|p| p.to_path_buf()).collect();
    let plan = pack::plan_compose(bin(), &inputs, Prefer::Last).unwrap();
    let opts = ComposeOptions {
        name: name.into(),
        version: "1".into(),
        description: String::new(),
        force: false,
    };
    pack::compose_bundle(bin(), &plan, out, &opts).unwrap();
}

/// Every node but `:Pack` and every relationship, as sorted text: what a
/// store holds, for comparing two of them.
fn dump(path: &Path) -> Vec<String> {
    let r = Relate::new(bin(), path).read_only();
    let mut out: Vec<String> = r
        .query(
            "MATCH (n) WHERE NOT n:Pack RETURN n.key AS k, labels(n) AS l, properties(n) AS p",
            &Params::new(),
        )
        .unwrap()
        .into_iter()
        .map(|row| {
            let mut labels: Vec<String> = row["l"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect();
            labels.sort();
            format!("{} {labels:?} {}", row["k"], sorted(&row["p"]))
        })
        .collect();
    out.extend(
        r.query(
            "MATCH (a)-[e]->(b) WHERE NOT a:Pack RETURN a.key AS a, type(e) AS t, b.key AS b, properties(e) AS p",
            &Params::new(),
        )
        .unwrap()
        .into_iter()
        .map(|row| format!("{} -{}-> {} {}", row["a"], row["t"], row["b"], sorted(&row["p"]))),
    );
    out.sort();
    out
}

fn sorted(v: &Value) -> String {
    let map: std::collections::BTreeMap<_, _> = v.as_object().unwrap().iter().collect();
    serde_json::to_string(&map).unwrap()
}

/// A small pack from source text, in `dir/<name>/`.
fn source(dir: &Path, name: &str, requires: &[&str], schema: &str, data: &str) -> PathBuf {
    let d = dir.join(name);
    fs::create_dir_all(&d).unwrap();
    let requires: Vec<String> = requires.iter().map(|r| format!("{r:?}")).collect();
    fs::write(
        d.join("pack.toml"),
        format!(
            "name = {name:?}\nversion = \"1.0\"\nrequires = [{}]\n",
            requires.join(", ")
        ),
    )
    .unwrap();
    fs::write(d.join("schema.cypher"), schema).unwrap();
    fs::write(d.join("data.cypher"), data).unwrap();
    d
}

const CONCEPT_SCHEMA: &str =
    "CREATE CONSTRAINT entity_key IF NOT EXISTS FOR (n:Entity) REQUIRE n.key IS UNIQUE;";

#[test]
fn every_example_pack_builds_and_the_composed_queries_answer() {
    if !relate_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let built: Vec<PathBuf> = PACKS.iter().map(|p| build(p, tmp.path())).collect();
    for path in &built {
        let report = pack::check(&Relate::new(bin(), path).read_only()).unwrap();
        assert!(
            report.errors.is_empty(),
            "{}: {:?}",
            path.display(),
            report.errors
        );
        assert_eq!(report.packs.len(), 1);
    }
    // Inputs given in an order that ignores `requires`: compose sorts them.
    let mut inputs: Vec<PathBuf> = built.iter().skip(1).cloned().collect();
    inputs.reverse();
    let plan = pack::plan_compose(bin(), &inputs, Prefer::Last).unwrap();
    let order: Vec<&str> = plan.inputs.iter().map(|i| i.name.as_str()).collect();
    let pos = |n: &str| order.iter().position(|o| *o == n).unwrap();
    assert!(pos("math-foundations") < pos("quantum-physics"));
    assert!(pos("quantum-physics") < pos("university-program"));
    assert!(pos("story-craft") < pos("novel"));
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    assert!(plan.shared_nodes > 0);

    let all = tmp.path().join("all.rl");
    let opts = ComposeOptions {
        name: "all".into(),
        version: "1".into(),
        description: "every example".into(),
        force: false,
    };
    let own = pack::compose_bundle(bin(), &plan, &all, &opts).unwrap();
    assert_eq!(own.composed_of.len(), 6);
    let relate = Relate::new(bin(), &all).read_only();
    let report = pack::check(&relate).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.nodes, plan.nodes.len());
    assert_eq!(report.edges, plan.edges.len());
    assert_eq!(report.packs.len(), 7, "six packs and the composed one");

    // A prerequisite path that starts in quantum-physics and ends in
    // math-foundations exists only in the composition.
    let path = relate
        .query(
            "MATCH p = (:Concept {key: $q})-[:REQUIRES*]->(:Concept {key: $s}) \
             RETURN [n IN nodes(p) | n.packs] AS packs LIMIT 1",
            &params! { "q" => "concept:qubit", "s" => "concept:set" },
        )
        .unwrap();
    assert_eq!(path.len(), 1);
    let quantum = Relate::new(bin(), &built[5]).read_only();
    let alone = quantum
        .query(
            "MATCH p = (:Concept {key: $q})-[:REQUIRES*]->(:Concept {key: $s}) RETURN count(p) AS n",
            &params! { "q" => "concept:qubit", "s" => "concept:set" },
        )
        .unwrap();
    assert_eq!(
        alone[0]["n"], 0,
        "quantum-physics alone does not reach sets"
    );

    // Every query in queries/composed.cypher returns rows.
    let text = fs::read_to_string(examples().join("queries/composed.cypher")).unwrap();
    let queries = pack::split_statements(&text).unwrap();
    assert!(queries.len() >= 8);
    for q in &queries {
        let rows = relate
            .query(q, &Params::new())
            .unwrap_or_else(|e| panic!("{q}\n{e}"));
        assert!(!rows.is_empty(), "no rows:\n{q}");
    }
}

#[test]
fn composing_is_order_independent_closed_and_idempotent() {
    if !relate_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let math = build("math-foundations", d);
    let quantum = build("quantum-physics", d);
    let program = build("university-program", d);

    let ab = d.join("ab.rl");
    let ba = d.join("ba.rl");
    compose(&[&math, &quantum], &ab, "ab");
    compose(&[&quantum, &math], &ba, "ba");
    assert_eq!(dump(&ab), dump(&ba), "order of inputs changes nothing");

    let abc = d.join("abc.rl");
    let ab_c = d.join("ab-c.rl");
    compose(&[&math, &quantum, &program], &abc, "abc");
    compose(&[&ab, &program], &ab_c, "ab-c");
    assert_eq!(dump(&abc), dump(&ab_c), "a composed pack is a valid input");

    let twice = d.join("twice.rl");
    compose(&[&math, &math], &twice, "twice");
    assert_eq!(
        dump(&twice),
        dump(&math),
        "composing a pack with itself changes nothing"
    );

    // Writing a plan into a store that already holds it changes nothing.
    let plan = pack::plan_compose(bin(), std::slice::from_ref(&math), Prefer::Last).unwrap();
    let store = d.join("store");
    let relate = Relate::new(bin(), &store);
    pack::write_plan(&relate, &plan, &[]).unwrap();
    pack::write_plan(&relate, &plan, &[]).unwrap();
    assert_eq!(dump(&store), dump(&math));
}

#[test]
fn conflicts_missing_requirements_and_broken_packs_are_reported() {
    if !relate_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let math = build("math-foundations", d);
    let quantum = build("quantum-physics", d);

    // quantum-physics without math-foundations.
    let e = pack::plan_compose(bin(), std::slice::from_ref(&quantum), Prefer::Last).unwrap_err();
    assert!(
        matches!(&e, PackError::Missing { requires, .. } if requires == "math-foundations@>=1"),
        "{e}"
    );

    // A pack that names `concept:set` differently.
    let src = source(
        d,
        "renamer",
        &[],
        CONCEPT_SCHEMA,
        "MERGE (n:Concept:Entity {key: 'concept:set'}) SET n.name = 'Sets';",
    );
    let renamer = d.join("renamer.rl");
    pack::build(bin(), &src, &renamer, false).unwrap();
    let last = pack::plan_compose(bin(), &[math.clone(), renamer.clone()], Prefer::Last).unwrap();
    assert_eq!(last.conflicts.len(), 1, "{:?}", last.conflicts);
    let c = &last.conflicts[0];
    assert_eq!(
        (c.target.as_str(), c.property.as_str()),
        ("concept:set", "name")
    );
    assert_eq!(c.kept, ("renamer".into(), Value::from("Sets")));
    assert_eq!(last.nodes["concept:set"].props["name"].v, "Sets");
    let first = pack::plan_compose(bin(), &[math.clone(), renamer], Prefer::First).unwrap();
    assert_eq!(first.nodes["concept:set"].props["name"].v, "Set");

    // A version too old for what is required.
    let src = source(
        d,
        "needs-new-math",
        &["math-foundations@>=2"],
        CONCEPT_SCHEMA,
        "",
    );
    let needs = d.join("needs.rl");
    pack::build(bin(), &src, &needs, false).unwrap();
    let e = pack::plan_compose(bin(), &[math, needs], Prefer::Last).unwrap_err();
    assert!(e.to_string().contains("only math-foundations@1.0"), "{e}");

    // A node no constraint keys, a dot-command, a schema that is not
    // idempotent, and an existing output: all refused, nothing written.
    let src = source(d, "unkeyed", &[], "", "CREATE (:Loose {key: 'loose:a'});");
    let out = d.join("unkeyed.rl");
    let e = pack::build(bin(), &src, &out, false).unwrap_err();
    assert!(matches!(e, PackError::Contract(_)), "{e}");
    assert!(!out.exists());
    let src = source(
        d,
        "dotted",
        &[],
        CONCEPT_SCHEMA,
        "CREATE (:Entity {key: 'a:b'});\n.commit\n",
    );
    let e = pack::build(bin(), &src, &d.join("dotted.rl"), false).unwrap_err();
    assert!(matches!(e, PackError::Source { .. }), "{e}");
    let src = source(
        d,
        "strict",
        &[],
        "CREATE CONSTRAINT k FOR (n:Entity) REQUIRE n.key IS UNIQUE;",
        "",
    );
    let e = pack::build(bin(), &src, &d.join("strict.rl"), false).unwrap_err();
    assert!(e.to_string().contains("IF NOT EXISTS"), "{e}");
    let e = pack::build(bin(), &examples().join("story-craft"), &quantum, false).unwrap_err();
    assert!(matches!(e, PackError::Exists(_)), "{e}");
}

#[test]
fn typed_values_survive_composition() {
    if !relate_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let src = source(
        d,
        "typed",
        &[],
        CONCEPT_SCHEMA,
        "CREATE (n:Entity {key: 'thing:a', day: date('2026-01-02'), at: datetime('2026-01-02T03:04:05Z'), \
         span: duration('P1D'), where: point({x: 1.0, y: 2.0}), v: vector([0.5, 0.25], 2, FLOAT32), \
         tags: ['x', 'y'], n: 3, f: 1.5});\
         \nMATCH (n:Entity {key: 'thing:a'}) CREATE (n)-[:SEEN {on: date('2026-02-03')}]->(n);",
    );
    let typed = d.join("typed.rl");
    pack::build(bin(), &src, &typed, false).unwrap();
    let out = d.join("out.rl");
    compose(&[&typed], &out, "out");
    let types = |path: &Path| {
        Relate::new(bin(), path)
            .read_only()
            .query(
                "MATCH (n:Entity {key: 'thing:a'})-[e:SEEN]->() \
                 RETURN [k IN keys(n) | k + ' ' + valueType(n[k])] AS n, valueType(e.on) AS e",
                &Params::new(),
            )
            .unwrap()
    };
    let mut before = types(&typed);
    let mut after = types(&out);
    for rows in [&mut before, &mut after] {
        let mut list: Vec<Value> = rows[0]["n"].as_array().unwrap().clone();
        list.sort_by_key(|v| v.to_string());
        rows[0].insert("n".into(), Value::Array(list));
    }
    assert_eq!(before, after);
    assert!(
        after[0]["n"].to_string().contains("VECTOR<FLOAT32"),
        "{after:?}"
    );
    assert_eq!(after[0]["e"], "DATE NOT NULL");
}
