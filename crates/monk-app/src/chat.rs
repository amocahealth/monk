//! The agent in the app's side panel. A worker thread owns the agent
//! (`monk_agent`) and asks it the panel's questions; what the agent does
//! comes back as [`ChatEvent`]s. A write it proposes is shown in the panel
//! and the thread waits for the user's answer: nothing reaches the vault
//! without it, and the decision goes through `monk_agent::approval`, the
//! same path as `monk ask` (logged in `.monk/agent/approvals.jsonl` before
//! anything is written). The same panel reviews the writes `monk mcp`
//! queued, through `monk_agent::pending::review`.
//!
//! With `[agent] provider = "claude-code"` (or `auto`, when Claude Code is
//! signed in on this machine) the worker runs Claude Code instead
//! (`monk_agent::claude_code`), with Monk's MCP tools only: the writes it
//! asks for are queued, and the panel reviews them before the question
//! ends (docs/adr/0028).
//!
//! [`ChatLog`] is the panel's state, built from the events alone, so it
//! is tested without a window.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use monk_agent::approval::{Approver, Decision, Proposal};
use monk_agent::claude_code::{self, ClaudeCode};
use monk_agent::pending::{self, Reviewed};
use monk_agent::{Agent, Client, Display, Ending, Events, Session, Tools};
use monk_core::Config;
use monk_graph::Relate;
use monk_vault::citations::{self, CitationCheck};
use monk_vault::diff::{Hunk, line_diff};
use serde_json::Value;

pub use monk_agent::Credentials;

use crate::App;

/// What the worker reports.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEvent {
    /// Part of the answer.
    Text(String),
    /// Part of the model's summarized thinking.
    Thinking(String),
    /// A tool call started: its name and a short view of its input.
    Tool {
        /// The tool's name.
        name: String,
        /// Its input, shortened.
        input: String,
    },
    /// A tool call finished.
    ToolDone {
        /// The tool's name.
        name: String,
        /// False if the call failed.
        ok: bool,
    },
    /// The safety fallback answered instead of the first model.
    Fallback {
        /// The model that declined.
        from: String,
        /// The model that answered.
        to: String,
    },
    /// A write waits for the user (see [`ChatHandle::decide`]).
    Proposal(ProposalView),
    /// The question is finished.
    Answered {
        /// `answered`, or why the question ended without an answer.
        ending: String,
    },
    /// The question or review failed; the text says why.
    Failed(String),
    /// A queued `monk mcp` write was looked at: its result.
    Reviewed(String),
    /// The settings changed: the next question starts a new conversation
    /// with the new server, model or key. The text says so.
    Reset(String),
    /// The notes and citekeys the answer cites, resolved; a citation that
    /// leads nowhere is listed, never dropped.
    Sources(CitationCheck),
}

/// A proposed write as the panel shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProposalView {
    /// Numbers the proposal for [`ChatHandle::decide`].
    pub id: u64,
    /// `propose_edit`, `create_note` or `remember`.
    pub tool: String,
    /// The file it writes, or `working memory`.
    pub target: String,
    /// Why the agent wants it.
    pub reason: String,
    /// What changes in the file (empty for memory and for a plan).
    pub hunks: Vec<Hunk>,
    /// The note's whole new text, to start an edit from; for memory, what
    /// would be remembered; for a plan of several files, its moves and
    /// diffs as text ([`monk_agent::approval::describe_plan`]).
    pub text: String,
    /// Whether the user can edit `text` before approving: a note edit or a
    /// new note, not memory or a change to several files.
    pub editable: bool,
}

impl ProposalView {
    fn of(id: u64, p: &Proposal) -> ProposalView {
        let (reason, hunks, text) = match p {
            Proposal::Edit { patch, reason } => {
                (reason.clone(), patch.hunks.clone(), patch.new_text.clone())
            }
            Proposal::Create {
                content, reason, ..
            } => (reason.clone(), line_diff("", content), content.clone()),
            Proposal::Remember { record } => {
                let lines: Vec<String> = record
                    .entities
                    .iter()
                    .map(|e| format!("{} ({})", e.name, e.kind))
                    .chain(record.observations.iter().map(|o| o.text.clone()))
                    .collect();
                (String::new(), Vec::new(), lines.join("\n"))
            }
            Proposal::Plan {
                ops,
                patches,
                reason,
                ..
            } => (
                reason.clone(),
                Vec::new(),
                monk_agent::approval::describe_plan(ops, patches),
            ),
        };
        ProposalView {
            id,
            tool: p.tool().to_owned(),
            target: p.target().to_owned(),
            reason,
            hunks,
            text,
            editable: matches!(p, Proposal::Edit { .. } | Proposal::Create { .. }),
        }
    }
}

