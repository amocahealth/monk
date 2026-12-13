//! Claude Code as the agent (docs/adr/0028-claude-code-provider.md): the
//! `claude` program the user installed, under its own sign-in (a Claude
//! subscription, or whatever `claude auth status` reports). Monk never
//! reads its credentials; it runs `claude -p` and reads the answer back
//! as `stream-json`.
//!
//! Claude Code gets no tools of its own (`--tools ""`) and no MCP server
//! but Monk's (`--strict-mcp-config`): the same tools `monk mcp` serves,
//! whose writes only queue a proposal in `.monk/agent/pending/` for the
//! user to review. So nothing reaches the vault without the user, as with
//! Monk's own loop.
//!
//! Each question is one `claude -p` run; a follow-up resumes the same
//! Claude Code session (`--resume`).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use monk_core::AgentConfig;
use serde_json::{Value, json};

use crate::{AgentError, Display, Ending};

/// The program's name.
pub const PROGRAM: &str = "claude";

/// The name Monk's MCP server goes by: its tools are `mcp__monk__*`.
pub const SERVER: &str = "monk";

const TOOL_PREFIX: &str = "mcp__monk__";

/// Added to Claude Code's system prompt.
const APPEND: &str = "You are answering inside Monk, the user's Markdown notes app. The \
vault is reachable only through the monk tools: search before answering, and read a note \
before quoting it. propose_edit, create_note, create_report and remember never write: each queues a \
proposal that the user reviews in Monk right after your answer. Say so, and never claim a \
change was made. For a question about counts or trends, call vault_schema, check a view \
with run_view, and put it in the answer as a ```base or ```chart block, which Monk renders \
live; never state a number no tool returned.";

/// How Claude Code starts Monk's MCP server (stdio).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCommand {
    /// The program: `monk-app` or `monk`.
    pub program: PathBuf,
    /// Its arguments, naming the vault.
    pub args: Vec<String>,
}

/// Where `name` is installed: `PATH`, then the folders its installers
/// use, which a desktop app started from a launcher may not have on
/// `PATH`.
pub fn find(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(h) = &home {
        for d in [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin"] {
            dirs.push(h.join(d));
        }
    }
    dirs.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd"]
            .iter()
            .map(|e| format!("{name}.{e}"))
            .collect()
    } else {
        vec![name.to_owned()]
    };
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// Claude Code, installed and signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The `claude` program.
    pub program: PathBuf,
    /// How it is signed in, in words: "your Claude subscription (claude.ai)".
    pub sign_in: String,
}

/// Whether Claude Code is installed and signed in. Runs `claude auth
/// status`: call it off the UI thread.
pub fn status() -> Result<Status, String> {
    let program = find(PROGRAM).ok_or_else(|| {
        "Claude Code is not installed on this machine (claude.com/claude-code)".to_owned()
    })?;
    status_of(&program)
}

