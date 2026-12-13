//! Terminals in the app (docs/terminal.md, docs/adr/0035), with no GUI:
//! what can be run (profiles), how it is started (folder, environment,
//! GitHub account), the list of terminals with their attention marks, the
//! working trees agents run in, and what is kept for the next start.
//!
//! The processes themselves are `monk_term::Terminal`s, owned by the
//! window; this module holds everything about them that can be tested.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use monk_agent::claude_code;
use monk_git::Git;
use monk_github::AccountEnv;
use monk_term::Spawn;
use serde::{Deserialize, Serialize};

use crate::{App, AppError};

/// The editor-area tab of terminal `id` is `monk:term/<id>`.
pub const TAB_PREFIX: &str = "monk:term/";

/// The tab name of terminal `id`.
pub fn tab_of(id: u64) -> String {
    format!("{TAB_PREFIX}{id}")
}

/// The terminal a tab shows, if it is a terminal's tab.
pub fn id_of_tab(tab: &str) -> Option<u64> {
    tab.strip_prefix(TAB_PREFIX)?.parse().ok()
}

/// Something that can run in a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Stable id: `shell`, `claude`, `claude-reviewed`, or the user's own.
    pub id: String,
    /// What menus show.
    pub name: String,
    /// The program; `None`: the user's shell.
    #[serde(default)]
    pub program: Option<String>,
    /// Its arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// An AI agent: offered under "New agent", and worth a worktree.
    #[serde(default)]
    pub agent: bool,
    /// Its writes to the vault go through Monk's review.
    #[serde(default)]
    pub reviewed: bool,
    /// A line about it, for menus and tooltips.
    #[serde(default)]
    pub note: String,
}

impl Profile {
    fn builtin(id: &str, name: &str, program: Option<String>, note: &str) -> Profile {
        Profile {
            id: id.to_owned(),
            name: name.to_owned(),
            program,
            args: Vec::new(),
            agent: false,
            reviewed: false,
            note: note.to_owned(),
        }
    }

    /// `gh auth login --web`: sign the GitHub CLI in to another account.
    /// It runs without the folder's account (gh refuses to sign in while a
    /// token is in its environment).
    pub fn gh_login(gh: &Path) -> Profile {
        Profile {
            args: ["auth", "login", "--web"].map(str::to_owned).to_vec(),
            ..Profile::builtin(
                ids::GH_LOGIN,
                "GitHub sign-in",
                Some(gh.to_string_lossy().into_owned()),
                "gh auth login: add a GitHub account",
            )
        }
    }

    /// `gh pr view N --comments` (or `gh issue view`), as the folder's
    /// account.
    pub fn gh_view(gh: &Path, kind: monk_github::Kind, number: u64) -> Profile {
        let what = match kind {
            monk_github::Kind::Pr => "pr",
            monk_github::Kind::Issue => "issue",
        };
        Profile {
            args: vec![
                what.to_owned(),
                "view".to_owned(),
                number.to_string(),
                "--comments".to_owned(),
            ],
            ..Profile::builtin(
                ids::GH_VIEW,
                &format!("#{number}"),
                Some(gh.to_string_lossy().into_owned()),
                &format!("gh {what} view {number}"),
            )
        }
    }

    /// Whether it runs with the folder's GitHub account in its environment.
    pub fn uses_account(&self) -> bool {
        self.id != ids::GH_LOGIN
    }
}

/// The ids of the built-in profiles.
pub mod ids {
    /// The user's shell.
    pub const SHELL: &str = "shell";
    /// Claude Code with its own tools.
    pub const CLAUDE: &str = "claude";
    /// Claude Code with only Monk's tools: writes are proposals.
    pub const CLAUDE_REVIEWED: &str = "claude-reviewed";
    /// `monk chat`.
    pub const MONK_CHAT: &str = "monk-chat";
    /// `gh auth login`.
    pub const GH_LOGIN: &str = "gh-login";
    /// `gh pr view` or `gh issue view`.
    pub const GH_VIEW: &str = "gh-view";
}

