//! One real question to the Claude API. Ignored by default: run with
//! credentials (`ant auth login`, or ANTHROPIC_API_KEY) and
//! `cargo test -p monk-agent --test live -- --ignored`.

use std::fs;

use monk_agent::{Agent, Client, Credentials, Display, Ending, Events, RejectAll, Tools};
use monk_core::AgentConfig;
use monk_graph::{Relate, index_vault};
use monk_vault::Vault;

struct Print;
impl Events for Print {
    fn text(&mut self, t: &str) {
        print!("{t}");
    }
}
impl Display for Print {}

#[test]
#[ignore = "calls the Claude API"]
fn answers_with_a_citation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    fs::create_dir_all(root.join(".monk")).unwrap();
    fs::write(root.join("Decisions.md"), "# Decisions\n\n## Database\nWe chose Relate for the harness graph because it is embedded.\n").unwrap();
    let vault = Vault::open(&root).unwrap();
    let graph = Relate::new("relate", root.join(".monk/graph"));
    index_vault(&vault, &graph, 0).unwrap();
    let client = Client::new(Credentials::resolve().unwrap(), None).unwrap();
    let tools = Tools::new(Vault::open(&root).unwrap(), graph.clone(), 10, 50, None);
    let config = AgentConfig {
        effort: "low".into(),
        ..AgentConfig::default()
    };
    let mut agent = Agent::new(
        client,
        config,
        tools,
        graph,
        Box::new(RejectAll("test".into())),
    );
    let mut s = agent.start("live").unwrap();
    let turn = agent
        .ask(
            &mut s,
            "What did I decide about the database, and where?",
            &mut Print,
        )
        .unwrap();
    assert_eq!(turn.ending, Ending::Answered);
    assert!(turn.text.contains("Relate"), "{}", turn.text);
    assert!(
        turn.text.contains("[[Decisions"),
        "cites the note: {}",
        turn.text
    );
}