/// [`status`] for the program at `program`.
pub fn status_of(program: &Path) -> Result<Status, String> {
    let out = monk_core::process::no_console(&mut Command::new(program))
        .args(["auth", "status"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", program.display()))?;
    let sign_in = sign_in(&String::from_utf8_lossy(&out.stdout))?;
    Ok(Status {
        program: program.to_path_buf(),
        sign_in,
    })
}

/// `claude auth status`'s JSON, as words. Only the sign-in method is
/// kept: the account's email stays out of the app.
fn sign_in(out: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(out.trim()).map_err(|_| {
        "`claude auth status` gave an answer Monk does not understand; update Claude Code"
            .to_owned()
    })?;
    if v["loggedIn"].as_bool() != Some(true) {
        return Err("Claude Code is not signed in: run `claude auth login`".into());
    }
    Ok(match v["authMethod"].as_str() {
        Some("claude.ai") => "your Claude subscription (claude.ai)".into(),
        Some(m) if !m.is_empty() => m.to_owned(),
        _ => "its own sign-in".into(),
    })
}

/// The arguments that keep Claude Code to Monk's tools: no tools of its
/// own (no file edits, no shell), no MCP server but Monk's, whose writes
/// only queue proposals, and anything else refused without asking. Used
/// by each `claude -p` run and by the "Claude Code (reviewed)" terminal
/// (docs/terminal.md).
pub fn reviewed_args(mcp: &McpCommand) -> Vec<String> {
    let config = json!({"mcpServers": {SERVER: {
        "type": "stdio",
        "command": mcp.program.to_string_lossy(),
        "args": mcp.args,
    }}});
    [
        "--mcp-config",
        &config.to_string(),
        "--strict-mcp-config",
        // None of Claude Code's own tools: no file edits, no shell.
        "--tools",
        "",
        "--allowedTools",
        &format!("mcp__{SERVER}"),
        // Anything not allowed above is refused, never asked about.
        "--permission-mode",
        "dontAsk",
        "--append-system-prompt",
        APPEND,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// A conversation with Claude Code over the vault.
pub struct ClaudeCode {
    program: PathBuf,
    mcp: McpCommand,
    cwd: PathBuf,
    model: Option<String>,
    effort: String,
    session: Option<String>,
}

impl ClaudeCode {
    /// A conversation run by `program` in `cwd` (the vault), with Monk's
    /// tools from `mcp`. `cfg`'s model is used if it names a Claude model,
    /// else Claude Code's own default; its effort always.
    pub fn new(program: PathBuf, mcp: McpCommand, cwd: PathBuf, cfg: &AgentConfig) -> ClaudeCode {
        let model = cfg.model.trim();
        ClaudeCode {
            program,
            mcp,
            cwd,
            model: model.starts_with("claude").then(|| model.to_owned()),
            effort: cfg.effort.clone(),
            session: None,
        }
    }

    /// Forget the conversation: the next question starts a new one.
    pub fn reset(&mut self) {
        self.session = None;
    }

    /// Claude Code's session id, once a question was asked.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// The arguments of the next run.
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = [
            "--print",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--disable-slash-commands",
        ]
        .map(str::to_owned)
        .to_vec();
        a.extend(reviewed_args(&self.mcp));
        if let Some(m) = &self.model {
            a.extend(["--model".into(), m.clone()]);
        }
        if !self.effort.trim().is_empty() {
            a.extend(["--effort".into(), self.effort.clone()]);
        }
        if let Some(s) = &self.session {
            a.extend(["--resume".into(), s.clone()]);
        }
        a
    }

    /// Ask `question`; what Claude Code does goes to `show` as it happens.
    pub fn ask(&mut self, question: &str, show: &mut dyn Display) -> Result<Ending, AgentError> {
        let mut child = monk_core::process::no_console(&mut Command::new(&self.program))
            .args(self.args())
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                AgentError::ClaudeCode(format!("cannot run {}: {e}", self.program.display()))
            })?;
        // The question goes on stdin: no length limit, and never read as a flag.
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(question.as_bytes())?;
        }
        let stderr = child.stderr.take().map(|mut e| {
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = e.read_to_string(&mut s);
                s
            })
        });
        let mut stream = Stream::default();
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).lines() {
                stream.line(&line?, show);
            }
        }
        let exit = child.wait()?;
        let stderr = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
        if let Some(id) = stream.session.take() {
            self.session = Some(id);
        }
        stream.result.unwrap_or_else(|| {
            let why = stderr.trim();
            let why = if why.is_empty() {
                format!("it stopped ({exit}) without an answer")
            } else {
                last_lines(why, 5)
            };
            Err(AgentError::ClaudeCode(why))
        })
    }
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// What one run's `stream-json` said so far.
#[derive(Default)]
struct Stream {
    session: Option<String>,
    /// Tool call ids and their (short) names.
    tools: HashMap<String, String>,
    /// Text came as deltas, so whole messages' text is not shown again.
    streamed: bool,
    result: Option<Result<Ending, AgentError>>,
}