/// The user's answer to a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Carry it out as proposed.
    Approve,
    /// Approve with this text instead (a note's whole new text).
    Edited(String),
    /// Reject; the reason goes back to the agent.
    Reject(String),
}

impl From<Answer> for Decision {
    fn from(a: Answer) -> Decision {
        match a {
            Answer::Approve => Decision::Approve,
            Answer::Edited(t) => Decision::Edited(t),
            Answer::Reject(r) => Decision::Reject(r),
        }
    }
}

enum Job {
    Ask(String),
    Review,
    NewSession,
    Reload,
}

/// The panel's line to the worker. Dropping it ends the worker (after the
/// question it is on); a proposal still waiting is then rejected.
pub struct ChatHandle {
    jobs: Sender<Job>,
    decisions: Sender<(u64, Answer)>,
}

impl ChatHandle {
    /// Ask a question in the current session.
    pub fn ask(&self, question: &str) -> bool {
        self.jobs.send(Job::Ask(question.to_owned())).is_ok()
    }

    /// Look at the writes `monk mcp` queued, one proposal at a time.
    pub fn review_queue(&self) -> bool {
        self.jobs.send(Job::Review).is_ok()
    }

    /// Forget the conversation; the next question starts a new session.
    pub fn new_session(&self) -> bool {
        self.jobs.send(Job::NewSession).is_ok()
    }

    /// Read the settings again: the agent is made anew, with a new
    /// conversation, before the next question.
    pub fn reload(&self) -> bool {
        self.jobs.send(Job::Reload).is_ok()
    }

    /// Answer proposal `id`.
    pub fn decide(&self, id: u64, answer: Answer) -> bool {
        self.decisions.send((id, answer)).is_ok()
    }
}

/// How the worker reaches the model. Both `None` in the app: the server
/// and credentials come from `[agent]`, as for `monk ask`. Either set means
/// the Messages API, never Claude Code.
#[derive(Debug, Clone, Default)]
pub struct ChatSetup {
    /// Credentials to use instead of `[agent]`'s.
    pub credentials: Option<Credentials>,
    /// Server to use instead of `[agent]`'s.
    pub base_url: Option<String>,
}

type Emit = Arc<dyn Fn(ChatEvent) + Send + Sync>;

/// Asks the panel and waits for its answer.
struct PanelApprover {
    emit: Emit,
    decisions: Arc<Mutex<Receiver<(u64, Answer)>>>,
    next: Arc<AtomicU64>,
}

impl Approver for PanelApprover {
    fn decide(&mut self, proposal: &Proposal) -> Decision {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        (self.emit)(ChatEvent::Proposal(ProposalView::of(id, proposal)));
        let decisions = self.decisions.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match decisions.recv() {
                Ok((i, answer)) if i == id => return answer.into(),
                // An answer to a proposal that is no longer waiting.
                Ok(_) => continue,
                Err(_) => {
                    return Decision::Reject("The app closed before the user decided.".into());
                }
            }
        }
    }
}

impl Clone for PanelApprover {
    fn clone(&self) -> PanelApprover {
        PanelApprover {
            emit: self.emit.clone(),
            decisions: self.decisions.clone(),
            next: self.next.clone(),
        }
    }
}

/// Streams the agent's work to the panel, and keeps the answer's text
/// for the citation check.
struct Relay(Emit, String);