/// Other agent programs offered when they are installed: id, name.
const OTHER_AGENTS: &[(&str, &str)] = &[
    ("codex", "Codex"),
    ("gemini", "Gemini CLI"),
    ("aider", "Aider"),
    ("opencode", "OpenCode"),
];

/// The user's own profiles: `terminal.toml` in the config folder, never
/// a vault (a vault may come from anyone, and must not name programs to
/// run).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalConfig {
    /// `[[profile]]` tables.
    #[serde(rename = "profile")]
    pub profiles: Vec<Profile>,
}

impl TerminalConfig {
    /// `<config>/terminal.toml`, or nothing. A broken file is an error,
    /// so a typo is not silently ignored.
    pub fn load(config_dir: &Path) -> Result<TerminalConfig, AppError> {
        let path = config_dir.join("terminal.toml");
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text)
                .map_err(|e| AppError::Invalid(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(TerminalConfig::default()),
            Err(e) => Err(AppError::Invalid(format!("{}: {e}", path.display()))),
        }
    }
}

/// The profiles to offer, given which programs are installed (`find`)
/// and whether the folder is a vault. The default agent comes first among
/// the agents: reviewed in a vault, Claude Code's own tools in a project.
pub fn profiles(
    vault: bool,
    find: &dyn Fn(&str) -> Option<PathBuf>,
    own: &TerminalConfig,
) -> Vec<Profile> {
    let path = |p: PathBuf| Some(p.to_string_lossy().into_owned());
    let mut out = vec![Profile::builtin(
        ids::SHELL,
        "Shell",
        None,
        "Your shell, in this folder",
    )];
    if let Some(claude) = find(claude_code::PROGRAM) {
        let reviewed = Profile {
            agent: true,
            reviewed: true,
            ..Profile::builtin(
                ids::CLAUDE_REVIEWED,
                "Claude Code (reviewed)",
                path(claude.clone()),
                "Only Monk's tools: every change to the vault waits for your review",
            )
        };
        let full = Profile {
            agent: true,
            ..Profile::builtin(
                ids::CLAUDE,
                "Claude Code",
                path(claude),
                if vault {
                    "Claude Code's own tools: its edits to the vault bypass Monk's review"
                } else {
                    "Claude Code with its own tools"
                },
            )
        };
        if vault {
            out.extend([reviewed, full]);
        } else {
            out.push(full);
        }
    }
    for (program, name) in OTHER_AGENTS {
        if let Some(p) = find(program) {
            out.push(Profile {
                agent: true,
                ..Profile::builtin(program, name, path(p), "Its edits bypass Monk's review")
            });
        }
    }
    if vault && let Some(monk) = find("monk") {
        out.push(Profile {
            args: vec!["chat".into()],
            agent: true,
            reviewed: true,
            ..Profile::builtin(
                ids::MONK_CHAT,
                "monk chat",
                path(monk),
                "Monk's agent in the terminal; approve each write there",
            )
        });
    }
    for p in &own.profiles {
        out.retain(|o| o.id != p.id);
        out.push(p.clone());
    }
    out
}

impl App {
    /// The profiles for this folder: installed agents, then the user's own
    /// (`terminal.toml` in `config_dir`).
    pub fn terminal_profiles(&self, config_dir: &Path) -> Result<Vec<Profile>, AppError> {
        let own = TerminalConfig::load(config_dir)?;
        Ok(profiles(!self.is_project(), &claude_code::find, &own))
    }

