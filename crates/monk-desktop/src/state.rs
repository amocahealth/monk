//! The window's state: signals shared through context.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dioxus::core::{Runtime, current_scope_id};
use dioxus::prelude::*;
use monk_app::NoteMeta;
use monk_editor::Block;
use monk_editor::blocks::blocks_of;
use monk_editor::slash::{SlashItem, SlashTrigger};
use monk_vault::FileEntry;
use monk_vault::base::BaseResult;

/// A text file open in the main pane: a note, or a code file (any text
/// file the code editor opens), saved alike.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NoteDoc {
    pub path: String,
    pub text: String,
    pub hash: String,
}

impl NoteDoc {
    /// It is a code file, not a note.
    pub(crate) fn is_code(&self) -> bool {
        !monk_editor::path::ext_of(&self.path).eq_ignore_ascii_case("md")
    }
}

/// A bar over the code editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeBar {
    /// Find (and replace).
    Find,
    /// Go to a line.
    GoTo,
    /// Rename the symbol under the caret (F2).
    Rename,
}

/// What the list under the caret holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ListKind {
    /// Completions.
    #[default]
    Completion,
    /// Code actions (Ctrl+.).
    Actions,
}

/// The list under the caret, as drawn.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct CodeList {
    pub kind: ListKind,
    /// Kind, label, detail, struck through.
    pub rows: Vec<(Option<&'static str>, String, Option<String>, bool)>,
    pub selected: usize,
    /// The selected item's documentation (Markdown, drawn as text).
    pub doc: Option<String>,
}

/// What is shown about a place in the code: its problems and what the
/// language server says of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct CodeHover {
    /// 0-based line, and column in characters, it is shown at.
    pub line: usize,
    pub col: usize,
    /// Severity, message, source.
    pub problems: Vec<(&'static str, String, Option<String>)>,
    pub markdown: Option<String>,
}

/// The language servers, for the status bar and the trust banner.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct LspView {
    /// `rust-analyzer: Indexing 40%`, or a server that stopped.
    pub status: Option<String>,
    /// The server waiting for the folder to be trusted.
    pub trust: Option<String>,
    /// Problems in the open file: errors, warnings.
    pub errors: usize,
    pub warnings: usize,
}

/// Edits a language server made across files (a rename, a code action),
/// shown for review before anything is written.
#[derive(Clone)]
pub(crate) struct CodeReview {
    pub title: String,
    pub plan: Vec<monk_app::grep::FileChange>,
    /// The server's question, when it asked for the edit itself.
    pub reply: Option<std::sync::Arc<std::sync::Mutex<Option<monk_lsp::Reply>>>>,
}

impl std::fmt::Debug for CodeReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeReview")
            .field("title", &self.title)
            .field("files", &self.plan.len())
            .finish()
    }
}

impl PartialEq for CodeReview {
    fn eq(&self, other: &CodeReview) -> bool {
        self.title == other.title && self.plan == other.plan
    }
}

/// What the main pane shows.
#[derive(Debug, Clone, Default)]
pub(crate) enum View {
    #[default]
    Empty,
    Note(NoteDoc),
    Base {
        path: String,
        view: Option<String>,
        result: Result<BaseResult, String>,
    },
    Image {
        path: String,
        url: Option<String>,
    },
    Other {
        path: String,
    },
    /// The graph view (its tab is `monk_app::layout::GRAPH_TAB`).
    Graph,
    /// A `.canvas` board, as last read or saved.
    Canvas(monk_app::canvas::CanvasDoc),
    /// A PDF, with its highlights.
    Pdf {
        path: String,
    },
    /// One of the research views (docs/research.md).
    Research(ResearchTab),
    /// A terminal in the editor area; its tab is `monk:term/<id>`.
    Terminal(String),
}

/// The research views, each a tab of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResearchTab {
    /// Sources, citations, imports and lookups.
    Library,
    /// Claims, evidence, questions, hypotheses, contradictions.
    Claims,
    /// Bridges between fields, concepts and their ontology ids.
    Bridges,
}