impl Events for Relay {
    fn text(&mut self, text: &str) {
        self.1.push_str(text);
        (self.0)(ChatEvent::Text(text.to_owned()));
    }
    fn thinking(&mut self, text: &str) {
        (self.0)(ChatEvent::Thinking(text.to_owned()));
    }
    fn fallback(&mut self, from: &str, to: &str) {
        (self.0)(ChatEvent::Fallback {
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }
}

impl Display for Relay {
    fn tool(&mut self, name: &str, input: &Value) {
        let mut shown = input.to_string();
        if shown.chars().count() > 160 {
            shown = shown.chars().take(160).collect::<String>() + "…";
        }
        (self.0)(ChatEvent::Tool {
            name: name.to_owned(),
            input: shown,
        });
    }
    fn tool_done(&mut self, name: &str, ok: bool) {
        (self.0)(ChatEvent::ToolDone {
            name: name.to_owned(),
            ok,
        });
    }
}

/// What a missing setup looks like to the user.
const NO_CREDENTIALS: &str = "No Claude credentials. Sign in to Claude Code (`claude auth login`) or save an API key in Settings, AI (or run `ant auth login`, or set ANTHROPIC_API_KEY) and ask again.";

/// What the panel says when SGLang does not answer.
const SGLANG_DOWN: &str =
    "SGLang is not running. Start it in Settings, AI (or set [sglang] autostart), and ask again.";

/// What the panel says when the settings changed under a conversation.
pub const RELOADED: &str = "AI settings changed; the next question starts a new conversation.";

impl App {
    /// Writes `monk mcp` queued and nobody has decided on yet.
    pub fn queued_writes(&self) -> usize {
        pending::list(self.root()).map_or(0, |l| l.len())
    }

    /// Start the agent's worker. `emit` gets every event, from the
    /// worker's thread.
    pub fn start_chat(
        &self,
        setup: ChatSetup,
        emit: impl Fn(ChatEvent) + Send + Sync + 'static,
    ) -> ChatHandle {
        let (jobs, jobs_rx) = mpsc::channel();
        let (decisions, decisions_rx) = mpsc::channel();
        let worker = Worker {
            root: self.root().to_path_buf(),
            relate: self.relate.clone(),
            setup,
            emit: Arc::new(emit),
            decisions: Arc::new(Mutex::new(decisions_rx)),
        };
        thread::spawn(move || worker.run(jobs_rx));
        ChatHandle { jobs, decisions }
    }
}

/// Who answers: Monk's own loop on the Messages API, or Claude Code.
enum Brain {
    Api(Box<Agent>),
    Code(ClaudeCode),
}

/// How a question ended, as the panel says it.
fn ending_words(ending: &Ending) -> String {
    match ending {
        Ending::Answered => "answered".into(),
        Ending::Refused { category } => format!(
            "declined by a safety check{}",
            category
                .as_ref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default()
        ),
        Ending::Truncated => "cut off at the length limit".into(),
        Ending::OutOfSteps => "stopped: too many steps".into(),
    }
}

struct Worker {
    root: PathBuf,
    relate: Option<Relate>,
    setup: ChatSetup,
    emit: Emit,
    decisions: Arc<Mutex<Receiver<(u64, Answer)>>>,
}

impl Worker {
    fn approver(&self, next: &Arc<AtomicU64>) -> PanelApprover {
        PanelApprover {
            emit: self.emit.clone(),
            decisions: self.decisions.clone(),
            next: next.clone(),
        }
    }

    fn run(self, jobs: Receiver<Job>) {
        let next = Arc::new(AtomicU64::new(1));
        let mut brain: Option<Brain> = None;
        let mut session: Option<Session> = None;
        while let Ok(job) = jobs.recv() {
            match job {
                Job::NewSession => {
                    session = None;
                    if let Some(Brain::Code(c)) = brain.as_mut() {
                        c.reset();
                    }
                }
                Job::Reload => {
                    // Thinking from one model is not for another: start over.
                    brain = None;
                    session = None;
                    (self.emit)(ChatEvent::Reset(RELOADED.into()));
                }
                Job::Review => match self.review(&next) {
                    Ok(n) => (self.emit)(ChatEvent::Answered {
                        ending: format!("reviewed {n} queued writes"),
                    }),
                    Err(e) => (self.emit)(ChatEvent::Failed(e)),
                },
                Job::Ask(question) => {
                    if brain.is_none() {
                        match self.brain(&next) {
                            Ok(b) => brain = Some(b),
                            Err(e) => {
                                (self.emit)(ChatEvent::Failed(e));
                                continue;
                            }
                        }
                    }
                    let a = match brain.as_mut() {
                        Some(Brain::Api(a)) => a,
                        Some(Brain::Code(c)) => {
                            self.ask_claude_code(c, &question, &next);
                            continue;
                        }
                        None => continue,
                    };
                    if session.is_none() {
                        match a.start(&question) {
                            Ok(s) => session = Some(s),
                            Err(e) => {
                                (self.emit)(ChatEvent::Failed(e.to_string()));
                                continue;
                            }
                        }
                    }
                    let Some(s) = session.as_mut() else { continue };
                    let mut relay = Relay(self.emit.clone(), String::new());
                    match a.ask(s, &question, &mut relay) {
                        Ok(turn) => {
                            self.cite(&relay.1);
                            (self.emit)(ChatEvent::Answered {
                                ending: ending_words(&turn.ending),
                            })
                        }
                        Err(e) => (self.emit)(ChatEvent::Failed(self.explain(&e))),
                    }
                }
            }
        }
    }

    /// Ask Claude Code. The writes it queued are reviewed here, one
    /// proposal at a time, before the question ends.
    fn ask_claude_code(&self, c: &mut ClaudeCode, question: &str, next: &Arc<AtomicU64>) {
        let before = pending::list(&self.root).map_or(0, |l| l.len());
        let mut relay = Relay(self.emit.clone(), String::new());
        let ending = match c.ask(question, &mut relay) {
            Ok(e) => e,
            Err(e) => return (self.emit)(ChatEvent::Failed(e.to_string())),
        };
        self.cite(&relay.1);
        let after = pending::list(&self.root).map_or(0, |l| l.len());
        if after > before
            && let Err(e) = self.review(next)
        {
            return (self.emit)(ChatEvent::Failed(e));
        }
        (self.emit)(ChatEvent::Answered {
            ending: ending_words(&ending),
        });
    }

    /// Check what `answer` cites against the vault as it is now.
    fn cite(&self, answer: &str) {
        let Ok(scan) = monk_vault::Vault::open(&self.root).and_then(|v| v.scan()) else {
            return;
        };
        let check = citations::check(answer, &scan.notes);
        if !check.sources.is_empty() || !check.broken.is_empty() {
            (self.emit)(ChatEvent::Sources(check));
        }
    }

    /// Who answers, from `[agent]`: Claude Code for `claude-code`, and for
    /// `auto` when it is signed in; else Monk's own loop.
    fn brain(&self, next: &Arc<AtomicU64>) -> Result<Brain, String> {
        let cfg = Config::load(&self.root).map_err(|e| e.to_string())?;
        let code = cfg.agent.is_claude_code() || cfg.agent.is_auto();
        // A server or credentials set in `ChatSetup` mean the Messages API.
        let overridden = self.setup.credentials.is_some() || self.setup.base_url.is_some();
        if code && !overridden {
            match claude_code::status() {
                Ok(st) => {
                    // Claude Code's tools read the harness graph.
                    self.graph()?;
                    let mcp = crate::mcp::command(&self.root).map_err(|e| e.to_string())?;
                    return Ok(Brain::Code(ClaudeCode::new(
                        st.program,
                        mcp,
                        self.root.clone(),
                        &cfg.agent,
                    )));
                }
                Err(why) if cfg.agent.is_claude_code() => {
                    return Err(format!(
                        "{why}. Or choose another model server in Settings, AI."
                    ));
                }
                // `auto`: the Claude API instead.
                Err(_) => {}
            }
        }
        self.agent(next).map(|a| Brain::Api(Box::new(a)))
    }

    /// A failed question in words: SGLang that is not running says how
    /// to start it.
    fn explain(&self, e: &monk_agent::AgentError) -> String {
        let sglang = Config::load(&self.root).is_ok_and(|c| c.agent.is_sglang());
        if sglang && matches!(e, monk_agent::AgentError::Http(_)) {
            return SGLANG_DOWN.to_owned();
        }
        e.to_string()
    }

    fn graph(&self) -> Result<&Relate, String> {
        self.relate
            .as_ref()
            .ok_or_else(|| "The agent needs the `relate` program on PATH.".to_owned())
    }

    /// The agent's tools (see [`crate::mcp::tools`]).
    fn tools(&self, cfg: &Config) -> Result<Tools, String> {
        crate::mcp::tools(&self.root, self.graph()?, cfg).map_err(|e| e.to_string())
    }

    fn agent(&self, next: &Arc<AtomicU64>) -> Result<Agent, String> {
        let cfg = Config::load(&self.root).map_err(|e| e.to_string())?;
        let client = match (&self.setup.credentials, &self.setup.base_url) {
            (Some(c), url) => Client::new(c.clone(), url.clone()).map_err(|e| e.to_string())?,
            (None, _) => match monk_agent::connect(&cfg.agent) {
                Ok((client, _)) => client,
                Err(monk_agent::AgentError::Credentials(why))
                    if why.starts_with("no Claude credentials") =>
                {
                    return Err(NO_CREDENTIALS.to_owned());
                }
                Err(e) => return Err(e.to_string()),
            },
        };
        let tools = self.tools(&cfg)?;
        Ok(Agent::new(
            client,
            cfg.agent,
            tools,
            self.graph()?.clone(),
            Box::new(self.approver(next)),
        ))
    }

    fn review(&self, next: &Arc<AtomicU64>) -> Result<usize, String> {
        let cfg = Config::load(&self.root).map_err(|e| e.to_string())?;
        let mut tools = self.tools(&cfg)?;
        let mut approver = self.approver(next);
        let done =
            pending::review(&mut tools, self.graph()?, &mut approver).map_err(|e| e.to_string())?;
        for (p, r) in &done {
            let what = match r {
                Reviewed::Settled(text) => text.clone(),
                Reviewed::Stale(why) => format!("dropped: {why}"),
            };
            (self.emit)(ChatEvent::Reviewed(format!(
                "{} from {}: {what}",
                p.tool,
                client_name(p)
            )));
        }
        Ok(done.len())
    }
}

fn client_name(p: &pending::Pending) -> &str {
    if p.client.is_empty() {
        "an MCP client"
    } else {
        &p.client
    }
}

/// One line of the panel's conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// The user's question.
    You(String),
    /// The agent's answer as it streams; `thinking` is its summary.
    Claude {
        /// The answer so far.
        text: String,
        /// The thinking summary so far.
        thinking: String,
    },
    /// A tool call.
    Tool {
        /// The tool's name.
        name: String,
        /// Its input, shortened.
        input: String,
        /// `None` while it runs, then whether it worked.
        ok: Option<bool>,
    },
    /// The sources an answer cites, as chips; broken ones flagged.
    Sources(CitationCheck),
    /// Something the app says: an ending other than an answer, a review
    /// result, a failure (`error`).
    Notice {
        /// What to say.
        text: String,
        /// It reports a failure.
        error: bool,
    },
}

/// The panel's state: the conversation, the proposals waiting, and
/// whether the agent is working.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatLog {
    /// The conversation, oldest first.
    pub entries: Vec<Entry>,
    /// Proposals waiting for an answer.
    pub waiting: Vec<ProposalView>,
    /// The agent is working on a question or review.
    pub busy: bool,
}