    /// How to start `profile` in `cwd` at `cols` × `rows`, acting as the
    /// GitHub account in `github` when there is one.
    pub fn terminal_spawn(
        &self,
        profile: &Profile,
        cwd: &Path,
        github: Option<&AccountEnv>,
        cols: u16,
        rows: u16,
    ) -> Result<Spawn, AppError> {
        let github = github.filter(|_| profile.uses_account());
        let mut args = profile.args.clone();
        if profile.id == ids::CLAUDE_REVIEWED {
            if self.is_project() {
                return Err(AppError::Invalid(
                    "the reviewed agent needs a vault: a project has no reviewed writes".into(),
                ));
            }
            args.splice(
                0..0,
                claude_code::reviewed_args(&crate::mcp::command(self.root())?),
            );
        }
        let mut env: Vec<(String, String)> = Vec::new();
        if !self.is_project() {
            env.push((
                "MONK_VAULT".into(),
                self.root().to_string_lossy().into_owned(),
            ));
        }
        if let Some(g) = github {
            let vars: Vec<(String, String)> = g
                .vars()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            // git typed in the terminal signs in as the account too.
            let os: Vec<_> = vars.iter().map(|(k, v)| (k.into(), v.into())).collect();
            env.extend(monk_git::credential_env(&os));
            env.extend(vars);
        }
        Ok(Spawn {
            program: profile.program.clone(),
            args,
            cwd: Some(cwd.to_owned()),
            env,
            cols,
            rows,
        })
    }

    /// Make a working tree for an agent named `name`, on a new branch
    /// `monk/<name>`, in the user's data folder (never inside the
    /// repository, so it is never committed). Projects only: in a vault,
    /// edits go through review instead.
    pub fn worktree_add(&self, name: &str) -> Result<Worktree, AppError> {
        if !self.is_project() {
            return Err(AppError::Invalid(
                "worktrees are for projects; in a vault, use the reviewed agent".into(),
            ));
        }
        let name = worktree_name(name)?;
        let git = Git::new(self.root(), &self.config().git.bin);
        if !git.is_repo() {
            return Err(AppError::Invalid(format!(
                "{} is not the top of a git repository",
                self.root().display()
            )));
        }
        let path = worktrees_dir(&monk_core::paths::data_dir(), self.root()).join(&name);
        if path.exists() {
            return Err(AppError::Invalid(format!(
                "{} exists already",
                path.display()
            )));
        }
        let branch = format!("monk/{name}");
        git.worktree_add(&path, &branch)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok(Worktree { path, branch })
    }

    /// Remove an agent's working tree. git refuses while it has changes
    /// not committed; the branch stays, with its commits.
    pub fn worktree_remove(&self, path: &Path) -> Result<(), AppError> {
        Git::new(self.root(), &self.config().git.bin)
            .worktree_remove(path)
            .map_err(|e| AppError::Invalid(e.to_string()))
    }
}

/// An agent's working tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    /// Its folder.
    pub path: PathBuf,
    /// Its branch.
    pub branch: String,
}

/// Where the working trees of the repository at `root` go:
/// `<data>/worktrees/<BLAKE3 of its canonical path>`.
pub fn worktrees_dir(data: &Path, root: &Path) -> PathBuf {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let hash = blake3::hash(canonical.to_string_lossy().as_bytes()).to_hex();
    data.join("worktrees").join(&hash.as_str()[..16])
}

/// A worktree name as a folder and branch name: letters, digits, `-`,
/// `_` and `.`; spaces become `-`.
pub fn worktree_name(name: &str) -> Result<String, AppError> {
    let name: String = name.trim().replace(' ', "-");
    let ok = !name.is_empty()
        && name.len() <= 60
        && !name.starts_with(['.', '-'])
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(name)
    } else {
        Err(AppError::Invalid(format!(
            "{name:?}: a worktree name is letters, digits, '-', '_' and '.'"
        )))
    }
}

/// Where a terminal is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// The bottom panel.
    #[default]
    Panel,
    /// A tab in the editor area.
    Editor,
}

/// The state of a terminal's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not started this run (restored from last time).
    NotStarted,
    /// Running.
    Running,
    /// Ended, with its exit code if it had one.
    Exited(Option<i32>),
}

/// A terminal as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermInfo {
    /// Stable within the vault.
    pub id: u64,
    /// The profile it runs.
    pub profile: Profile,
    /// A name the user gave it; empty: the program's title, else the profile's name.
    pub name: String,
    /// The title the program set.
    pub title: Option<String>,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// The agent's working tree, when it has one.
    pub worktree: Option<Worktree>,
    /// Panel or editor area.
    pub place: Place,
    /// Running, ended, or not started.
    pub state: State,
    /// It wants the user: it rang the bell, went quiet after output, or
    /// ended, while not shown.
    pub attention: bool,
    last_output: Option<Instant>,
    seen_output: Option<Instant>,
    bells_seen: u64,
}

