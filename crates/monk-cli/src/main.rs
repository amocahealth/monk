//! `monk`: the command-line front door to a Monk vault.

mod agent;
mod compose;
mod days;
mod exchange;
mod memory;
mod semantic;
mod share;
mod types;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use monk_core::{Config, MONK_DIR, find_vault_root};
use monk_graph::map::{self, MapFilter, MapOptions};
use monk_graph::{IndexOutcome, Params, Relate, index_vault, index_vault_full, queries};
use monk_vault::{
    Applied, Debounce, FileOp, FixPlan, Patch, Resolver, TRASH_DIR, Target, Vault, VaultWatcher,
};
use monk_view::HtmlOptions;
use share::{AutoCommit, conflicts_list, conflicts_resolve, export, git_cmd, publish};

/// How often an index retries when another process holds the graph store.
const LOCK_RETRIES: u32 = 3;

#[derive(Parser)]
#[command(
    name = "monk",
    version,
    about = "A local-first, AI-assisted second brain"
)]
struct Cli {
    /// Vault root. Defaults to the nearest ancestor of the current directory
    /// that holds a `.monk/` folder.
    #[arg(long, global = true, env = "MONK_VAULT")]
    vault: Option<PathBuf>,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Turn a folder of Markdown (new or existing, e.g. an Obsidian vault)
    /// into a Monk vault.
    Init {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Scan the vault and bring the harness graph up to date.
    Index {
        /// Rewrite every note and every link and tag, not only what changed
        /// since the last index (after upgrading Monk, for example).
        #[arg(long)]
        full: bool,
    },
    /// Index, then keep the graph up to date as notes change (Ctrl-C stops).
    Watch {
        /// Wait this long after the last change before re-indexing (ms).
        #[arg(long, default_value_t = 500, value_name = "MS")]
        debounce: u64,
    },
    /// Fix links that still use a renamed note's old name. Shows the changes;
    /// writes them only with --apply.
    FixLinks {
        /// Write the changes to the notes (each is skipped if the note changed
        /// since it was read), then re-index.
        #[arg(long)]
        apply: bool,
    },
    /// Move or rename a note and fix every link to it in one step. Shows the
    /// changes; writes them only with --apply.
    Mv {
        /// What to move: a note (id, title, file name or alias), or the
        /// vault path of a note, attachment or folder.
        note: String,
        /// New vault-relative path. A folder (ending in `/`, or existing)
        /// keeps the name; a note gets `.md` if it is missing.
        to: String,
        /// Move the files and write the link fixes, then re-index.
        #[arg(long)]
        apply: bool,
    },
    /// Move a note or attachment to the vault's `.trash/` folder, as
    /// Obsidian does. Shows what happens; moves only with --apply.
    Rm {
        /// Note (id, file name or alias) or vault-relative file path.
        path: String,
        #[arg(long)]
        apply: bool,
    },
    /// List or restore what is in `.trash/`.
    Trash {
        #[command(subcommand)]
        action: TrashCmd,
    },
    /// List the saved earlier versions of a note (`.monk/history/`).
    History {
        /// Note (id, file name or alias), or the path of a deleted one.
        note: String,
    },
    /// Put an earlier version of a note back. Shows the change; writes it
    /// only with --apply (the current version is saved first).
    Restore {
        /// Note (id, file name or alias), or the path of a deleted one.
        note: String,
        /// Which version: its number in `monk history`, or a hash prefix.
        version: String,
        #[arg(long)]
        apply: bool,
    },
    /// Show what a note links to and what links back to it.
    Links { note: String },
    /// List attachments (every file that is not a note) and the notes that
    /// link or embed them.
    Attachments {
        /// Only the ones no note links or embeds.
        #[arg(long)]
        orphans: bool,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// List places where other notes name a note (its title or an alias)
    /// without linking it. With --link, turn them into links.
    Mentions {
        note: String,
        /// Plan links for all mentions, or for the numbered ones
        /// (`--link 1,3`).
        #[arg(long, num_args = 0.., value_delimiter = ',', value_name = "N")]
        link: Option<Vec<usize>>,
        /// Write the links (needs --link).
        #[arg(long, requires = "link")]
        apply: bool,
    },
    /// Merge note FROM into note INTO: FROM's text is appended, links to it
    /// point at INTO, and FROM goes to the trash. Shows the changes; writes
    /// them only with --apply.
    Merge {
        into: String,
        from: String,
        #[arg(long)]
        apply: bool,
    },
    /// Move a heading's section into a new note in the same folder, leaving
    /// a link behind; links to the heading follow. Shows the changes;
    /// writes them only with --apply.
    Extract {
        note: String,
        heading: String,
        /// Name of the new note (default: the heading).
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        apply: bool,
    },
    /// Show a canvas (`.canvas`): its cards, the notes and files on it and
    /// its edges; or draw it as an offline HTML page.
    Canvas {
        /// The canvas: its vault path or file name (`.canvas` optional).
        file: String,
        #[arg(short, long, value_enum, default_value = "text")]
        format: exchange::CanvasFormat,
        /// Where to write html or json; `-` for stdout. Default for html:
        /// `.monk/views/canvas-<name>.html`.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Open the HTML page in the default browser.
        #[arg(long)]
        open: bool,
    },
    /// Print a note's headings as a tree, with line numbers.
    Outline {
        note: String,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Print the path of a random note.
    Random {
        /// Also open it with the system's default app.
        #[arg(long)]
        open: bool,
    },
    /// Draw a mind map / graph of a note's neighbourhood or the whole vault.
    Map {
        /// Note to center on (id, title or file name). Omit for the most
        /// connected notes of the whole vault.
        note: Option<String>,
        /// How many links away from the note to go (1-5).
        #[arg(short, long, default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..=5))]
        depth: u32,
        /// Maximum number of notes in the map.
        #[arg(long, default_value_t = 300)]
        limit: usize,
        /// Also show tags as nodes.
        #[arg(long)]
        tags: bool,
        /// Only notes with this tag (or a tag nested under it). Repeat for
        /// any of several tags.
        #[arg(long = "tag", value_name = "TAG")]
        only_tags: Vec<String>,
        /// Only notes inside this folder. Repeat for any of several folders.
        #[arg(long = "folder", value_name = "FOLDER")]
        folders: Vec<String>,
        /// Only the notes a saved query (`[queries]` in the config) returns
        /// in its `id` column.
        #[arg(long, value_name = "NAME")]
        query: Option<String>,
        #[arg(short, long, value_enum, default_value_t = MapFormat::Html)]
        format: MapFormat,
        /// Where to write it; `-` for stdout. Default: html goes to
        /// `.monk/views/<note>.html`, the others to stdout.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Open the HTML map in the default browser.
        #[arg(long)]
        open: bool,
    },
    /// Put a thought into the vault: a new note in the inbox, or a line in
    /// today's daily note (`[app] capture` in the config). Reads stdin when
    /// no text is given. Bind it to a desktop shortcut for quick capture.
    Capture { text: Vec<String> },
    /// List note types: those defined in `.monk/types/` and those notes
    /// use (`type: Book`), with how many notes have each and what
    /// properties a definition expects.
    Types {
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Create a note of a type: in the type's folder, from its template,
    /// with `type:` and the type's properties. Property types the vault
    /// does not know yet are added to `.obsidian/types.json`. With
    /// --zettel, a unique note named by the time instead. Shows the note;
    /// creates it only with --apply, and never over an existing one.
    New {
        /// `TYPE TITLE...`, e.g. `Book Dune` (see `monk types`); with
        /// --zettel, an optional title.
        #[arg(value_name = "TYPE TITLE")]
        words: Vec<String>,
        /// A unique note, `YYYYMMDDHHmm[ TITLE].md` (Obsidian's unique note
        /// creator settings, else `[zettel]`).
        #[arg(long)]
        zettel: bool,
        /// Answer a template prompt or fill a `{{NAME}}`: `--var
        /// "Who wrote it?=Frank Herbert"`. Prompts left are asked on a
        /// terminal.
        #[arg(long = "var", value_name = "NAME=VALUE")]
        vars: Vec<String>,
        #[arg(long)]
        apply: bool,
    },
    /// Check notes against their types and the vault's property types:
    /// missing required properties, values of the wrong type, undefined
    /// types. Exits with status 1 when it finds a problem.
    Check {
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Print today's daily note path, creating the note if needed.
    Today,
    /// Print today's (or DATE's) daily note path, creating the note if
    /// needed. Folder, name format and template follow Obsidian's daily
    /// notes settings when the vault has them.
    Daily {
        /// `YYYY-MM-DD`
        date: Option<String>,
    },
    /// Print this week's (or DATE's week's) note path, creating it if needed.
    Week { date: Option<String> },
    /// Print this month's (or DATE's month's) note path, creating it if
    /// needed.
    Month { date: Option<String> },
    /// What is on a day: its daily note, notes whose date properties or
    /// links name it, and tasks with a date on it.
    Day {
        /// `YYYY-MM-DD`, `today` (default), `tomorrow` or `yesterday`.
        date: Option<String>,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// List tasks (`- [ ]` items), soonest due first. QUERY takes
    /// `status:todo|done|in_progress|cancelled|open|all` (default open),
    /// `due:DATE`, `due:before:DATE`, `due:after:DATE`, `due:none`,
    /// `due:any`, `path:FOLDER` and words the task must contain.
    Tasks {
        query: Vec<String>,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Mark a task done (`[x]`, plus `✅ date` with `[tasks] done_date`).
    /// TASK is `PATH:LINE` or words matching one open task. Shows the
    /// change; writes it only with --apply.
    Done {
        #[arg(required = true)]
        task: Vec<String>,
        #[arg(long)]
        apply: bool,
    },
    /// Show a database view of a `.base` file, or of a ` ```base ` block in
    /// a note, as a table, JSON or CSV.
    Base {
        /// Path of the `.base` file or the note, relative to the vault root.
        file: String,
        /// View name (default: the first view).
        #[arg(long)]
        view: Option<String>,
        /// Which ` ```base ` block of the note, from 1 (default: the first).
        #[arg(long)]
        block: Option<usize>,
        #[arg(short, long, value_enum, default_value_t = BaseFormat::Table)]
        format: BaseFormat,
    },
    /// Open the desktop app on this vault (the `monk-app` program).
    App,
    /// Search notes with Obsidian's search syntax; prints matching lines.
    Search {
        /// Words, "phrases", OR, -negation, (groups), /regex/, and the
        /// operators file: path: content: line: block: section: tag: task:
        /// task-todo: task-done: match-case: ignore-case: [property:value]
        #[arg(required = true, num_args = 1.., allow_hyphen_values = true)]
        query: Vec<String>,
        /// Find notes by meaning instead: the query is plain text, matched
        /// against embedded chunks (needs `monk model fetch` once).
        #[arg(long)]
        semantic: bool,
        #[arg(short, long, default_value_t = 10)]
        limit: usize,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Node and edge counts of the harness graph.
    Stats,
    /// Run a Cypher statement against the harness graph, print JSON rows.
    /// Read-only unless --write is given.
    Query {
        cypher: String,
        /// Allow the statement to change the graph. `monk index` rebuilds
        /// vault-derived data, so hand edits to it do not last.
        #[arg(long)]
        write: bool,
    },
    /// Check the toolchain, the vault and the optional Neo4j server.
    Doctor,
    /// Built-in git: commit, history, reviewed pulls, push (docs/adr/0010).
    Git {
        #[command(subcommand)]
        action: GitCmd,
    },
    /// List conflict copies left by sync tools (Syncthing, Dropbox,
    /// Nextcloud, Obsidian, a Monk pull), or resolve one.
    Conflicts {
        #[command(subcommand)]
        action: Option<ConflictsCmd>,
    },
    /// Build a static site from the notes marked `publish: true`.
    Publish {
        /// Output folder (default `[publish] out`, `.monk/site`). Must be
        /// under `.monk/` or outside the vault; it is replaced each time.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Publish every note except those marked `publish: false`.
        #[arg(long)]
        all: bool,
        /// Open the home page in the default browser.
        #[arg(long)]
        open: bool,
    },
    /// Render one note as a self-contained HTML page, or print it to PDF.
    Export {
        /// Note (id, title, file name or alias), for a one-note HTML or
        /// PDF page.
        #[arg(required_unless_present_any = ["bundle", "json"])]
        note: Option<String>,
        /// Output file (default `.monk/exports/<note>.html` or `.pdf`).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Print to PDF with a local headless Chromium (or `MONK_BROWSER`).
        #[arg(long)]
        pdf: bool,
        /// Open the result.
        #[arg(long)]
        open: bool,
        /// Copy the notes (all, or --folder/--tag) and their attachments to
        /// a new folder outside the vault, and check every link still works.
        #[arg(long, value_name = "DIR", conflicts_with_all = ["note", "pdf", "out"])]
        bundle: Option<PathBuf>,
        /// Write the notes, properties, links and tasks as one JSON file
        /// (`-` for stdout).
        #[arg(long, value_name = "FILE", conflicts_with_all = ["note", "pdf", "out"])]
        json: Option<PathBuf>,
        /// Only notes in this folder (with --bundle or --json).
        #[arg(long)]
        folder: Option<String>,
        /// Only notes with this tag or one nested under it.
        #[arg(long)]
        tag: Option<String>,
    },
    /// Import another app's export into the vault: links become
    /// [[wikilinks]], attachments are copied. Shows every file; creates
    /// them only with --apply, and never over an existing file.
    Import {
        #[arg(value_enum)]
        from: exchange::ImportFrom,
        /// The unzipped export (Notion "Markdown & CSV", a Logseq graph
        /// folder, AnyType "Markdown").
        path: PathBuf,
        /// Vault folder to put it in (default: Notion, Logseq or AnyType).
        /// Logseq journals go to the daily notes folder.
        #[arg(long)]
        into: Option<String>,
        #[arg(long)]
        apply: bool,
    },
    /// Copy curated notes into long-term memory (Neo4j), keyed by vault
    /// and note id. Shows what would go; pushes only with --apply.
    Promote {
        /// A scope from [memory.scopes] in .monk/config.toml.
        scope: Option<String>,
        /// Notes with this tag or one nested under it (repeatable).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Notes in this folder or below it; `/` takes every note.
        #[arg(long = "folder")]
        folders: Vec<String>,
        /// This note (repeatable).
        #[arg(long = "id")]
        ids: Vec<String>,
        /// Notes a saved query (`[queries]`) returns in an `id` column.
        #[arg(long = "query")]
        queries: Vec<String>,
        /// Promote note bodies too.
        #[arg(long)]
        with_body: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Run a read-only Cypher query against long-term memory, print JSON
    /// rows. Neo4j refuses writes in it.
    Recall {
        cypher: String,
        /// A parameter, `name=value`; the value is read as JSON if it can be.
        #[arg(short, long = "param")]
        params: Vec<String>,
        /// Rows at most (default: [memory] row_limit).
        #[arg(short, long)]
        limit: Option<usize>,
    },
    /// Ask the agent one question about your notes. It reads freely; any
    /// change it proposes waits for your approval on the terminal.
    Ask {
        question: Vec<String>,
        /// Show Claude's thinking summaries (dimmed, on stderr).
        #[arg(long)]
        thinking: bool,
    },
    /// A conversation with the agent, saved as a session.
    Chat {
        #[arg(long)]
        thinking: bool,
    },
    /// Long-term memory.
    Memory {
        #[command(subcommand)]
        action: MemoryCmd,
    },
    /// Serve Monk's tools to other agents (Claude Code, ...) over MCP on
    /// stdio. Reads answer at once; writes wait for `monk proposals review`.
    Mcp,
    /// Ask the agent a fixed set of questions and score its answers
    /// (citations and required terms). Needs a key; never writes.
    Eval {
        /// An eval set (JSON); default the built-in one about examples/vault.
        #[arg(long)]
        set: Option<PathBuf>,
        /// Run one case by id.
        #[arg(long)]
        only: Option<String>,
    },
    /// Writes that MCP clients proposed, waiting for you.
    Proposals {
        #[command(subcommand)]
        action: Option<ProposalsCmd>,
    },
    /// The local embedding model behind semantic search.
    Model {
        #[command(subcommand)]
        action: ModelCmd,
    },
    /// Notes alike in meaning but not linked, numbered best first.
    /// `--pick` adds the chosen links (dry run unless --apply);
    /// `--dismiss` stops suggesting a pair.
    SuggestLinks {
        /// Pairs scoring at least this, 0..1 (default `[embed]
        /// suggest_min_score`).
        #[arg(long)]
        min_score: Option<f64>,
        /// Suggestions kept for each note at most.
        #[arg(long, default_value_t = 3)]
        per_note: usize,
        #[arg(short, long, default_value_t = 20)]
        limit: usize,
        /// Numbers from the last listing to link: a `[[link]]` is added under
        /// `## Related` in the first note.
        #[arg(long, value_delimiter = ',')]
        pick: Vec<usize>,
        /// Numbers from the last listing never to suggest again.
        #[arg(long, value_delimiter = ',')]
        dismiss: Vec<usize>,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Subcommand)]
enum ProposalsCmd {
    /// Show each proposal and approve, edit or reject it.
    Review,
}

#[derive(Subcommand)]
enum ModelCmd {
    /// Download the pinned model files (about 30 MB) and check them.
    Fetch,
    /// Where the model is and what the graph was embedded with.
    Status,
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Whether Neo4j answers, and what each vault has promoted.
    Status,
}

#[derive(Subcommand)]
enum GitCmd {
    /// Make the vault a git repository (if needed) and let Monk commit to it.
    Init,
    /// Branch, upstream, and uncommitted changes.
    Status,
    /// Commit every change in the vault.
    Commit {
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Commits, newest first; with NOTE, those that changed it.
    Log {
        note: Option<String>,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
    /// Put a note back as it was in a commit. Shows the change; writes it
    /// only with --apply.
    Restore {
        note: String,
        /// Commit (hash prefix, `HEAD~2`, ...), as `monk git log` shows.
        rev: String,
        #[arg(long)]
        apply: bool,
    },
    /// Fetch and show what the upstream would change; with --apply, write
    /// it through reviewed edits and record the merge.
    Pull {
        #[arg(long)]
        apply: bool,
    },
    /// Push to the upstream.
    Push,
    /// Commit, fetch and show incoming changes; with --apply, pull them and
    /// push.
    Sync {
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Subcommand)]
enum ConflictsCmd {
    /// Settle one conflict copy. Shows the change; writes it only with
    /// --apply. The losing file goes to `.trash/`.
    Resolve {
        /// The conflict copy's vault-relative path, as `monk conflicts` lists it.
        copy: String,
        #[arg(long, value_enum)]
        keep: KeepSide,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum KeepSide {
    /// The original; trash the copy.
    Original,
    /// The copy's content; trash the copy.
    Copy,
    /// Add the copy's extra lines to the original (notes only).
    Both,
}

#[derive(Subcommand)]
enum TrashCmd {
    /// Files in `.trash/`, most recently deleted first.
    List,
    /// Put a file back where it was (or at --to). Moves only with --apply.
    Restore {
        /// Path inside `.trash/`, as `monk trash list` prints it.
        path: String,
        /// Restore to this vault-relative path instead.
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BaseFormat {
    Table,
    Json,
    Csv,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum MapFormat {
    /// Interactive page: mind map and graph views, works offline.
    Html,
    /// Mermaid `mindmap` block to paste into a note.
    Mermaid,
    /// Nodes and edges as JSON.
    Json,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Init { path } => init(&path),
        Cmd::Doctor => doctor(cli.vault),
        Cmd::Model { action } => {
            let vault = open_vault(cli.vault).ok();
            let cfg = vault.as_ref().map(|v| v.1.clone()).unwrap_or_default();
            let root = vault.as_ref().map(|v| v.0.as_path());
            match action {
                ModelCmd::Fetch => semantic::model_fetch(root, &cfg),
                ModelCmd::Status => {
                    let relate =
                        root.map(|r| Relate::new(&cfg.graph.relate_bin, cfg.graph_path(r)));
                    semantic::model_status(root, &cfg, relate.as_ref());
                    Ok(())
                }
            }
        }
        cmd => {
            let (root, cfg) = open_vault(cli.vault)?;
            let relate = Relate::new(&cfg.graph.relate_bin, cfg.graph_path(&root));
            run(cmd, &root, &relate)
        }
    }
}

fn run(cmd: Cmd, root: &Path, relate: &Relate) -> Result<()> {
    match cmd {
        Cmd::Index { full } => {
            let vault = Vault::open(root)?;
            let outcome = if full {
                index_vault_full(&vault, relate, LOCK_RETRIES)?
            } else {
                index_vault(&vault, relate, LOCK_RETRIES)?
            };
            print_outcome(&outcome);
            prune_history(&vault, root);
            if let Some(r) =
                semantic::sync_quietly(root, &Config::load(root)?, relate, &outcome.notes)
            {
                semantic::print_report(&r);
            }
            let r = &outcome.report;
            println!(
                "{} links ({} to missing notes), {} tag uses",
                r.links + r.missing_links,
                r.missing_links,
                r.tags
            );
            old_name_hint(&vault, relate, &outcome)?;
        }
        Cmd::FixLinks { apply } => fix_links(root, relate, apply)?,
        Cmd::Mv { note, to, apply } => move_note(root, relate, &note, &to, apply)?,
        Cmd::Rm { path, apply } => trash_file(root, relate, &path, apply)?,
        Cmd::History { note } => history_list(root, &note)?,
        Cmd::Restore {
            note,
            version,
            apply,
        } => restore_version(root, relate, &note, &version, apply)?,
        Cmd::Trash { action } => match action {
            TrashCmd::List => trash_list(root)?,
            TrashCmd::Restore { path, to, apply } => {
                restore_file(root, relate, &path, to.as_deref(), apply)?;
            }
        },
        Cmd::Capture { text } => {
            let text = if text.is_empty() {
                let mut buf = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)?;
                buf
            } else {
                text.join(" ")
            };
            let out = monk_app::App::open(root)?.capture(&text)?;
            let verb = if out.created { "created" } else { "added to" };
            println!("{verb} {}", out.path);
        }
        Cmd::Types { format } => types::types(root, format)?,
        Cmd::New {
            words,
            zettel,
            vars,
            apply,
        } => types::new_note(root, relate, &words, zettel, &vars, apply)?,
        Cmd::Check { format } => types::check(root, format)?,
        Cmd::Today => days::periodic(root, monk_app::Period::Day, None)?,
        Cmd::Daily { date } => days::periodic(root, monk_app::Period::Day, date.as_deref())?,
        Cmd::Week { date } => days::periodic(root, monk_app::Period::Week, date.as_deref())?,
        Cmd::Month { date } => days::periodic(root, monk_app::Period::Month, date.as_deref())?,
        Cmd::Day { date, format } => days::day(root, date.as_deref(), format)?,
        Cmd::Tasks { query, format } => days::tasks(root, &query.join(" "), format)?,
        Cmd::Done { task, apply } => days::done(root, relate, &task.join(" "), apply)?,
        Cmd::Base {
            file,
            view,
            block,
            format,
        } => {
            let app = monk_app::App::open(root)?;
            let is_note = file.to_ascii_lowercase().ends_with(".md");
            let r = match (is_note, block) {
                (false, Some(_)) => {
                    bail!("--block is for a note's ```base blocks, not a .base file")
                }
                (false, None) => app.base(&file, view.as_deref())?,
                (true, Some(0)) => bail!("blocks count from 1"),
                (true, n) => app.base_block(&file, n.unwrap_or(1) - 1, view.as_deref())?,
            };
            print_base(&r, format)?;
        }
        Cmd::Attachments { orphans, format } => compose::attachments(root, orphans, format)?,
        Cmd::Mentions { note, link, apply } => {
            compose::mentions(root, relate, &note, link.as_deref(), apply)?;
        }
        Cmd::Merge { into, from, apply } => compose::merge(root, relate, &into, &from, apply)?,
        Cmd::Extract {
            note,
            heading,
            title,
            apply,
        } => compose::extract(root, relate, &note, &heading, title.as_deref(), apply)?,
        Cmd::Canvas {
            file,
            format,
            out,
            open,
        } => exchange::canvas(root, &file, format, out, open)?,
        Cmd::Outline { note, format } => compose::outline(root, &note, format)?,
        Cmd::Random { open } => compose::random(root, open)?,
        Cmd::App => launch_app(root)?,
        Cmd::Watch { debounce } => watch(root, relate, debounce)?,
        Cmd::Links { note } => {
            let id = queries::find_note(relate, &note)?
                .with_context(|| format!("no note named {note:?}; run `monk index` first?"))?;
            let l = queries::links(relate, &id)?;
            println!("{id}");
            println!("  links to ({}):", l.outgoing.len());
            for (target, exists) in &l.outgoing {
                println!("    {target}{}", if *exists { "" } else { "  (missing)" });
            }
            if !l.by_property.is_empty() {
                println!("  by property:");
                for p in &l.by_property {
                    let at = p.order.map(|o| format!("{}. ", o + 1)).unwrap_or_default();
                    let missing = if p.exists { "" } else { "  (missing)" };
                    println!("    {}: {at}{}{missing}", p.via, p.target);
                }
            }
            println!("  linked from ({}):", l.backlinks.len());
            for source in &l.backlinks {
                println!("    {source}");
            }
        }
        Cmd::Map {
            note,
            depth,
            limit,
            tags,
            only_tags,
            folders,
            query,
            format,
            out,
            open,
        } => {
            let ro = relate.clone().read_only();
            let config = Config::load(root)?;
            let query = match query {
                None => None,
                Some(name) => Some(config.queries.get(&name).cloned().with_context(|| {
                    let names: Vec<&str> = config.queries.keys().map(String::as_str).collect();
                    format!(
                        "no saved query {name:?} in [queries]; saved: {}",
                        if names.is_empty() {
                            "none".into()
                        } else {
                            names.join(", ")
                        }
                    )
                })?),
            };
            let filter = MapFilter {
                tags: only_tags,
                folders,
                query,
            };
            let opts = MapOptions {
                depth,
                limit,
                tags,
                scope: map::scope(&ro, &filter)?,
            };
            let (graph, title, slug) = match &note {
                Some(name) => {
                    let id = queries::find_note(&ro, name)?.with_context(|| {
                        format!("no note named {name:?}; run `monk index` first?")
                    })?;
                    let g = map::neighborhood(&ro, &id, opts)?
                        .with_context(|| format!("note {id:?} vanished from the graph"))?;
                    let title = g.nodes[0].label.clone();
                    (g, title, slug(&id))
                }
                None => {
                    let name = root
                        .canonicalize()
                        .ok()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| "vault".into());
                    (map::whole_vault(&ro, opts)?, name, "vault".to_owned())
                }
            };
            if graph.truncated {
                eprintln!("note: map cut at {limit} notes; raise --limit to see more");
            }
            let text = match format {
                MapFormat::Html => monk_view::html(
                    &graph,
                    &HtmlOptions {
                        title,
                        vault_root: root.canonicalize().ok().map(|p| p.display().to_string()),
                        pages: None,
                    },
                ),
                MapFormat::Mermaid => monk_view::mermaid(&graph, &title),
                MapFormat::Json => monk_view::json(&graph),
            };
            let dest = match (out, format) {
                (Some(p), _) if p.as_os_str() == "-" => None,
                (Some(p), _) => Some(p),
                (None, MapFormat::Html) => Some(
                    root.join(MONK_DIR)
                        .join("views")
                        .join(format!("{slug}.html")),
                ),
                (None, _) => None,
            };
            match &dest {
                None => print!("{text}"),
                Some(path) => {
                    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                        fs::create_dir_all(dir)?;
                    }
                    fs::write(path, &text)
                        .with_context(|| format!("cannot write {}", path.display()))?;
                    println!(
                        "wrote {} ({} nodes, {} links)",
                        path.display(),
                        graph.nodes.len(),
                        graph.edges.len()
                    );
                }
            }
            if open {
                match (&dest, format) {
                    (Some(path), MapFormat::Html) => open_in_browser(path),
                    _ => eprintln!("note: --open needs an HTML map written to a file"),
                }
            }
        }
        Cmd::Search {
            query,
            limit,
            format,
            semantic: true,
        } => semantic::search(root, relate, &query.join(" "), limit, format)?,
        Cmd::Search {
            query,
            limit,
            format,
            semantic: false,
        } => compose::search(root, &query.join(" "), limit, format)?,
        Cmd::SuggestLinks {
            min_score,
            per_note,
            limit,
            pick,
            dismiss,
            apply,
        } => semantic::suggest_links(
            root,
            relate,
            semantic::SuggestArgs {
                min_score,
                per_note,
                limit,
                pick,
                dismiss,
                apply,
            },
        )?,
        Cmd::Stats => println!(
            "{}",
            serde_json::to_string_pretty(&queries::stats(relate)?)?
        ),
        Cmd::Query { cypher, write } => {
            let relate = if write {
                relate.clone()
            } else {
                relate.clone().read_only()
            };
            for row in relate.query(&cypher, &Params::new())? {
                println!("{}", serde_json::to_string(&row)?);
            }
        }
        Cmd::Git { action } => git_cmd(root, relate, action)?,
        Cmd::Conflicts { action } => match action {
            None => conflicts_list(root)?,
            Some(ConflictsCmd::Resolve { copy, keep, apply }) => {
                conflicts_resolve(root, relate, &copy, keep, apply)?;
            }
        },
        Cmd::Publish { out, all, open } => publish(root, out, all, open)?,
        Cmd::Export {
            note,
            out,
            pdf,
            open,
            bundle,
            json,
            folder,
            tag,
        } => match note {
            Some(note) => export(root, &note, out, pdf, open)?,
            None => exchange::export_all(
                root,
                bundle.as_deref(),
                json.as_deref(),
                folder.as_deref(),
                tag.as_deref(),
            )?,
        },
        Cmd::Import {
            from,
            path,
            into,
            apply,
        } => exchange::import(root, relate, from, &path, into.as_deref(), apply)?,
        Cmd::Promote {
            scope,
            tags,
            folders,
            ids,
            queries,
            with_body,
            apply,
        } => memory::promote_cmd(
            root,
            relate,
            memory::ScopeArgs {
                scope,
                tags,
                folders,
                ids,
                queries,
                with_body,
            },
            apply,
        )?,
        Cmd::Recall {
            cypher,
            params,
            limit,
        } => memory::recall_cmd(root, &cypher, &params, limit)?,
        Cmd::Memory {
            action: MemoryCmd::Status,
        } => memory::status_cmd(root)?,
        Cmd::Ask { question, thinking } => {
            let question = question.join(" ");
            anyhow::ensure!(
                !question.trim().is_empty(),
                "ask a question: monk ask \"…\""
            );
            agent::ask(root, relate, &question, thinking)?;
        }
        Cmd::Chat { thinking } => agent::chat(root, relate, thinking)?,
        Cmd::Mcp => agent::mcp(root, relate)?,
        Cmd::Eval { set, only } => agent::eval(root, relate, set.as_deref(), only.as_deref())?,
        Cmd::Proposals { action } => agent::proposals(root, relate, action.is_some())?,
        Cmd::Init { .. } | Cmd::Doctor | Cmd::Model { .. } => unreachable!("handled in main"),
    }
    Ok(())
}

fn print_base(r: &monk_vault::base::BaseResult, format: BaseFormat) -> Result<()> {
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
    let cell = |v: &serde_json::Value| match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a
            .iter()
            .map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_owned))
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    };
    // A summaries line under the columns: `Average: 4` where a column has
    // one, empty elsewhere.
    let summary_cells = |sums: &[monk_vault::base::Summary]| -> Option<Vec<String>> {
        if sums.is_empty() {
            return None;
        }
        Some(
            r.columns
                .iter()
                .map(|c| {
                    sums.iter()
                        .filter(|s| s.key == c.key)
                        .map(|s| format!("{}: {}", s.name, cell(&s.value)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .collect(),
        )
    };
    let shown = |key: &str| r.columns.iter().any(|c| c.key == key);
    match format {
        BaseFormat::Json => println!("{}", serde_json::to_string_pretty(r)?),
        BaseFormat::Csv => {
            let esc = |s: String| {
                if s.contains([',', '"', '\n']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s
                }
            };
            let head: Vec<_> = r.columns.iter().map(|c| esc(c.label.clone())).collect();
            println!("{}", head.join(","));
            for row in &r.rows {
                let cells: Vec<_> = r
                    .columns
                    .iter()
                    .map(|c| esc(cell(&row.values[&c.key])))
                    .collect();
                println!("{}", cells.join(","));
            }
            if let Some(sums) = summary_cells(&r.summaries) {
                let cells: Vec<_> = sums.into_iter().map(esc).collect();
                println!("{}", cells.join(","));
            }
        }
        BaseFormat::Table => {
            let view = &r.views[r.view];
            println!(
                "{} ({}): {} of {} notes",
                view.name,
                view.kind,
                r.rows.len(),
                r.total
            );
            // Lines of the grid: a row of cells, or a group heading.
            enum Line {
                Cells(Vec<String>),
                Rule,
                Heading(String),
            }
            let row_cells = |i: usize| -> Vec<String> {
                r.columns
                    .iter()
                    .map(|c| cell(&r.rows[i].values[&c.key]).chars().take(40).collect())
                    .collect()
            };
            let mut lines = vec![
                Line::Cells(r.columns.iter().map(|c| c.label.clone()).collect()),
                Line::Rule,
            ];
            if r.groups.is_empty() {
                lines.extend((0..r.rows.len()).map(|i| Line::Cells(row_cells(i))));
            } else {
                for g in &r.groups {
                    lines.push(Line::Heading(format!("{} ({})", g.label, g.rows.len())));
                    lines.extend(summary_cells(&g.summaries).map(Line::Cells));
                    lines.extend(g.rows.iter().map(|&i| Line::Cells(row_cells(i))));
                }
            }
            if let Some(sums) = summary_cells(&r.summaries) {
                lines.push(Line::Rule);
                lines.push(Line::Cells(sums));
            }
            let widths: Vec<usize> = (0..r.columns.len())
                .map(|i| {
                    lines
                        .iter()
                        .filter_map(|l| match l {
                            Line::Cells(c) => Some(c[i].chars().count()),
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            for line in &lines {
                match line {
                    Line::Cells(cells) => {
                        let cells: Vec<String> = cells
                            .iter()
                            .zip(&widths)
                            .map(|(c, w)| format!("{c:<w$}"))
                            .collect();
                        println!("{}", cells.join("  ").trim_end());
                    }
                    Line::Rule => {
                        let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
                        println!("{}", rule.join("  "));
                    }
                    Line::Heading(h) => println!("# {h}"),
                }
            }
            for s in r.summaries.iter().filter(|s| !shown(&s.key)) {
                println!("{} {}: {}", s.key, s.name, cell(&s.value));
            }
            if view.date.is_some() {
                println!();
                for d in &r.days {
                    let titles: Vec<&str> =
                        d.rows.iter().map(|&i| r.rows[i].title.as_str()).collect();
                    println!("{}  {}", d.date, titles.join(", "));
                }
                if !r.undated.is_empty() {
                    let titles: Vec<&str> = r
                        .undated
                        .iter()
                        .map(|&i| r.rows[i].title.as_str())
                        .collect();
                    println!("no date     {}", titles.join(", "));
                }
            }
        }
    }
    Ok(())
}

/// Start `monk-app` (next to this binary, else on PATH) on the vault.
fn launch_app(root: &Path) -> Result<()> {
    let name = format!("monk-app{}", env::consts::EXE_SUFFIX);
    let beside = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(&name)))
        .filter(|p| p.is_file());
    let program = beside.unwrap_or_else(|| PathBuf::from(&name));
    std::process::Command::new(&program)
        .arg(root)
        .spawn()
        .with_context(|| {
            format!(
                "cannot start {}; build it with `cargo build -p monk-desktop` (see docs/app.md)",
                program.display()
            )
        })?;
    Ok(())
}

/// A file-name-safe version of a note id: `Projects/My Note` -> `projects-my-note`.
fn slug(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() { "note".into() } else { s }
}

fn open_in_browser(path: &Path) {
    let (cmd, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("cmd", &["/C", "start", ""])
    } else {
        ("xdg-open", &[])
    };
    let spawned = std::process::Command::new(cmd)
        .args(args)
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = spawned {
        eprintln!(
            "note: could not open a browser ({cmd}: {e}); open {} yourself",
            path.display()
        );
    }
}

fn print_outcome(o: &IndexOutcome) {
    for issue in &o.issues {
        eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
    }
    for (path, why) in &o.bad_canvases {
        eprintln!("warning: skipped {path}: not a canvas ({why})");
    }
    let r = &o.report;
    println!(
        "indexed {} notes: {} added, {} updated, {} unchanged, {} removed, {} renamed",
        o.notes.len(),
        r.added,
        r.updated,
        r.unchanged,
        r.removed,
        r.renamed.len()
    );
    if r.rebuilt && r.unchanged + r.updated + r.removed + r.renamed.len() > 0 {
        println!("rewrote every note and link: the graph was indexed by another version of Monk");
    }
    print_renames(o);
}

fn print_renames(o: &IndexOutcome) {
    for (from, to) in &o.report.renamed {
        let edited = if o.report.edited_renames.contains(to) {
            " (edited)"
        } else {
            ""
        };
        println!("  renamed {from} -> {to}{edited}");
    }
}

/// Links in the vault that still use a renamed note's old name.
fn plan_fixes(vault: &Vault, relate: &Relate, notes: &[monk_core::Note]) -> Result<FixPlan> {
    let renames = queries::former_names(&relate.clone().read_only())?;
    if renames.is_empty() {
        return Ok(FixPlan::default());
    }
    Ok(vault.plan_link_fixes(notes, &renames)?)
}

/// Point at `monk fix-links` when links use old names. Returns how many
/// notes have them.
fn old_name_hint(vault: &Vault, relate: &Relate, o: &IndexOutcome) -> Result<usize> {
    let n = plan_fixes(vault, relate, &o.notes)?.patches.len();
    if n > 0 {
        println!(
            "{n} note(s) link to a renamed note by its old name; `monk fix-links` shows the fix"
        );
    }
    Ok(n)
}

fn fix_links(root: &Path, relate: &Relate, apply: bool) -> Result<()> {
    let vault = Vault::open(root)?;
    // Index first: renames since the last index must be known, and the plan
    // must be made from the files as they are now.
    let outcome = index_vault(&vault, relate, LOCK_RETRIES)?;
    print_renames(&outcome);
    let plan = plan_fixes(&vault, relate, &outcome.notes)?;
    for s in &plan.skipped {
        eprintln!("warning: skipped {}: {}", s.path, s.reason);
    }
    if plan.patches.is_empty() {
        println!("no links use an old note name");
        return Ok(());
    }

    let lines = print_patches(&plan.patches);
    if !apply {
        println!(
            "{lines} in {} note(s) would change; run `monk fix-links --apply` to write them",
            plan.patches.len()
        );
        return Ok(());
    }

    let mut written = 0;
    for patch in &plan.patches {
        match vault.apply_patch(patch)? {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", patch.path),
        }
    }
    println!("fixed {written} of {} note(s)", plan.patches.len());
    let after = index_vault(&vault, relate, LOCK_RETRIES)?;
    println!(
        "re-indexed: {} links to missing notes remain",
        after.report.missing_links
    );
    Ok(())
}

/// Print each patch as diff hunks; returns `+added -removed` lines, for
/// the summary line.
fn print_patches(patches: &[Patch]) -> String {
    for patch in patches {
        println!("{}", patch.path);
        print_hunks(&patch.hunks);
    }
    let (a, r) = patches
        .iter()
        .map(Patch::counts)
        .fold((0, 0), |(a, r), (x, y)| (a + x, r + y));
    format!("+{a} -{r} line(s)")
}

/// Unified-diff hunks with line numbers: the old number for a removed line,
/// the new one for added and context lines.
fn print_hunks(hunks: &[monk_vault::diff::Hunk]) {
    use monk_vault::diff::DiffLine;
    for h in hunks {
        println!(
            "  @@ -{},{} +{},{} @@",
            h.old_start, h.old_len, h.new_start, h.new_len
        );
        for (n, line) in h.numbered() {
            let (sign, text) = match line {
                DiffLine::Context(t) => (' ', t),
                DiffLine::Removed(t) => ('-', t),
                DiffLine::Added(t) => ('+', t),
            };
            println!("  {n:>5} {sign} {text}");
        }
    }
}

/// Re-index after a write. The files are already changed, so a failure here
/// is a warning: `monk index` catches up later.
fn reindex(vault: &Vault, relate: &Relate) {
    match index_vault(vault, relate, LOCK_RETRIES) {
        Ok(o) => {
            print_renames(&o);
            println!("re-indexed {} notes", o.notes.len());
        }
        Err(e) => eprintln!("warning: re-index failed ({e}); run `monk index`"),
    }
}

/// The note a user named, from a fresh scan: id, file name or alias, or its
/// path with `.md`.
fn named_note<'a>(notes: &'a [monk_core::Note], name: &str) -> Result<&'a monk_core::Note> {
    let Target::Note(id) = Resolver::new(notes).resolve(name) else {
        bail!("no note named {name:?}");
    };
    Ok(notes
        .iter()
        .find(|n| n.id == id)
        .expect("resolved to a scanned note"))
}

fn move_note(root: &Path, relate: &Relate, name: &str, to: &str, apply: bool) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let rel = name.trim_start_matches("./").trim_end_matches('/');
    let (from, folder) = if !rel.is_empty() && root.join(rel).is_dir() {
        (rel.to_owned(), true)
    } else if !rel.is_empty() && root.join(rel).is_file() {
        (rel.to_owned(), false)
    } else {
        (named_note(&scan.notes, name)?.path.clone(), false)
    };
    let file_name = from.rsplit('/').next().unwrap_or(&from);
    let to = to.trim_start_matches("./");
    let is_note = from.to_ascii_lowercase().ends_with(".md");
    let dest = if to.ends_with('/') || (!to.is_empty() && root.join(to).is_dir()) {
        format!("{}/{file_name}", to.trim_end_matches('/'))
    } else if is_note && !to.to_ascii_lowercase().ends_with(".md") {
        format!("{to}.md")
    } else {
        to.to_owned()
    };
    let plan = vault.plan_path_move(&scan.notes, &from, &dest)?;
    if folder {
        println!("move {from}/ -> {dest}/ ({} file(s))", plan.ops.len());
        for op in &plan.ops {
            if let FileOp::Move { from, to, .. } = op {
                println!("  {from} -> {to}");
            }
        }
    } else {
        println!("move {from} -> {dest}");
    }
    for s in &plan.skipped {
        eprintln!("warning: skipped {}: {}", s.path, s.reason);
    }
    let lines = print_patches(&plan.patches);
    if !apply {
        println!(
            "{lines} in {} note(s) would change; run again with --apply to move and write them",
            plan.patches.len()
        );
        return Ok(());
    }

    let mut not_moved = Vec::new();
    for op in &plan.ops {
        if let Applied::Skipped(why) = vault.apply_op(op)? {
            let FileOp::Move { from, .. } = op else {
                unreachable!("a move plan holds moves")
            };
            not_moved.push(format!("{from}: {why}"));
        }
    }
    let moved = plan.ops.len() - not_moved.len();
    if moved == 0 {
        bail!("not moved: {}", not_moved.join("; "));
    }
    println!("moved {from} -> {dest}");
    // Index before the link fixes: the moved files still have their old
    // content, so the graph sees renames and keeps the notes' identity.
    reindex(&vault, relate);
    if !not_moved.is_empty() {
        for why in &not_moved {
            eprintln!("warning: not moved {why}");
        }
        bail!(
            "{moved} of {} file(s) moved; link fixes were not written. \
             Move the rest with `monk mv`, then run `monk fix-links`",
            plan.ops.len()
        );
    }
    let mut written = 0;
    for patch in &plan.patches {
        match vault.apply_patch(patch)? {
            Applied::Written => written += 1,
            Applied::Skipped(why) => eprintln!("warning: skipped {}: {why}", patch.path),
        }
    }
    if !plan.patches.is_empty() {
        println!("fixed links in {written} of {} note(s)", plan.patches.len());
        reindex(&vault, relate);
    }
    if folder {
        let removed = vault.remove_empty_folders(&from)?;
        if root.join(&from).exists() {
            println!("kept {from}/: it still holds files Monk does not move");
        } else if !removed.is_empty() {
            println!("removed the empty folder {from}/");
        }
    }
    Ok(())
}

fn trash_file(root: &Path, relate: &Relate, name: &str, apply: bool) -> Result<()> {
    let vault = Vault::open(root)?;
    let scan = vault.scan()?;
    let rel = name.trim_start_matches("./");
    let (path, id) = if root.join(rel).is_file() {
        let id = scan
            .notes
            .iter()
            .find(|n| n.path == rel)
            .map(|n| n.id.clone());
        (rel.to_owned(), id)
    } else {
        let note = named_note(&scan.notes, name)?;
        (note.path.clone(), Some(note.id.clone()))
    };
    let op = vault.plan_trash(&path)?;
    let FileOp::Trash { trashed, .. } = &op else {
        unreachable!("plan_trash plans a trash")
    };
    println!("trash {path} -> {TRASH_DIR}/{trashed}");
    if let Some(id) = &id {
        let target = Target::Note(id.clone());
        let mut from: Vec<&str> = Resolver::new(&scan.notes)
            .resolve_all(&scan.notes)
            .into_iter()
            .filter(|l| l.from != id && l.target == target)
            .map(|l| l.from.as_str())
            .collect();
        from.dedup();
        if !from.is_empty() {
            println!(
                "{} note(s) link to it, and will link to a missing note: {}",
                from.len(),
                from.join(", ")
            );
        }
    }
    if !apply {
        println!("run again with --apply to move it to the trash");
        return Ok(());
    }
    match vault.apply_op(&op)? {
        Applied::Written => println!("moved {path} to {TRASH_DIR}/{trashed}"),
        Applied::Skipped(why) => bail!("not moved: {why}"),
    }
    reindex(&vault, relate);
    Ok(())
}

fn trash_list(root: &Path) -> Result<()> {
    let entries = Vault::open(root)?.trash()?;
    if entries.is_empty() {
        println!("the trash is empty");
    }
    for e in entries {
        let when =
            e.at.and_then(|s| chrono::DateTime::from_timestamp(i64::try_from(s).ok()?, 0))
                .map_or_else(
                    || "????-??-?? ??:??".to_owned(),
                    |t| {
                        t.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    },
                );
        if e.original == e.trashed {
            println!("{when}  {}", e.trashed);
        } else {
            println!("{when}  {}  (was {})", e.trashed, e.original);
        }
    }
    Ok(())
}

fn restore_file(
    root: &Path,
    relate: &Relate,
    trashed: &str,
    to: Option<&str>,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let op = vault.plan_restore(trashed, to)?;
    let FileOp::Restore { trashed, to, .. } = &op else {
        unreachable!("plan_restore plans a restore")
    };
    println!("restore {TRASH_DIR}/{trashed} -> {to}");
    if !apply {
        println!("run again with --apply to restore it");
        return Ok(());
    }
    match vault.apply_op(&op)? {
        Applied::Written => println!("restored {to}"),
        Applied::Skipped(why) => bail!("not restored: {why}"),
    }
    reindex(&vault, relate);
    Ok(())
}

/// Apply the history retention policy; a failure only warns.
fn prune_history(vault: &Vault, root: &Path) {
    let cfg = Config::load(root).unwrap_or_default().history;
    match vault.history().prune(cfg.keep_days, cfg.max_mb) {
        Ok(p) if p.snapshots > 0 => println!("history: pruned {} old version(s)", p.snapshots),
        Ok(_) => {}
        Err(e) => eprintln!("warning: could not prune the history: {e}"),
    }
}

/// Save new note versions to the history (`watch`); a failure only warns.
fn snapshot(vault: &Vault, notes: &[monk_core::Note]) {
    if let Err(e) = vault.snapshot_notes(notes, "watch") {
        eprintln!("warning: could not save note history: {e}");
    }
}

/// The vault-relative path a user means by `name`: a note in the vault, or
/// the path of one that only the history still has.
fn history_path(vault: &Vault, name: &str) -> Result<String> {
    let scan = vault.scan()?;
    if let Ok(note) = named_note(&scan.notes, name) {
        return Ok(note.path.clone());
    }
    let rel = name.trim_start_matches("./").trim_start_matches('/');
    let rel = if rel.to_ascii_lowercase().ends_with(".md") {
        rel.to_owned()
    } else {
        format!("{rel}.md")
    };
    if vault.history().latest(&rel)?.is_none() {
        bail!("no note named {name:?}, and no history for {rel}");
    }
    Ok(rel)
}

fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map_or_else(
        || "????-??-?? ??:??:??".to_owned(),
        |t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        },
    )
}

fn history_list(root: &Path, name: &str) -> Result<()> {
    let vault = Vault::open(root)?;
    let path = history_path(&vault, name)?;
    let snaps = vault.history().of(&path)?;
    if snaps.is_empty() {
        println!("no saved versions of {path} yet (`monk watch` and every Monk write save them)");
        return Ok(());
    }
    let current = fs::read(root.join(&path))
        .ok()
        .map(|b| monk_vault::history::hash_of(&b));
    println!("{path}");
    for (i, s) in snaps.iter().enumerate() {
        let mark = if current.as_deref() == Some(s.hash.as_str()) {
            "  (current)"
        } else {
            ""
        };
        println!(
            "  {:>3}  {}  {:<7} {:>8}  {}{mark}",
            i + 1,
            when(s.at),
            s.reason,
            format!("{} B", s.size),
            &s.hash[..12],
        );
    }
    println!("`monk restore {name:?} <number>` puts one back");
    Ok(())
}

fn restore_version(
    root: &Path,
    relate: &Relate,
    name: &str,
    version: &str,
    apply: bool,
) -> Result<()> {
    let vault = Vault::open(root)?;
    let path = history_path(&vault, name)?;
    let snaps = vault.history().of(&path)?;
    let snap = match version.parse::<usize>() {
        Ok(n) if version.len() < 4 => snaps
            .get(n.wrapping_sub(1))
            .with_context(|| format!("{path} has {} saved version(s)", snaps.len()))?,
        _ => {
            let found: Vec<_> = snaps
                .iter()
                .filter(|s| s.hash.starts_with(&version.to_ascii_lowercase()))
                .collect();
            match found[..] {
                [s] => s,
                [] => bail!("no saved version of {path} matches {version:?}"),
                _ => bail!("{version:?} matches several versions; give more of the hash"),
            }
        }
    };
    let old = String::from_utf8(vault.history().read(&snap.hash)?)
        .context("that version is not UTF-8 text")?;
    println!("restore {path} to the version of {}", when(snap.at));
    let current = match vault.read_text(&path) {
        Ok((text, _)) => Some(text),
        Err(monk_vault::EditError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            None
        }
        Err(e) => return Err(e.into()),
    };
    let patch = match &current {
        Some(text) if *text == old => {
            println!("{path} already has this content");
            return Ok(());
        }
        Some(text) => {
            let patch = Patch::new(&path, text, old.clone());
            let lines = print_patches(std::slice::from_ref(&patch));
            println!("{lines} would change");
            Some(patch)
        }
        None => {
            println!("{path} does not exist; it would be created");
            None
        }
    };
    if !apply {
        println!("run again with --apply to write it (the current version is saved first)");
        return Ok(());
    }
    match &patch {
        Some(patch) => match vault.apply_patch(patch)? {
            Applied::Written => println!("restored {path}"),
            Applied::Skipped(why) => bail!("not restored: {why}"),
        },
        None => match vault.write_text(&path, None, &old)? {
            monk_vault::Saved::Written { .. } => println!("restored {path}"),
            monk_vault::Saved::Conflict { .. } => bail!("not restored: {path} exists now"),
        },
    }
    reindex(&vault, relate);
    Ok(())
}

fn watch(root: &Path, relate: &Relate, debounce_ms: u64) -> Result<()> {
    let vault = Vault::open(root)?;
    let cfg = Config::load(root)?;
    // Keep the store open while watching; other `monk` commands write
    // through the server instead of waiting for the lock.
    let _server = cfg
        .graph
        .serve
        .then(|| {
            monk_graph::serve::serve_unless_served(&cfg.graph.relate_bin, &cfg.graph_path(root))
        })
        .flatten();
    // Start watching before the first index, so a save made while it runs
    // is not lost.
    let watcher = VaultWatcher::new(root)?;
    let debounce = Debounce {
        quiet: Duration::from_millis(debounce_ms),
        ..Debounce::default()
    };
    let first = index_vault(&vault, relate, LOCK_RETRIES)?;
    print_outcome(&first);
    prune_history(&vault, root);
    snapshot(&vault, &first.notes);
    // Without a model the watcher just does not embed. A change of
    // `[embed]` is picked up before the next sync.
    let embedding = std::cell::RefCell::new((cfg.clone(), semantic::open(root, &cfg).ok()));
    let embed = |notes: &[monk_core::Note]| {
        let (cfg, embedder) = &mut *embedding.borrow_mut();
        semantic::reload(root, cfg, embedder);
        if let Some(e) = embedder {
            match semantic::sync(root, cfg, relate, notes, e.as_ref()) {
                Ok(r) => semantic::print_report(&r),
                Err(e) => eprintln!("warning: embedding notes failed: {e:#}"),
            }
        }
    };
    embed(&first.notes);
    let mut hinted = old_name_hint(&vault, relate, &first)?;
    println!(
        "watching {} (debounce {debounce_ms} ms, Ctrl-C to stop)",
        root.display()
    );
    let auto = AutoCommit::new(root);
    let mut last_commit = Instant::now();

    loop {
        // With auto-commit on, wake up when the next commit is due even if
        // nothing changes.
        let wait = auto.as_ref().map(|a| {
            a.every
                .saturating_sub(last_commit.elapsed())
                .max(Duration::from_secs(1))
        });
        let asked = Instant::now();
        let batch = watcher.next_batch(debounce, wait)?;
        if let Some(a) = &auto
            && last_commit.elapsed() >= a.every
        {
            a.run();
            last_commit = Instant::now();
        }
        let Some(batch) = batch else {
            match wait {
                // The timeout passed: keep watching.
                Some(w) if asked.elapsed() + Duration::from_millis(50) >= w => continue,
                _ => break, // the watcher shut down
            }
        };
        let started = Instant::now();
        // A failed sync is rolled back by Relate; report it and keep
        // watching, so one bad moment (or a long-held lock) is not fatal.
        let outcome = match index_vault(&vault, relate, LOCK_RETRIES) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("error: re-index failed, will retry on the next change: {e}");
                continue;
            }
        };
        for issue in &outcome.issues {
            eprintln!("warning: skipped {}: {}", issue.path.display(), issue.error);
        }
        snapshot(&vault, &outcome.notes);
        let r = &outcome.report;
        if r.added + r.updated + r.removed + r.renamed.len() == 0 {
            continue; // saved without changing content, or a non-note path
        }
        embed(&outcome.notes);
        let what = match batch.paths.len() {
            _ if batch.rescan => "rescan".to_owned(),
            1..=3 => batch
                .paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            n => format!("{n} paths"),
        };
        println!(
            "{what}: {} added, {} updated, {} removed, {} renamed ({} notes, {} ms)",
            r.added,
            r.updated,
            r.removed,
            r.renamed.len(),
            outcome.notes.len(),
            started.elapsed().as_millis()
        );
        print_renames(&outcome);
        // Say it once per change in the count, not after every save.
        match plan_fixes(&vault, relate, &outcome.notes) {
            Ok(plan) if plan.patches.len() != hinted => {
                hinted = plan.patches.len();
                if hinted > 0 {
                    println!(
                        "{hinted} note(s) link to a renamed note by its old name; `monk fix-links` shows the fix"
                    );
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("warning: could not check for old link names: {e}"),
        }
    }
    Ok(())
}

fn open_vault(flag: Option<PathBuf>) -> Result<(PathBuf, Config)> {
    let root = match flag {
        Some(p) => p,
        None => find_vault_root(&env::current_dir()?)
            .context("not inside a Monk vault: run `monk init` or pass --vault")?,
    };
    if !root.join(MONK_DIR).is_dir() {
        bail!(
            "{} is not a Monk vault (no {MONK_DIR}/): run `monk init` there",
            root.display()
        );
    }
    let cfg = Config::load(&root)?;
    Ok((root, cfg))
}

fn init(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    let monk_dir = path.join(MONK_DIR);
    // `.monk/types/` travels with a vault (in git, say); the config is what
    // makes a folder a Monk vault.
    if monk_dir.join("config.toml").is_file() {
        println!("{} is already a Monk vault", path.display());
        return Ok(());
    }
    fs::create_dir_all(&monk_dir)?;
    Config::default().save(path)?;
    // The graph is derived, history and the trash log are local state, and
    // the env file holds secrets: never commit them.
    let ignore = monk_dir.join(".gitignore");
    if !ignore.exists() {
        fs::write(
            ignore,
            "graph/\nviews/\nhistory/\nsite/\nexports/\napp.lock\nsync.lock\ntrash.jsonl\n*.env\n",
        )?;
    }
    let has_notes = fs::read_dir(path)?
        .flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "md"));
    if !has_notes {
        fs::write(
            path.join("Welcome.md"),
            "# Welcome\n\nThis is your Monk vault. Write Markdown, link notes with \
             [[Wikilinks]], tag them with #tags, then run `monk index`.\n",
        )?;
    }
    println!("initialized Monk vault at {}", path.display());
    println!("next: `monk index` (needs `relate` on PATH), then `monk stats`");
    Ok(())
}

fn doctor(flag: Option<PathBuf>) -> Result<()> {
    let mut problems = 0;
    let mut check = |ok: bool, what: &str, detail: String| {
        println!("[{}] {what}: {detail}", if ok { " ok " } else { "FAIL" });
        if !ok {
            problems += 1;
        }
    };

    let vault = open_vault(flag);
    let (root, cfg) = match &vault {
        Ok((root, cfg)) => (Some(root.clone()), cfg.clone()),
        Err(_) => (None, Config::default()),
    };
    match &vault {
        Ok((root, _)) => check(true, "vault", root.display().to_string()),
        Err(e) => check(false, "vault", e.to_string()),
    }

    let relate = Relate::new(
        &cfg.graph.relate_bin,
        root.as_deref()
            .map(|r| cfg.graph_path(r))
            .unwrap_or_default(),
    );
    match relate.version() {
        Ok(v) => check(true, "relate", v),
        Err(e) => check(false, "relate", e.to_string()),
    }

    match &root {
        Some(root) if cfg.neo4j.enabled => {
            let (ok, detail) = memory::doctor_line(root, &cfg);
            check(ok, "neo4j", detail);
        }
        _ => println!("[skip] neo4j: disabled (set neo4j.enabled = true in .monk/config.toml)"),
    }

    if let Some(root) = &root {
        let (ok, detail) = semantic::doctor_line(root, &cfg);
        println!(
            "[{}] embeddings: {detail}",
            if ok { " ok " } else { "info" }
        );
    }

    let (key, detail) = agent::doctor_line();
    println!("[{}] claude: {detail}", if key { " ok " } else { "info" });

    if problems > 0 {
        bail!("{problems} problem(s) found");
    }
    Ok(())
}