impl ChatLog {
    /// The user asked `question`.
    pub fn asked(&mut self, question: &str) {
        self.entries.push(Entry::You(question.to_owned()));
        self.busy = true;
    }

    /// A review of the queue started.
    pub fn reviewing(&mut self) {
        self.busy = true;
    }

    /// The user answered proposal `id`.
    pub fn decided(&mut self, id: u64, answer: &Answer) {
        if let Some(i) = self.waiting.iter().position(|p| p.id == id) {
            let p = self.waiting.remove(i);
            let verdict = match answer {
                Answer::Approve => "Approved",
                Answer::Edited(_) => "Approved with edits",
                Answer::Reject(_) => "Rejected",
            };
            self.note(format!("{verdict}: {} {}", p.tool, p.target), false);
        }
    }

    /// The question entry `i` (an answer) answers: the last one before it.
    pub fn question_of(&self, i: usize) -> Option<&str> {
        self.entries[..i.min(self.entries.len())]
            .iter()
            .rev()
            .find_map(|e| match e {
                Entry::You(q) => Some(q.as_str()),
                _ => None,
            })
    }

    fn note(&mut self, text: String, error: bool) {
        self.entries.push(Entry::Notice { text, error });
    }

    /// The answer being written, made if it is not there yet.
    fn answer(&mut self) -> (&mut String, &mut String) {
        if !matches!(self.entries.last(), Some(Entry::Claude { .. })) {
            self.entries.push(Entry::Claude {
                text: String::new(),
                thinking: String::new(),
            });
        }
        match self.entries.last_mut() {
            Some(Entry::Claude { text, thinking }) => (text, thinking),
            _ => unreachable!("an answer was just pushed"),
        }
    }