impl TermInfo {
    /// What its tab shows.
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        match self.title.as_deref().map(str::trim) {
            Some(t) if !t.is_empty() => t.to_owned(),
            _ => self.profile.name.clone(),
        }
    }
}

/// How long a program must be quiet after printing, while not shown, to
/// mark it (an agent that finished and waits for the user).
pub const QUIET: Duration = Duration::from_secs(4);

/// The window's terminals, in order, with the one shown in the panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Terminals {
    /// In tab order.
    pub list: Vec<TermInfo>,
    /// The terminal the panel shows.
    pub active: Option<u64>,
    next: u64,
}

impl Terminals {
    /// Add a terminal for `profile` in `cwd`; it becomes the panel's.
    pub fn add(&mut self, profile: Profile, cwd: PathBuf, worktree: Option<Worktree>) -> u64 {
        self.next = self
            .next
            .max(self.list.iter().map(|t| t.id + 1).max().unwrap_or(1));
        let id = self.next;
        self.next += 1;
        self.list.push(TermInfo {
            id,
            profile,
            name: String::new(),
            title: None,
            cwd,
            worktree,
            place: Place::Panel,
            state: State::NotStarted,
            attention: false,
            last_output: None,
            seen_output: None,
            bells_seen: 0,
        });
        self.active = Some(id);
        id
    }

    /// Terminal `id`.
    pub fn get(&self, id: u64) -> Option<&TermInfo> {
        self.list.iter().find(|t| t.id == id)
    }

    /// Terminal `id`, to change.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut TermInfo> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    /// Show `id` in the panel (moving it back there from the editor
    /// area); its mark is cleared.
    pub fn activate(&mut self, id: u64) {
        if let Some(t) = self.get_mut(id) {
            t.place = Place::Panel;
            t.attention = false;
            self.active = Some(id);
        }
    }

    /// Remove `id`; the panel shows its neighbour.
    pub fn remove(&mut self, id: u64) {
        let Some(i) = self.list.iter().position(|t| t.id == id) else {
            return;
        };
        self.list.remove(i);
        if self.active == Some(id) {
            let panel: Vec<u64> = self
                .list
                .iter()
                .filter(|t| t.place == Place::Panel)
                .map(|t| t.id)
                .collect();
            self.active = panel.get(i.min(panel.len().saturating_sub(1))).copied();
        }
    }

    /// Name `id` (empty: back to the program's title).
    pub fn rename(&mut self, id: u64, name: &str) {
        if let Some(t) = self.get_mut(id) {
            t.name = name.trim().to_owned();
        }
    }

    /// Move `id` to the editor area or back to the panel.
    pub fn place(&mut self, id: u64, place: Place) {
        if let Some(t) = self.get_mut(id) {
            t.place = place;
        }
        if place == Place::Editor && self.active == Some(id) {
            self.active = self
                .list
                .iter()
                .find(|t| t.place == Place::Panel)
                .map(|t| t.id);
        }
    }

