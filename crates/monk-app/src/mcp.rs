//! Monk's agent tools for an agent the app runs but does not drive itself:
//! Claude Code (docs/adr/0028). The app binary serves them over MCP on
//! stdio when started as `monk-app --mcp VAULT`, as `monk mcp` does, so the
//! app needs no `monk` program on `PATH`. Read tools answer at once; write
//! tools queue a proposal in `.monk/agent/pending/`, which the chat panel
//! reviews after the answer.

use std::path::Path;
use std::time::Duration;

use monk_agent::Tools;
use monk_agent::claude_code::McpCommand;
use monk_core::Config;
use monk_graph::Relate;
use monk_vault::Vault;

use crate::AppError;

/// The flag that makes the app binary an MCP server for the vault after it.
pub const FLAG: &str = "--mcp";

/// The agent's tools, as `monk ask` builds them: the vault, the graph,
/// long-term memory and semantic search when they are set up.
pub fn tools(root: &Path, relate: &Relate, cfg: &Config) -> Result<Tools, AppError> {
    let vault = Vault::open(root)?;
    let memory = cfg
        .neo4j
        .enabled
        .then(|| monk_memory::Neo4jEnv::load(&cfg.neo4j_env_path(root)).ok())
        .flatten()
        .filter(|env| env.check_local(cfg.memory.allow_remote).is_ok())
        .and_then(|env| {
            monk_memory::QueryApi::new(&env, Duration::from_secs(cfg.memory.timeout_secs)).ok()
        });
    let mut tools = Tools::new(
        vault,
        relate.clone(),
        cfg.agent.query_timeout_secs,
        cfg.agent.query_rows,
        memory,
    );
    if let Ok(embedder) = monk_embed::open(&cfg.embed, root) {
        tools = tools.with_embedder(embedder);
    }
    Ok(tools)
}

/// How an agent starts this binary as the MCP server of the vault at `root`.
pub fn command(root: &Path) -> Result<McpCommand, AppError> {
    Ok(McpCommand {
        program: std::env::current_exe()
            .map_err(|e| AppError::Invalid(format!("cannot find the app's program: {e}")))?,
        args: vec![FLAG.to_owned(), root.to_string_lossy().into_owned()],
    })
}

/// Serve the tools of the vault at `root` on stdin and stdout until the
/// client closes. Only protocol messages go to stdout. The graph is the
/// one the app keeps up to date (through its `relate serve` when one runs).
pub fn serve(root: &Path) -> Result<(), AppError> {
    let cfg = Config::load(root)?;
    let relate = Relate::new(&cfg.graph.relate_bin, cfg.graph_path(root));
    relate
        .version()
        .map_err(|_| AppError::Invalid("the agent's tools need the `relate` program".into()))?;
    let tools = tools(root, &relate, &cfg)?;
    // Before each call: forget the cached scan, so reads see the vault as it is now.
    let refresh = |t: &mut Tools| t.refresh();
    monk_agent::mcp::Server::new(tools, Box::new(refresh))
        .run(std::io::stdin().lock(), std::io::stdout().lock())
        .map_err(|e| AppError::Invalid(e.to_string()))
}