    /// Take in one event from the worker.
    pub fn apply(&mut self, event: ChatEvent) {
        match event {
            ChatEvent::Text(t) => self.answer().0.push_str(&t),
            ChatEvent::Thinking(t) => self.answer().1.push_str(&t),
            ChatEvent::Tool { name, input } => self.entries.push(Entry::Tool {
                name,
                input,
                ok: None,
            }),
            ChatEvent::ToolDone { name, ok } => {
                let open = self.entries.iter_mut().rev().find_map(|e| match e {
                    Entry::Tool {
                        name: n, ok: slot, ..
                    } if *n == name && slot.is_none() => Some(slot),
                    _ => None,
                });
                if let Some(slot) = open {
                    *slot = Some(ok);
                }
            }
            ChatEvent::Fallback { from, to } => {
                self.note(format!("{from} declined; {to} answered instead"), false)
            }
            ChatEvent::Proposal(p) => self.waiting.push(p),
            ChatEvent::Answered { ending } => {
                self.busy = false;
                if ending != "answered" {
                    self.note(ending, false);
                }
            }
            ChatEvent::Failed(why) => {
                self.busy = false;
                self.note(why, true);
            }
            ChatEvent::Sources(check) => self.entries.push(Entry::Sources(check)),
            ChatEvent::Reviewed(text) => self.note(text, false),
            ChatEvent::Reset(text) => {
                if !self.entries.is_empty() {
                    self.note(text, false);
                }
            }
        }
    }
}