    /// Record what terminal `id`'s program reports, and mark it when it
    /// wants the user while not `shown`.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        id: u64,
        state: State,
        title: Option<String>,
        bells: u64,
        last_output: Option<Instant>,
        shown: bool,
        now: Instant,
    ) {
        let Some(t) = self.get_mut(id) else {
            return;
        };
        let ended = matches!(state, State::Exited(_)) && t.state == State::Running;
        t.state = state;
        t.title = title;
        t.last_output = last_output;
        if shown {
            t.attention = false;
            t.bells_seen = bells;
            t.seen_output = last_output;
            return;
        }
        let rang = bells > t.bells_seen;
        let went_quiet = last_output.is_some_and(|at| {
            t.seen_output != Some(at) && now.saturating_duration_since(at) >= QUIET
        });
        if rang || went_quiet || ended {
            t.attention = true;
            t.bells_seen = bells;
            t.seen_output = last_output;
        }
    }

    /// The next marked terminal after the panel's, if any.
    pub fn next_attention(&self) -> Option<u64> {
        let start = self
            .active
            .and_then(|a| self.list.iter().position(|t| t.id == a))
            .map_or(0, |i| i + 1);
        let n = self.list.len();
        (0..n)
            .map(|k| &self.list[(start + k) % n.max(1)])
            .find(|t| t.attention)
            .map(|t| t.id)
    }

    /// How many are marked.
    pub fn attention_count(&self) -> usize {
        self.list.iter().filter(|t| t.attention).count()
    }

    /// What to keep for the next start.
    pub fn saved(&self) -> Vec<SavedTerminal> {
        self.list
            .iter()
            .map(|t| SavedTerminal {
                id: t.id,
                profile: t.profile.id.clone(),
                name: t.name.clone(),
                cwd: t.cwd.clone(),
                worktree: t.worktree.clone(),
                place: t.place,
            })
            .collect()
    }

    /// The list as it was left, none of them started: `profiles` gives
    /// each its profile again (a terminal whose profile is gone is
    /// dropped).
    pub fn restore(saved: &TerminalsState, profiles: &[Profile]) -> Terminals {
        let mut t = Terminals::default();
        for s in &saved.terminals {
            let Some(profile) = profiles.iter().find(|p| p.id == s.profile) else {
                continue;
            };
            t.add(profile.clone(), s.cwd.clone(), s.worktree.clone());
            let info = t.list.last_mut().expect("just added");
            info.id = s.id;
            info.name = s.name.clone();
            info.place = s.place;
            t.next = t.next.max(s.id + 1);
        }
        t.active = saved
            .active
            .filter(|a| t.get(*a).is_some_and(|i| i.place == Place::Panel))
            .or_else(|| {
                t.list
                    .iter()
                    .find(|i| i.place == Place::Panel)
                    .map(|i| i.id)
            });
        t
    }
}

/// A terminal as kept in `workspace.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTerminal {
    /// Its id.
    pub id: u64,
    /// Its profile's id.
    pub profile: String,
    /// The name the user gave it.
    #[serde(default)]
    pub name: String,
    /// Its folder.
    pub cwd: PathBuf,
    /// Its agent's working tree.
    #[serde(default)]
    pub worktree: Option<Worktree>,
    /// Panel or editor area.
    #[serde(default)]
    pub place: Place,
}

/// The terminal panel as kept in `workspace.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalsState {
    /// The terminals, in order.
    pub terminals: Vec<SavedTerminal>,
    /// The one the panel showed.
    pub active: Option<u64>,
    /// The panel was open.
    pub open: bool,
    /// Its height in pixels (0: the default).
    pub height: u32,
}

impl App {
    /// The terminal panel as last left.
    pub fn terminals_state(&self) -> TerminalsState {
        self.workspace().terminals
    }