impl Stream {
    fn line(&mut self, line: &str, show: &mut dyn Display) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if let Some(id) = v["session_id"].as_str() {
            self.session = Some(id.to_owned());
        }
        match v["type"].as_str() {
            Some("stream_event") => {
                let e = &v["event"];
                if e["type"] != "content_block_delta" {
                    return;
                }
                let d = &e["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => {
                        self.streamed = true;
                        show.text(d["text"].as_str().unwrap_or_default());
                    }
                    Some("thinking_delta") => {
                        let t = d["thinking"].as_str().unwrap_or_default();
                        if !t.is_empty() {
                            show.thinking(t);
                        }
                    }
                    _ => {}
                }
            }
            Some("assistant") => {
                for c in content(&v) {
                    match c["type"].as_str() {
                        Some("tool_use") => {
                            let name = c["name"].as_str().unwrap_or_default();
                            let name = name.strip_prefix(TOOL_PREFIX).unwrap_or(name);
                            if let Some(id) = c["id"].as_str() {
                                self.tools.insert(id.to_owned(), name.to_owned());
                            }
                            show.tool(name, &c["input"]);
                        }
                        Some("text") if !self.streamed => {
                            show.text(c["text"].as_str().unwrap_or_default());
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                for c in content(&v) {
                    if c["type"] == "tool_result" {
                        let id = c["tool_use_id"].as_str().unwrap_or_default();
                        let name = self.tools.get(id).map_or("tool", String::as_str);
                        show.tool_done(name, c["is_error"].as_bool() != Some(true));
                    }
                }
            }
            Some("result") => self.result = Some(ending(&v)),
            _ => {}
        }
    }
}

fn content(v: &Value) -> &[Value] {
    v["message"]["content"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

/// A `result` message as an [`Ending`], or the error it reports.
fn ending(v: &Value) -> Result<Ending, AgentError> {
    let said = || {
        v["result"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| {
                v["errors"].as_array().map(|e| {
                    e.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("; ")
                })
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "the run failed".to_owned())
    };
    match v["subtype"].as_str() {
        Some("error_max_turns") => Ok(Ending::OutOfSteps),
        Some("success") if v["is_error"].as_bool() != Some(true) => {
            Ok(match v["stop_reason"].as_str() {
                Some("refusal") => Ending::Refused { category: None },
                Some("max_tokens") => Ending::Truncated,
                _ => Ending::Answered,
            })
        }
        _ => Err(AgentError::ClaudeCode(said())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Events;

    /// What the panel would have been told.
    #[derive(Default)]
    struct Log(Vec<String>);
    impl Events for Log {
        fn text(&mut self, t: &str) {
            self.0.push(format!("text:{t}"));
        }
        fn thinking(&mut self, t: &str) {
            self.0.push(format!("thinking:{t}"));
        }
    }
    impl Display for Log {
        fn tool(&mut self, name: &str, input: &Value) {
            self.0.push(format!("tool:{name}:{input}"));
        }
        fn tool_done(&mut self, name: &str, ok: bool) {
            self.0.push(format!("done:{name}:{ok}"));
        }
    }

    /// A run as Claude Code 2.1 writes it, trimmed.
    const RUN: &str = r#"{"type":"system","subtype":"init","session_id":"s-1","tools":["mcp__monk__search_notes"]}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}},"session_id":"s-1"}
{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"mcp__monk__search_notes","input":{"query":"graph"}}]},"session_id":"s-1"}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"4 note(s) match"}]}]},"session_id":"s-1"}
not json
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"See "}},"session_id":"s-1"}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"[[Knowledge Graph]]."}},"session_id":"s-1"}
{"type":"assistant","message":{"content":[{"type":"text","text":"See [[Knowledge Graph]]."}]},"session_id":"s-1"}
{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"See [[Knowledge Graph]].","session_id":"s-1"}"#;

    fn run(lines: &str) -> (Log, Stream) {
        let mut log = Log::default();
        let mut s = Stream::default();
        for l in lines.lines() {
            s.line(l, &mut log);
        }
        (log, s)
    }

    #[test]
    fn a_run_becomes_panel_events() {
        let (log, s) = run(RUN);
        assert_eq!(
            log.0,
            [
                r#"tool:search_notes:{"query":"graph"}"#,
                "done:search_notes:true",
                "text:See ",
                "text:[[Knowledge Graph]].",
            ]
        );
        assert_eq!(s.session.as_deref(), Some("s-1"));
        assert_eq!(s.result.unwrap().unwrap(), Ending::Answered);
    }

    #[test]
    fn whole_messages_are_shown_when_nothing_streamed() {
        let (log, _) = run(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Hi"}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"x","is_error":true}]}}"#,
        );
        assert_eq!(log.0, ["text:Hi", "done:tool:false"]);
    }

    #[test]
    fn endings_and_errors() {
        let end = |s: &str| ending(&serde_json::from_str(s).unwrap());
        assert_eq!(
            end(r#"{"subtype":"success","stop_reason":"refusal"}"#).unwrap(),
            Ending::Refused { category: None }
        );
        assert_eq!(
            end(r#"{"subtype":"success","stop_reason":"max_tokens"}"#).unwrap(),
            Ending::Truncated
        );
        assert_eq!(
            end(r#"{"subtype":"error_max_turns"}"#).unwrap(),
            Ending::OutOfSteps
        );
        let e = end(
            r#"{"subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#,
        )
        .unwrap_err();
        assert!(e.to_string().contains("Please run /login"), "{e}");
        let e = end(r#"{"subtype":"error_during_execution","errors":["boom"]}"#).unwrap_err();
        assert_eq!(e.to_string(), "Claude Code: boom");
    }

    #[test]
    fn the_sign_in_never_keeps_the_email() {
        let ok = sign_in(r#"{"loggedIn":true,"authMethod":"claude.ai","email":"a@b.c"}"#).unwrap();
        assert_eq!(ok, "your Claude subscription (claude.ai)");
        assert!(
            sign_in(r#"{"loggedIn":false}"#)
                .unwrap_err()
                .contains("claude auth login")
        );
        assert!(sign_in("Usage: claude").is_err());
    }

    fn agent(model: &str) -> ClaudeCode {
        ClaudeCode::new(
            PathBuf::from("claude"),
            McpCommand {
                program: PathBuf::from("/opt/monk-app"),
                args: vec!["--mcp".into(), "/v".into()],
            },
            PathBuf::from("/v"),
            &AgentConfig {
                model: model.into(),
                ..AgentConfig::default()
            },
        )
    }

    #[test]
    fn claude_code_gets_only_monks_tools() {
        let a = agent("claude-opus-5-5").args();
        let after = |flag: &str| {
            let i = a.iter().position(|x| x == flag).unwrap();
            a[i + 1].clone()
        };
        assert_eq!(after("--tools"), "");
        assert_eq!(after("--allowedTools"), "mcp__monk");
        assert_eq!(after("--permission-mode"), "dontAsk");
        assert!(a.contains(&"--strict-mcp-config".to_owned()));
        let mcp: Value = serde_json::from_str(&after("--mcp-config")).unwrap();
        assert_eq!(mcp["mcpServers"]["monk"]["command"], "/opt/monk-app");
        assert_eq!(mcp["mcpServers"]["monk"]["args"], json!(["--mcp", "/v"]));
        assert_eq!(after("--model"), "claude-opus-5-5");
        assert_eq!(after("--effort"), "high");
        assert!(!a.contains(&"--resume".to_owned()));
        // A model that is not Claude's is left to Claude Code.
        assert!(!agent("qwen3-8b").args().contains(&"--model".to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn a_question_runs_the_program_and_resumes_its_session() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("run.jsonl");
        std::fs::write(&out, RUN).unwrap();
        // A stand-in for `claude`: keeps its arguments and question, prints a run.
        let fake = dir.path().join("claude");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > args.txt\ncat > question.txt\ncat '{}'\n",
                out.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut a = agent("claude-opus-5-5");
        a.program = fake.clone();
        a.cwd = dir.path().to_path_buf();
        let mut log = Log::default();
        assert_eq!(
            a.ask("-- what links here?", &mut log).unwrap(),
            Ending::Answered
        );
        assert_eq!(a.session(), Some("s-1"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("question.txt")).unwrap(),
            "-- what links here?"
        );
        a.ask("and then?", &mut log).unwrap();
        let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        assert!(args.contains("--resume\ns-1\n"), "{args}");
        a.reset();
        assert!(!a.args().contains(&"--resume".to_owned()));

        // A run that ends without a result reports stderr.
        std::fs::write(&fake, "#!/bin/sh\necho 'Not logged in' >&2\nexit 1\n").unwrap();
        let e = a.ask("q", &mut log).unwrap_err();
        assert_eq!(e.to_string(), "Claude Code: Not logged in");
    }
}