/// Where a vault's chat transcripts are kept, for the panel's footer.
pub fn sessions_dir(root: &Path) -> PathBuf {
    monk_graph::working::sessions_dir(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streamed_answer_with_tools_builds_one_conversation() {
        let mut log = ChatLog::default();
        log.asked("What is Monk?");
        assert!(log.busy);
        log.apply(ChatEvent::Thinking("Look it up.".into()));
        log.apply(ChatEvent::Tool {
            name: "search".into(),
            input: "{\"q\":\"monk\"}".into(),
        });
        log.apply(ChatEvent::ToolDone {
            name: "search".into(),
            ok: true,
        });
        for t in ["Monk is ", "a second brain ", "([[Projects/Monk]])."] {
            log.apply(ChatEvent::Text(t.into()));
        }
        log.apply(ChatEvent::Answered {
            ending: "answered".into(),
        });
        assert!(!log.busy);
        assert_eq!(log.entries.len(), 4, "{:?}", log.entries);
        assert_eq!(
            log.entries[2],
            Entry::Tool {
                name: "search".into(),
                input: "{\"q\":\"monk\"}".into(),
                ok: Some(true)
            }
        );
        assert_eq!(
            log.entries[3],
            Entry::Claude {
                text: "Monk is a second brain ([[Projects/Monk]]).".into(),
                thinking: String::new()
            }
        );
        // Thinking before the tool went into its own answer line.
        assert!(
            matches!(&log.entries[1], Entry::Claude { thinking, .. } if thinking == "Look it up.")
        );
    }

    #[test]
    fn an_answer_lists_its_sources_and_flags_broken_ones() {
        let notes = vec![monk_vault::parse_note(
            Path::new("Projects/Monk.md"),
            "# Monk\n\n## Goals\n",
        )];
        let answer = "Ship it [[Monk#Goals]], see [[Ghost]].";
        let mut log = ChatLog::default();
        log.asked("Goals?");
        log.apply(ChatEvent::Text(answer.into()));
        log.apply(ChatEvent::Sources(citations::check(answer, &notes)));
        log.apply(ChatEvent::Answered {
            ending: "answered".into(),
        });
        let Some(Entry::Sources(c)) = log.entries.last() else {
            panic!("{:?}", log.entries);
        };
        assert_eq!(c.sources[0].path, "Projects/Monk.md");
        assert_eq!(c.sources[0].anchors, ["Goals"]);
        assert_eq!(c.broken[0].text, "[[Ghost]]");
        assert_eq!(log.question_of(1), Some("Goals?"));
        assert_eq!(log.question_of(0), None);
    }

    #[test]
    fn proposals_wait_until_decided_and_failures_stop_work() {
        let mut log = ChatLog::default();
        log.asked("Tidy it");
        let p = ProposalView {
            id: 7,
            tool: "propose_edit".into(),
            target: "a.md".into(),
            reason: "typo".into(),
            hunks: Vec::new(),
            text: "new".into(),
            editable: true,
        };
        log.apply(ChatEvent::Proposal(p.clone()));
        assert_eq!(log.waiting, [p]);
        log.decided(99, &Answer::Approve);
        assert_eq!(log.waiting.len(), 1, "an unknown id changes nothing");
        log.decided(7, &Answer::Reject("no".into()));
        assert!(log.waiting.is_empty());
        assert!(
            matches!(log.entries.last(), Some(Entry::Notice { text, error: false }) if text == "Rejected: propose_edit a.md")
        );
        log.apply(ChatEvent::Failed(NO_CREDENTIALS.into()));
        assert!(!log.busy);
        assert!(matches!(
            log.entries.last(),
            Some(Entry::Notice { error: true, .. })
        ));
    }
}