    /// Keep the terminal panel's state for the next start.
    pub fn save_terminals_state(&self, state: &TerminalsState) -> Result<(), AppError> {
        let mut w = self.workspace();
        if &w.terminals == state {
            return Ok(());
        }
        w.terminals = state.clone();
        self.save_workspace(&w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(names: &'static [&'static str]) -> impl Fn(&str) -> Option<PathBuf> {
        move |n| {
            names
                .contains(&n)
                .then(|| PathBuf::from(format!("/usr/bin/{n}")))
        }
    }

    fn ids_of(p: &[Profile]) -> Vec<&str> {
        p.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn gh_profiles_sign_in_without_the_account_and_view_with_it() {
        let login = Profile::gh_login(Path::new("gh"));
        assert_eq!(login.args, ["auth", "login", "--web"]);
        assert!(
            !login.uses_account(),
            "gh refuses to sign in with GH_TOKEN set"
        );
        let view = Profile::gh_view(Path::new("gh"), monk_github::Kind::Pr, 7);
        assert_eq!(view.args, ["pr", "view", "7", "--comments"]);
        assert_eq!(view.name, "#7");
        assert!(view.uses_account());
    }

    #[test]
    fn profiles_follow_what_is_installed_and_the_folder_kind() {
        let none = TerminalConfig::default();
        assert_eq!(ids_of(&profiles(true, &found(&[]), &none)), ["shell"]);
        let all = found(&["claude", "codex", "monk"]);
        let vault = profiles(true, &all, &none);
        assert_eq!(
            ids_of(&vault),
            ["shell", "claude-reviewed", "claude", "codex", "monk-chat"]
        );
        assert!(vault[1].reviewed && vault[1].agent);
        assert!(vault[2].note.contains("bypass"));
        let project = profiles(false, &all, &none);
        assert_eq!(
            ids_of(&project),
            ["shell", "claude", "codex"],
            "no reviewed agent without a vault"
        );

        let own: TerminalConfig = toml::from_str(
            r#"
            [[profile]]
            id = "htop"
            name = "htop"
            program = "htop"
            [[profile]]
            id = "claude"
            name = "Claude Code (opus)"
            program = "claude"
            args = ["--model", "opus"]
            agent = true
            "#,
        )
        .unwrap();
        let mine = profiles(false, &all, &own);
        assert_eq!(ids_of(&mine), ["shell", "codex", "htop", "claude"]);
        assert_eq!(mine[3].args, ["--model", "opus"]);
    }

    #[test]
    fn worktree_names_are_safe_folder_and_branch_names() {
        assert_eq!(worktree_name(" fix login bug ").unwrap(), "fix-login-bug");
        assert_eq!(worktree_name("v1.2_rc").unwrap(), "v1.2_rc");
        for bad in ["", "../x", "-rf", ".hidden", "a/b", "a..b", "\u{e9}t\u{e9}"] {
            assert!(worktree_name(bad).is_err(), "{bad}");
        }
        let data = Path::new("/data");
        let a = worktrees_dir(data, Path::new("/nowhere/repo"));
        assert!(a.starts_with("/data/worktrees"));
        assert_ne!(a, worktrees_dir(data, Path::new("/nowhere/other")));
    }

    fn shell() -> Profile {
        profiles(false, &found(&[]), &TerminalConfig::default()).remove(0)
    }

    #[test]
    fn the_list_adds_moves_renames_and_removes() {
        let mut t = Terminals::default();
        let a = t.add(shell(), "/x".into(), None);
        let b = t.add(shell(), "/x".into(), None);
        let c = t.add(shell(), "/x".into(), None);
        assert_eq!((a, b, c, t.active), (1, 2, 3, Some(3)));
        t.rename(b, "  build ");
        assert_eq!(t.get(b).unwrap().label(), "build");
        t.get_mut(a).unwrap().title = Some("vim notes.md".into());
        assert_eq!(t.get(a).unwrap().label(), "vim notes.md");
        assert_eq!(t.get(c).unwrap().label(), "Shell");

        t.place(c, Place::Editor);
        assert_eq!(t.active, Some(a), "the panel shows another");
        t.remove(a);
        assert_eq!(t.active, Some(b));
        t.activate(c);
        assert_eq!((t.active, t.get(c).unwrap().place), (Some(c), Place::Panel));
        t.remove(c);
        t.remove(b);
        assert_eq!(t.active, None);
        assert_eq!(t.add(shell(), "/x".into(), None), 4, "ids are not reused");
    }

    #[test]
    fn a_hidden_terminal_is_marked_when_it_wants_the_user() {
        let mut t = Terminals::default();
        let a = t.add(shell(), "/x".into(), None);
        let b = t.add(shell(), "/x".into(), None);
        let start = Instant::now();
        // Printing while shown never marks.
        t.update(b, State::Running, None, 0, Some(start), true, start);
        assert!(!t.get(b).unwrap().attention);
        // Hidden: still printing, then quiet long enough.
        t.update(a, State::Running, None, 0, Some(start), false, start);
        assert!(!t.get(a).unwrap().attention);
        t.update(
            a,
            State::Running,
            None,
            0,
            Some(start),
            false,
            start + QUIET,
        );
        assert!(t.get(a).unwrap().attention, "went quiet after output");
        assert_eq!(t.attention_count(), 1);
        assert_eq!(t.next_attention(), Some(a));
        t.activate(a);
        assert!(!t.get(a).unwrap().attention);
        // The same output does not mark it again; a bell does.
        t.update(
            a,
            State::Running,
            None,
            0,
            Some(start),
            false,
            start + QUIET * 3,
        );
        assert!(!t.get(a).unwrap().attention);
        t.update(
            a,
            State::Running,
            None,
            1,
            Some(start),
            false,
            start + QUIET * 3,
        );
        assert!(t.get(a).unwrap().attention, "the bell");
        // Ending while hidden marks too.
        t.update(
            b,
            State::Exited(Some(0)),
            None,
            0,
            Some(start),
            false,
            start,
        );
        assert!(t.get(b).unwrap().attention);
        assert_eq!(t.get(b).unwrap().state, State::Exited(Some(0)));
    }

    #[test]
    fn the_reviewed_agent_gets_only_monks_tools_and_only_in_a_vault() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".monk")).unwrap();
        let app = App::open(dir.path()).unwrap();
        let reviewed = Profile {
            id: ids::CLAUDE_REVIEWED.into(),
            name: "Claude Code (reviewed)".into(),
            program: Some("claude".into()),
            args: vec!["--model".into(), "opus".into()],
            agent: true,
            reviewed: true,
            note: String::new(),
        };
        let spawn = app
            .terminal_spawn(&reviewed, dir.path(), None, 80, 24)
            .unwrap();
        let args = spawn.args.join(" ");
        for must in [
            "--strict-mcp-config",
            "--tools  --allowedTools mcp__monk",
            "--permission-mode dontAsk",
        ] {
            assert!(args.contains(must), "{must} in {args}");
        }
        assert!(
            args.ends_with("--model opus"),
            "the profile's own args last: {args}"
        );
        assert!(!args.contains("--print"), "interactive, not -p");
        assert!(spawn.env.iter().any(|(k, _)| k == "MONK_VAULT"));
        assert!(app.worktree_add("x").is_err(), "no worktrees in a vault");