impl ResearchTab {
    /// The layout's tab for the view.
    pub(crate) fn tab(self) -> &'static str {
        match self {
            ResearchTab::Library => monk_app::layout::LIBRARY_TAB,
            ResearchTab::Claims => monk_app::layout::CLAIMS_TAB,
            ResearchTab::Bridges => monk_app::layout::BRIDGES_TAB,
        }
    }

    /// The view a layout tab names, if it is a research one.
    pub(crate) fn of(tab: &str) -> Option<ResearchTab> {
        [
            ResearchTab::Library,
            ResearchTab::Claims,
            ResearchTab::Bridges,
        ]
        .into_iter()
        .find(|t| t.tab() == tab)
    }
}

impl View {
    /// What the layout's tab for this view holds.
    pub(crate) fn tab(&self) -> Option<&str> {
        match self {
            View::Graph => Some(monk_app::layout::GRAPH_TAB),
            View::Research(t) => Some(t.tab()),
            View::Terminal(tab) => Some(tab),
            other => other.path(),
        }
    }

    pub(crate) fn path(&self) -> Option<&str> {
        match self {
            View::Empty | View::Graph | View::Research(_) | View::Terminal(_) => None,
            View::Note(n) => Some(&n.path),
            View::Base { path, .. }
            | View::Image { path, .. }
            | View::Other { path }
            | View::Pdf { path } => Some(path),
            View::Canvas(doc) => Some(&doc.path),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Status {
    #[default]
    Saved,
    Dirty,
    Saving,
    /// The file changed on disk since we read it. `current` is its hash
    /// now, or `None` if it was deleted.
    Conflict {
        current: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Toast {
    pub id: u64,
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub(crate) const TOAST_TIME: Duration = Duration::from_secs(5);

/// What a rename dialog renames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Renaming {
    /// The note at this vault path.
    Note(String),
    /// A heading of the note at `path`.
    Heading { path: String, text: String },
}

#[derive(Debug, Clone, Default)]
pub(crate) enum Modal {
    #[default]
    None,
    Switcher,
    NewNote,
    /// Other vaults: the recent list, open a folder, make a vault.
    Vaults,
    /// Settings, open at a section.
    Settings(monk_app::settings::Section),
    /// The command palette.
    Palette,
    /// Save the layout under a name, or switch to a saved one.
    Workspaces,
    /// The theme store: built-in, installed and community themes.
    Themes,
    /// Edits across files from a language server, for review.
    Review,
    /// Research writes (an import, a lookup, an export), for review.
    Plan,
    /// Import a bibliography, or add a source by its identifier.
    Import(ImportTab),
    /// Ask the agent for a report over a set of notes.
    NewReport,
    /// Rename the open note (a move too), or one of its headings; the
    /// links to it are rewritten, after review.
    Rename(Renaming),
    /// Promote the open note to long-term memory: its dry run first.
    Promote(monk_app::memory::PromotePreview),
    /// GitHub: the accounts, and which one this folder uses.
    Github,
    /// The block menu, at the pointer.
    Menu {
        x: f64,
        y: f64,
        block: Block,
    },
}

/// The import dialog's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ImportTab {
    /// A BibTeX or CSL-JSON file, or pasted text.
    #[default]
    File,
    /// Zotero on this machine.
    Zotero,
    /// A DOI, arXiv id, PubMed id or ISBN.
    Lookup,
}

/// The research views' state, kept while the window is open so filters
/// and selections survive switching tabs.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Research {
    /// The library's filter and order.
    pub filter: monk_app::research::model::library::Filter,
    /// Sources picked in the library (for export, bulk status).
    pub picked: std::collections::BTreeSet<String>,
    /// The source shown in the library's side panel.
    pub focus: Option<String>,
    /// The library as a citation graph rather than a table.
    pub graph: bool,
    /// Which citation graph.
    pub mode: monk_app::research::model::citegraph::Mode,
    /// Its lightest edge.
    pub min_weight: usize,
    /// A network request is running: what it is.
    pub busy: Option<String>,
    /// The claims tab's page.
    pub claims_tab: ClaimsTab,
    /// The claims list's filter.
    pub claims: ClaimFilter,
    /// The claim shown beside the list.
    pub claim_focus: Option<String>,
    /// Show dismissed contradictions too.
    pub show_dismissed: bool,
    /// The bridges tab's page.
    pub bridges_tab: BridgesTab,
    /// The lowest similarity a bridge suggestion needs, in hundredths.
    pub min_similarity: u32,
    /// Bridges between these two fields only (from the field map).
    pub field_pair: Option<(String, String)>,
    /// Show dismissed and accepted bridges too.
    pub show_settled: bool,
}

/// The pages of the claims and evidence tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ClaimsTab {
    #[default]
    Claims,
    Questions,
    Hypotheses,
    Contradictions,
}

impl ClaimsTab {
    pub(crate) const ALL: [(ClaimsTab, &'static str); 4] = [
        (ClaimsTab::Claims, "Claims"),
        (ClaimsTab::Questions, "Questions"),
        (ClaimsTab::Hypotheses, "Hypotheses"),
        (ClaimsTab::Contradictions, "Contradictions"),
    ];
}

/// What the claims list shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ClaimFilter {
    /// Words in the title.
    pub text: String,
    /// Only this field (its title); empty for any.
    pub field: String,
    /// Only this confidence; empty for any.
    pub confidence: String,
    /// Only claims with this flag.
    pub flag: Option<monk_app::research::model::discourse::Flag>,
    /// Hypotheses too.
    pub hypotheses: bool,
}

/// The pages of the bridges tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum BridgesTab {
    #[default]
    Suggestions,
    Concepts,
    Fields,
}

impl BridgesTab {
    pub(crate) const ALL: [(BridgesTab, &'static str); 3] = [
        (BridgesTab::Suggestions, "Suggestions"),
        (BridgesTab::Concepts, "Concepts"),
        (BridgesTab::Fields, "Field map"),
    ];
}

/// The GitHub pane's lists, as last fetched or read from the cache.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct GithubWork {
    /// Issues are shown (else pull requests).
    pub issues: bool,
    pub prs: Option<monk_app::github::WorkList>,
    pub issue_list: Option<monk_app::github::WorkList>,
    /// The cache was read once for this window.
    pub loaded: bool,
    /// A fetch (or another call to GitHub) is running.
    pub busy: bool,
    /// Why the last one failed.
    pub error: Option<String>,
}

impl GithubWork {
    /// The list shown.
    pub(crate) fn shown(&self) -> Option<&monk_app::github::WorkList> {
        if self.issues {
            self.issue_list.as_ref()
        } else {
            self.prs.as_ref()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Panel {
    #[default]
    Backlinks,
    Outgoing,
    Mentions,
    Outline,
    Tags,
    Bookmarks,
    History,
    Search,
    Problems,
    Research,
    Github,
    Agent,
}

impl Panel {
    pub(crate) const ALL: [(Panel, &'static str); 12] = [
        (Panel::Backlinks, "Backlinks"),
        (Panel::Outgoing, "Links"),
        (Panel::Mentions, "Mentions"),
        (Panel::Outline, "Outline"),
        (Panel::Tags, "Tags"),
        (Panel::Bookmarks, "Bookmarks"),
        (Panel::History, "History"),
        (Panel::Search, "Search"),
        (Panel::Problems, "Problems"),
        (Panel::Research, "Research"),
        (Panel::Github, "GitHub"),
        (Panel::Agent, "Agent"),
    ];

    /// Whether a project shows the pane: it has no notes graph and no
    /// agent (docs/adr/0026).
    pub(crate) fn in_project(self) -> bool {
        matches!(
            self,
            Panel::Outline
                | Panel::Bookmarks
                | Panel::History
                | Panel::Search
                | Panel::Problems
                | Panel::Github
        )
    }
}

/// Search across files (a project's Search pane): what is asked, what was
/// found so far, and a replace waiting for review.
#[derive(Debug, Clone, Default)]
pub(crate) struct Grep {
    pub query: monk_editor::find::Query,
    pub replacement: String,
    /// Shown under the fields: a bad pattern, or how the search ended.
    pub status: Option<String>,
    /// Files with matches, sorted by path.
    pub files: Vec<monk_app::grep::FileHits>,
    pub running: bool,
    /// Bumped by each search (and each keystroke): results of an older one
    /// are dropped.
    pub generation: u64,
    /// Stops the running search.
    pub stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// A replace across files, planned and shown for review.
    pub review: Option<Vec<monk_app::grep::FileChange>>,
    /// What the results are when they are not a search's (references).
    pub title: Option<String>,
}

/// The block being edited: `from..to` of the note is shown as a textarea.
/// The blocks around it are kept from when editing started (only the
/// region changes while editing), the ones after it shifted by the
/// region's growth.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Edit {
    pub from: usize,
    pub to: usize,
    orig_to: usize,
    pub before: Vec<Block>,
    after: Vec<Block>,
    /// Bumped when Rust rewrites the region other than through the
    /// textarea: the textarea is uncontrolled, so it is created again with
    /// the new text.
    pub version: u64,
    /// A completion was written into the textarea: the region it should
    /// now hold, and the caret in it (bytes), for the `input` event that
    /// follows.
    pub expect: Option<(String, usize)>,
}

impl Edit {
    pub(crate) fn new(text: &str, from: usize, to: usize) -> Edit {
        let blocks = blocks_of(text);
        Edit {
            from,
            to,
            orig_to: to,
            before: blocks
                .iter()
                .copied()
                .filter(|b| b.to <= from && b.from < from)
                .collect(),
            after: blocks
                .into_iter()
                .filter(|b| b.from >= to && b.from > from)
                .collect(),
            version: 0,
            expect: None,
        }
    }

    pub(crate) fn after(&self) -> Vec<Block> {
        let grown = self.to as isize - self.orig_to as isize;
        self.after
            .iter()
            .map(|b| Block {
                from: b.from.saturating_add_signed(grown),
                to: b.to.saturating_add_signed(grown),
                kind: b.kind,
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(crate) enum CompletionKind {
    Slash(SlashTrigger),
    Link {
        open: usize,
    },
    Tag {
        start: usize,
    },
    /// A `[@` citation: the offset after `@`.
    Cite {
        open: usize,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum CompletionAction {
    Slash(&'static SlashItem),
    Template(String),
    Link(String),
    Tag(String),
    /// A citekey.
    Cite(String),
}

#[derive(Debug, Clone)]
pub(crate) struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub action: CompletionAction,
}

/// An open `/`, `[[` or `#` menu under the editing textarea.
#[derive(Debug, Clone)]
pub(crate) struct Completion {
    pub kind: CompletionKind,
    pub cursor: usize,
    pub items: Vec<CompletionItem>,
    pub selected: usize,
}

/// Every signal of the window. `Copy`: pass it around freely, and take a
/// `mut` copy to write.
/// A hovered link: its target and the pointer's position.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hover {
    pub target: String,
    pub x: f64,
    pub y: f64,
}

/// The terminal panel (docs/terminal.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TermPanel {
    /// Shown under the panes.
    pub open: bool,
    /// Its height in pixels.
    pub height: u32,
    /// It takes the whole editor area.
    pub maximized: bool,
}

impl Default for TermPanel {
    fn default() -> TermPanel {
        TermPanel {
            open: false,
            height: 280,
            maximized: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Ui {
    pub files: Signal<Vec<FileEntry>>,
    pub notes: Signal<Vec<NoteMeta>>,
    pub view: Signal<View>,
    /// Tabs and split panes. The active pane's shown tab is `view`; the
    /// other panes show read-only previews.
    pub layout: Signal<monk_app::layout::Layout>,
    pub status: Signal<Status>,
    pub toasts: Signal<VecDeque<Toast>>,
    pub modal: Signal<Modal>,
    pub panel: Signal<Panel>,
    pub search: Signal<String>,
    pub edit: Signal<Option<Edit>>,
    pub completion: Signal<Option<Completion>>,
    /// Whole-note source mode: one textarea instead of blocks (Ctrl+E).
    pub source: Signal<bool>,
    /// The report shown as an infographic instead of its text, by path
    /// (the banner's Document | Infographic switch).
    pub infographic: Signal<Option<String>>,
    /// Source mode's model (undo history, Vim keys) for the note at the
    /// path beside it; made again when the shown note is another one.
    pub source_doc: Signal<Option<(String, monk_editor::source::Source)>>,
    /// Bumped when the source textarea must start over (mode toggled, the
    /// note reloaded from disk): it is uncontrolled.
    pub source_gen: Signal<u64>,
    /// The code editor's model for the code file at the path beside it.
    pub code: Signal<Option<(String, monk_editor::code::CodeEditor)>>,
    /// What the code view draws, from the model after each step.
    pub code_chunks: Signal<Vec<monk_editor::engine::display::Chunk>>,
    /// The primary caret's line and column, and how many cursors.
    pub code_caret: Signal<(usize, usize, usize)>,
    /// The bar open over the code editor.
    pub code_bar: Signal<Option<CodeBar>>,
    /// The list under the caret (completions, code actions).
    pub code_list: Signal<Option<CodeList>>,
    /// The completions behind the list, from the language server.
    pub code_items: Signal<Vec<monk_app::lsp::Completion>>,
    /// The code actions behind the list.
    pub code_actions: Signal<Vec<monk_app::lsp::Action>>,
    /// The list's completions are not all there: ask again as typing goes on.
    pub code_incomplete: Signal<bool>,
    /// Bumped by each request to the server: older answers are dropped.
    pub code_req: Signal<u64>,
    /// What is shown about a place (hover, a problem).
    pub code_hover: Signal<Option<CodeHover>>,
    /// The place a rename is for: byte offset, and the name now.
    pub code_rename: Signal<Option<(usize, String)>>,
    /// The language servers' state, for the status bar.
    pub lsp: Signal<LspView>,
    /// Every file's problems, for the Problems pane.
    pub problems: Signal<Vec<(String, Vec<monk_app::lsp::Problem>)>>,
    /// Edits across files waiting for review.
    pub review: Signal<Option<CodeReview>>,
    /// Research writes waiting for review.
    pub plan: Signal<Option<monk_app::research::Plan>>,
    /// The research views' filters and selections.
    pub research: Signal<Research>,
    /// The link whose note previews in a popover, and where.
    pub hover: Signal<Option<Hover>>,
    /// Bumped by every hover change; a delayed show or hide runs only if
    /// it is unchanged.
    pub hover_gen: Signal<u64>,
    /// Bumped by every edit; a scheduled save runs only if it is unchanged.
    pub save_gen: Signal<u64>,
    /// Bumped whenever the vault changes on disk.
    pub rev: Signal<u64>,
    /// The CSS of the snippets that are on (`monk_app::snippets`).
    pub css: Signal<String>,
    /// The agent panel's conversation and waiting proposals.
    pub chat: Signal<monk_app::chat::ChatLog>,
    /// Text to put in the agent's question box, numbered so the box takes
    /// each new one (the research views' "Ask the agent" buttons).
    pub agent_draft: Signal<(u64, String)>,
    /// The agent's worker, started by the first question or review.
    pub chat_handle: Signal<Option<std::rc::Rc<monk_app::chat::ChatHandle>>>,
    /// Bumped to put the cursor in the quick-capture box (the global
    /// capture key, the tray).
    pub capture_focus: Signal<u64>,
    /// The app-wide look (`monk_app::appearance`): theme, mode, accent,
    /// zoom, and the sides' widths.
    pub appearance: Signal<monk_app::appearance::Appearance>,
    /// The user's Monk config folder, where `appearance.toml` and the
    /// installed themes are.
    pub config_dir: Signal<std::path::PathBuf>,
    /// The vault's folder, for themes in its `.obsidian/themes/`.
    pub vault_root: Signal<Option<std::path::PathBuf>>,
    /// The theme's CSS, once it differs from what the page started with.
    pub theme_css: Signal<String>,
    /// Folders closed in the file tree.
    pub collapsed: Signal<std::collections::BTreeSet<String>>,
    /// Search across files, in a project.
    pub grep: Signal<Grep>,
    /// A side being resized: which, where the drag started, its width then.
    pub resizing: Signal<Option<(monk_app::appearance::Which, f64, u32)>>,
    /// When the last Ctrl+scroll zoom step happened.
    pub zoomed_at: Signal<Option<Instant>>,
    /// The GitHub accounts and this folder's, once `gh` has answered.
    pub github: Signal<Option<monk_app::github::GithubStatus>>,
    /// The GitHub pane: the repository's pull requests and issues.
    pub github_work: Signal<GithubWork>,
    /// The terminals, their names and marks (the processes are in the
    /// window's `TermHub`).
    pub terms: Signal<monk_app::terminal::Terminals>,
    /// The terminal panel: shown, its height, maximized.
    pub term_panel: Signal<TermPanel>,
    /// The window's root component: background tasks belong to it, so they
    /// outlive the component that started them (a save after the editor
    /// closed) and never outlive the signals they use.
    pub scope: ScopeId,
}

impl Ui {
    /// Create the signals and share them with every component below.
    pub(crate) fn provide() -> Ui {
        // Tests and windows name the config folder through the recent list.
        let config_dir = try_consume_context::<crate::ui::vaults::RecentStore>()
            .map_or_else(monk_app::recent::config_dir, |r| r.0.dir().to_path_buf());
        let ui = Ui {
            files: use_signal(Vec::new),
            notes: use_signal(Vec::new),
            view: use_signal(View::default),
            layout: use_signal(monk_app::layout::Layout::default),
            status: use_signal(Status::default),
            toasts: use_signal(VecDeque::new),
            modal: use_signal(Modal::default),
            panel: use_signal(Panel::default),
            search: use_signal(String::new),
            edit: use_signal(|| None),
            completion: use_signal(|| None),
            source: use_signal(|| false),
            infographic: use_signal(|| None),
            source_doc: use_signal(|| None),
            source_gen: use_signal(|| 0),
            code: use_signal(|| None),
            code_chunks: use_signal(Vec::new),
            code_caret: use_signal(|| (0, 0, 1)),
            code_bar: use_signal(|| None),
            code_list: use_signal(|| None),
            code_items: use_signal(Vec::new),
            code_actions: use_signal(Vec::new),
            code_incomplete: use_signal(|| false),
            code_req: use_signal(|| 0),
            code_hover: use_signal(|| None),
            code_rename: use_signal(|| None),
            lsp: use_signal(LspView::default),
            problems: use_signal(Vec::new),
            review: use_signal(|| None),
            plan: use_signal(|| None),
            research: use_signal(|| Research {
                min_weight: 1,
                min_similarity: 60,
                ..Research::default()
            }),
            agent_draft: use_signal(|| (0, String::new())),
            hover: use_signal(|| None),
            hover_gen: use_signal(|| 0),
            save_gen: use_signal(|| 0),
            rev: use_signal(|| 0),
            css: use_signal(String::new),
            chat: use_signal(monk_app::chat::ChatLog::default),
            chat_handle: use_signal(|| None),
            capture_focus: use_signal(|| 0),
            appearance: use_signal(|| monk_app::appearance::Appearance::load(&config_dir)),
            config_dir: use_signal(|| config_dir.clone()),
            vault_root: use_signal(|| {
                try_consume_context::<crate::session::Session>().map(|s| s.app.root().to_path_buf())
            }),
            theme_css: use_signal(String::new),
            collapsed: use_signal(Default::default),
            grep: use_signal(Grep::default),
            resizing: use_signal(|| None),
            zoomed_at: use_signal(|| None),
            github: use_signal(|| None),
            github_work: use_signal(GithubWork::default),
            terms: use_signal(Default::default),
            term_panel: use_signal(TermPanel::default),
            scope: current_scope_id(),
        };
        use_context_provider(crate::actions::terminal::TermHub::default);
        use_context_provider(|| ui)
    }

    /// Run `task` in the window's root scope (see [`Ui::scope`]).
    pub(crate) fn spawn(self, task: impl Future<Output = ()> + 'static) {
        Runtime::current().spawn(self.scope, task);
    }

    pub(crate) fn toast(mut self, text: impl Into<String>, error: bool) {
        let mut toasts = self.toasts.write();
        let id = toasts.back().map_or(0, |t| t.id + 1);
        toasts.push_back(Toast {
            id,
            text: text.into(),
            error,
            until: Instant::now() + TOAST_TIME,
        });
    }

    pub(crate) fn error(self, text: impl Into<String>) {
        self.toast(text, true);
    }

    /// The open note's text, if a note is open.
    pub(crate) fn note(&self) -> Option<NoteDoc> {
        match &*self.view.peek() {
            View::Note(n) => Some(n.clone()),
            _ => None,
        }
    }
}