        let data = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let project = App::open_project_in(repo.path(), data.path()).unwrap();
        assert!(
            project
                .terminal_spawn(&reviewed, repo.path(), None, 80, 24)
                .is_err()
        );
        let shell = project
            .terminal_spawn(&shell(), repo.path(), None, 80, 24)
            .unwrap();
        assert!(shell.program.is_none() && shell.args.is_empty());
        assert!(!shell.env.iter().any(|(k, _)| k == "MONK_VAULT"));
    }

    #[test]
    fn the_list_comes_back_unstarted_after_a_restart() {
        let mut t = Terminals::default();
        let a = t.add(shell(), "/one".into(), None);
        let b = t.add(shell(), "/two".into(), None);
        t.rename(a, "server");
        t.place(b, Place::Editor);
        let state = TerminalsState {
            terminals: t.saved(),
            active: t.active,
            open: true,
            height: 240,
        };
        let json = serde_json::to_string(&state).unwrap();
        let back: TerminalsState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, state);
        let mut gone = state.clone();
        gone.terminals.push(SavedTerminal {
            id: 9,
            profile: "uninstalled".into(),
            name: String::new(),
            cwd: "/".into(),
            worktree: None,
            place: Place::Panel,
        });
        let r = Terminals::restore(&gone, &[shell()]);
        assert_eq!(r.list.len(), 2, "a profile that is gone drops its terminal");
        assert_eq!(r.get(a).unwrap().name, "server");
        assert_eq!(r.get(b).unwrap().place, Place::Editor);
        assert!(r.list.iter().all(|i| i.state == State::NotStarted));
        assert_eq!(r.active, Some(a));
        let mut r = r;
        assert_eq!(r.add(shell(), "/".into(), None), 3);
        assert_eq!(id_of_tab(&tab_of(12)), Some(12));
        assert_eq!(id_of_tab("monk:graph"), None);
    }
}
