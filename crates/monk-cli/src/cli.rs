//! The command line: every subcommand and its flags (clap derives the
//! parser and the `--help` text from these doc comments).

use std::path::PathBuf;

use crate::{exchange, types};
use clap::{Subcommand, ValueEnum};

#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// Turn a folder of Markdown (new or existing, e.g. an Obsidian vault)
    /// into a Monk vault.
    Init {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Also add a type pack to the new vault (see `monk types packs`),
        /// e.g. `research`.
        #[arg(long, value_name = "PACK")]
        preset: Option<String>,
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
    /// Add a work by its DOI, arXiv id, PubMed id or ISBN (or a link to
    /// one): looks it up (doi.org, NCBI, Open Library; only the identifier
    /// is sent, the answer kept in .monk/cache/lookup/) and shows the
    /// Source note it makes. Writes only with --apply.
    Cite {
        /// The identifier, e.g. 10.1038/nature14539 or arXiv:1706.03762.
        id: String,
        #[arg(long)]
        apply: bool,
    },
    /// Contradictions among claims and evidence: a note that supports and
    /// opposes the same claim, a claim both supported and opposed, a
    /// hypothesis whose status goes against its evidence, newer evidence
    /// against older support. Most severe first; dismissed ones (in the
    /// app) are left out unless --all.
    Contradictions {
        /// Also those dismissed in the app.
        #[arg(long)]
        all: bool,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Where a claim comes from: the evidence for and against it, what that
    /// was derived from, the experiments, protocols and datasets behind
    /// it, down to the sources. Also its balance and flags.
    Provenance {
        /// The claim (or any note): title, file name or path.
        note: String,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Bridges between fields: concepts and claims that say much the same
    /// thing in different fields (or far apart in one), and concepts that
    /// share a Wikidata or MeSH id. Compares notes with the [embed] model,
    /// on this computer. With --apply N, links suggestion N as same_as
    /// (shown first; written only with --apply).
    Bridges {
        /// Lowest similarity, 0 to 1.
        #[arg(long, default_value_t = 0.6)]
        min: f32,
        /// Link suggestion N (from the list) as same_as.
        #[arg(long, value_name = "N")]
        link: Option<usize>,
        /// With --link: write it.
        #[arg(long)]
        apply: bool,
        /// Dismiss suggestion N: it is not suggested again.
        #[arg(long, value_name = "N")]
        dismiss: Option<usize>,
        #[arg(short, long, value_enum, default_value = "text")]
        format: types::ReportFormat,
    },
    /// Concepts: their fields, Wikidata and MeSH ids, and same_as links.
    Concepts {
        #[command(subcommand)]
        cmd: Option<ConceptsCmd>,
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
        /// Draw the citation graph instead: who cites what (`cites`),
        /// sources cited together (`co-citation`), or notes that cite the
        /// same sources (`coupling`). Works from the vault, without the
        /// graph store; the note and filters are not used.
        #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "cites")]
        cites: Option<CiteMode>,
        /// With --cites: leave out pairs linked fewer times than this.
        #[arg(long, default_value_t = 1)]
        min_weight: usize,
    },
    /// Put a thought into the vault: a new note in the inbox, or a line in
    /// today's daily note (`[app] capture` in the config). Reads stdin when
    /// no text is given. Bind it to a desktop shortcut for quick capture.
    Capture { text: Vec<String> },
    /// List note types: those defined in `.monk/types/` and those notes
    /// use (`type: Book`), with how many notes have each and what
    /// properties a definition expects. `packs` and `add` offer ready-made
    /// sets of types.
    Types {
        #[command(subcommand)]
        action: Option<TypesCmd>,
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
    /// `status:todo|done|in_progress|cancelled|other|open|all` (default
    /// open), `due:DATE`, `due:before:DATE`, `due:after:DATE` (DATE is
    /// `YYYY-MM-DD`, `today`, `tomorrow` or `yesterday`), `due:none`,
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
    /// Draw a note's ` ```chart ` block (bar, line, pie, stat tiles,
    /// timeline...) as SVG, or print its numbers.
    Chart {
        /// Path of the note, relative to the vault root.
        note: String,
        /// Which ` ```chart ` block of the note, from 1 (default: the first).
        #[arg(long)]
        block: Option<usize>,
        #[arg(short, long, value_enum, default_value_t = ChartFormat::Table)]
        format: ChartFormat,
        /// Write to this file instead of standard output.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Draw the SVG in dark colours.
        #[arg(long)]
        dark: bool,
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
        /// A write to the vault through the graph (docs/vfs.md): the
        /// statement is tried and rolled back, and what it changed is shown
        /// as file edits. Writes that do not round-trip to Markdown are
        /// refused. Working memory alone (Entity, Observation, Session)
        /// is written to the graph.
        #[arg(long)]
        write: bool,
        /// With --write: apply the file edits shown.
        #[arg(long, requires = "write")]
        apply: bool,
        /// A `$parameter`, as NAME=VALUE; VALUE is read as JSON when it
        /// parses (`5`, `true`, `["a","b"]`), else as text. Repeatable.
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
    },
    /// Check the toolchain, the vault, the memory store and its Neo4j
    /// backup, the embedding model and the agent's credentials.
    Doctor,
    /// Built-in git: commit, history, reviewed pulls, push (docs/adr/0010).
    Git {
        #[command(subcommand)]
        action: GitCmd,
    },
    /// GitHub through the GitHub CLI: its accounts, and which one this
    /// folder uses for git and gh (docs/github.md). Works outside a vault.
    Github {
        /// The folder to act on. Default: the vault, else the current folder.
        #[arg(long, global = true)]
        folder: Option<PathBuf>,
        #[command(subcommand)]
        action: GithubCmd,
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
        /// A one-page infographic instead of the document: title, summary,
        /// number tiles, charts, key findings and sources (for reports).
        #[arg(long)]
        infographic: bool,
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
    /// [[wikilinks]], attachments are copied. `bib` reads a BibTeX,
    /// BibLaTeX or CSL-JSON file into Source and Author notes; a work the
    /// vault has only gets the properties it leaves empty. Shows every
    /// file; writes only with --apply, and never over a changed file.
    Import {
        #[arg(value_enum)]
        from: exchange::ImportFrom,
        /// The unzipped export (Notion "Markdown & CSV", a Logseq graph
        /// folder, AnyType "Markdown"), or the .bib / .json file. For
        /// `dataview`: a vault folder to convert (default: the whole vault).
        path: Option<PathBuf>,
        /// `dataview`: keep each old query beside its new block, inside a
        /// `%% %%` comment.
        #[arg(long)]
        keep_original: bool,
        /// Vault folder to put it in (default: Notion, Logseq or AnyType).
        /// Logseq journals go to the daily notes folder.
        #[arg(long)]
        into: Option<String>,
        #[arg(long)]
        apply: bool,
    },
    /// Copy curated notes into long-term memory (a local store shared by
    /// your vaults), keyed by vault and note id. Shows what would change;
    /// writes only with --apply.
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
        /// List notes that look ready for long-term memory ([memory.suggest]
        /// weights), numbered; already promoted and dismissed ones are left out.
        #[arg(long, conflicts_with_all = ["scope", "tags", "folders", "ids", "queries"])]
        suggest: bool,
        /// Suggestions shown at most.
        #[arg(short = 'n', long, default_value_t = 20, requires = "suggest")]
        limit: usize,
        /// Promote these suggestions, by number: `--pick 1,3` (a dry run
        /// without --apply).
        #[arg(long, value_delimiter = ',', requires = "suggest")]
        pick: Vec<usize>,
        /// Keep these suggestions off later lists, by number.
        #[arg(
            long,
            value_delimiter = ',',
            requires = "suggest",
            conflicts_with = "pick"
        )]
        dismiss: Vec<usize>,
        #[arg(long)]
        apply: bool,
    },
    /// Run a read-only Cypher query against long-term memory, print JSON
    /// rows. The store is opened read-only, so it refuses writes.
    Recall {
        cypher: String,
        /// A parameter, `name=value`; the value is read as JSON if it can be.
        #[arg(short, long = "param")]
        params: Vec<String>,
        /// Rows at most (default: [memory] row_limit).
        #[arg(short, long)]
        limit: Option<usize>,
        /// Ask the Neo4j backup instead of the local store.
        #[arg(long)]
        neo4j: bool,
    },
    /// Ask the agent one question about your notes. It reads freely; any
    /// change it proposes waits for your approval on the terminal.
    Ask {
        question: Vec<String>,
        /// Show Claude's thinking summaries (dimmed, on stderr).
        #[arg(long)]
        thinking: bool,
    },
    /// Reports the agent writes from your notes (Reports/, approved first).
    Report {
        #[command(subcommand)]
        action: ReportCmd,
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
    /// Composable Relate packs: build `.rl` files from Cypher sources,
    /// check and inspect them, and compose several into one
    /// (docs/packs.md). Needs no vault.
    Pack {
        #[command(subcommand)]
        action: PackCmd,
    },
    /// Long multi-agent missions: a book, a screenplay, a course. A
    /// planner proposes tasks you approve; role sub-agents work them in
    /// parallel over a shared Relate memory; finished pieces come back as
    /// proposals to review (docs/missions.md).
    Mission {
        #[command(subcommand)]
        action: MissionCmd,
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
pub(crate) enum ReportCmd {
    /// Ask the agent for a report over some notes; it waits for your
    /// approval on the terminal before it is written.
    New {
        /// briefing, study-guide, faq, timeline, data-report or
        /// literature-review.
        kind: String,
        /// The notes in a folder (empty: the whole vault).
        #[arg(long, conflicts_with_all = ["tag", "base", "search", "notes"])]
        folder: Option<String>,
        /// The notes with a tag.
        #[arg(long, conflicts_with_all = ["base", "search", "notes"])]
        tag: Option<String>,
        /// The rows of a .base file's view: `Reading.base` or `Reading.base#Board`.
        #[arg(long, conflicts_with_all = ["search", "notes"])]
        base: Option<String>,
        /// The notes a search finds (Obsidian search syntax).
        #[arg(long, conflicts_with = "notes")]
        search: Option<String>,
        /// A note by name or path (repeat for more).
        #[arg(long = "note")]
        notes: Vec<String>,
        /// The report's title (default: its kind and scope).
        #[arg(long)]
        title: Option<String>,
        /// Print the request Monk would send, and send nothing.
        #[arg(long)]
        dry_run: bool,
        /// Show Claude's thinking summaries (dimmed, on stderr).
        #[arg(long)]
        thinking: bool,
    },
    /// Check a report: citations that lead nowhere, and sources changed
    /// since it was written. Exits non-zero if anything is wrong.
    Check {
        /// The report: a name or path.
        note: String,
    },
    /// The vault's reports, newest first.
    List,
}

#[derive(Subcommand)]
pub(crate) enum ProposalsCmd {
    /// Show each proposal and approve, edit or reject it.
    Review,
}

#[derive(Subcommand)]
pub(crate) enum ModelCmd {
    /// Download the pinned model files (about 30 MB) and check them.
    Fetch,
    /// Where the model is and what the graph was embedded with.
    Status,
}

#[derive(Subcommand)]
pub(crate) enum TypesCmd {
    /// The type packs Monk can add to a vault.
    Packs,
    /// Add a pack's type definitions (`.monk/types/`) and templates
    /// (`<templates>/<Pack>/`), and its property types to
    /// `.obsidian/types.json`. Only creates: a file the vault already has
    /// is kept. Shows what it would write; writes only with --apply.
    Add {
        /// The pack, e.g. `research`.
        pack: String,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum ConceptsCmd {
    /// Every concept and field with its ids (the default).
    List,
    /// Look a concept up in Wikidata and MeSH by its title (network: only
    /// the title is sent; answers kept in .monk/cache/lookup/). With
    /// --pick N, plans setting its wikidata and mesh from candidate N;
    /// written only with --apply.
    Lookup {
        /// The concept: title, file name or path.
        note: String,
        #[arg(long, value_name = "N")]
        pick: Option<usize>,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum MemoryCmd {
    /// What each vault has promoted, and the last backup.
    Status,
    /// Print where the memory store is.
    Path,
    /// Copy the memory store to the Neo4j backup ([neo4j] in the config;
    /// TLS for a server on another machine). Shows relate push's plan;
    /// writes only with --apply.
    Backup {
        #[arg(long)]
        apply: bool,
    },
    /// Pull long-term memory back from the Neo4j backup. Shows what it
    /// holds; replaces the memory store only with --apply, keeping the old
    /// one beside it.
    #[command(group(clap::ArgGroup::new("source").required(true).args(["from_neo4j", "from_snapshot"])))]
    Restore {
        /// Pull from the Neo4j backup.
        #[arg(long)]
        from_neo4j: bool,
        /// Copy from a snapshot (`monk memory status` names the newest).
        #[arg(long, value_name = "FILE")]
        from_snapshot: Option<PathBuf>,
        #[arg(long)]
        apply: bool,
    },
    /// Copy the memory store into a single `.rl` file under `snapshots/`,
    /// keeping the newest `[memory] keep_snapshots`.
    Snapshot,
    /// Save the Neo4j backup's password in the OS keychain (read from
    /// standard input, not shown at a terminal); the address and user go
    /// to the env file, the password never does.
    Login {
        /// The server, e.g. neo4j+s://db.example.org (default: the env file's).
        #[arg(long)]
        uri: Option<String>,
        /// The user (default: the env file's, else neo4j).
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum MissionCmd {
    /// The mission templates: built in, and the vault's own
    /// (`.monk/missions/templates/*.toml`).
    Templates,
    /// Start a mission from a template (book, screenplay, curriculum).
    New {
        /// The template.
        template: String,
        /// What the mission is for.
        #[arg(required = true)]
        goal: Vec<String>,
        /// Its title (default: from the goal); its id is made from it.
        #[arg(long)]
        title: Option<String>,
        /// Instructions every sub-agent sees: audience, length, style.
        #[arg(long)]
        brief: Option<String>,
        /// A pack (`.rl`) to compose into its memory first; repeatable.
        #[arg(long)]
        seed: Vec<PathBuf>,
        /// Its token budget (default `[mission] budget_tokens`).
        #[arg(long)]
        budget_tokens: Option<u64>,
    },
    /// Have the planner propose the tasks (if there is no plan yet, or
    /// with --replan), show them, and with --approve let `run` start.
    Plan {
        id: String,
        /// Approve the plan shown.
        #[arg(long)]
        approve: bool,
        /// Plan again: started tasks stay, the rest are proposed anew.
        #[arg(long)]
        replan: bool,
    },
    /// Work the approved plan with role sub-agents until it is done, the
    /// budget is spent or nothing can start. Run it again to resume.
    Run {
        id: String,
        /// Sub-agents at once (default `[mission] max_parallel`).
        #[arg(long)]
        parallel: Option<usize>,
        /// Start at most this many tasks.
        #[arg(long)]
        max_tasks: Option<usize>,
        /// Stop once this task, and what it waits for, is done.
        #[arg(long)]
        until: Option<String>,
    },
    /// A mission's state and plan (default: the newest mission).
    Status { id: Option<String> },
    /// Every mission in the vault.
    List,
    /// A task (its id or `task:…`) or an artifact (`artifact:…`) in full.
    Show { id: String, key: String },
    /// Queue finished pieces as `create_note` proposals; approve them with
    /// `monk proposals review`. Nothing is written until you do.
    Deliver {
        id: String,
        /// Only this task's piece.
        #[arg(long)]
        task: Option<String>,
        /// Queue pieces already queued once again.
        #[arg(long)]
        again: bool,
        /// Queue pieces with open major issues too.
        #[arg(long)]
        force: bool,
    },
    /// Write the mission's memory as a composable pack (`.rl`).
    Pack {
        id: String,
        #[arg(short, long)]
        out: PathBuf,
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum PackCmd {
    /// Build a pack's sources (pack.toml, schema.cypher, data.cypher) into
    /// a `.rl` file, checked against the pack contract.
    Build {
        /// The pack's source folder.
        dir: PathBuf,
        /// The `.rl` file to write; default `<name>.rl` here.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Replace the output if it exists.
        #[arg(long)]
        force: bool,
    },
    /// Check a pack (a `.rl` file, a store folder, or a source folder,
    /// which is built in a temporary place first) against the contract.
    Check { path: PathBuf },
    /// What packs hold: their manifests, nodes by label, relationships by
    /// type, and the keys two or more of them share.
    Inspect {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Merge packs into one on their shared keys. Shows the plan
    /// (order, counts, conflicts); writes `--out` only with --apply.
    Compose {
        /// The packs, `.rl` files or store folders. Order matters only for
        /// conflicts: required packs go first whatever the order.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// The `.rl` file to write.
        #[arg(short, long)]
        out: PathBuf,
        /// Which value stays when two packs disagree on a property.
        #[arg(long, value_enum, default_value_t = PreferArg::Last)]
        prefer: PreferArg,
        /// The composed pack's name; default the output file's name.
        #[arg(long)]
        name: Option<String>,
        /// The composed pack's version.
        #[arg(long, default_value = "1.0")]
        version: String,
        /// One line about the composed pack.
        #[arg(long, default_value = "")]
        description: String,
        /// Replace the output if it exists.
        #[arg(long)]
        force: bool,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum PreferArg {
    /// The pack applied first keeps its value.
    First,
    /// The pack applied last wins.
    Last,
}

#[derive(Subcommand)]
pub(crate) enum GitCmd {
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
pub(crate) enum GithubCmd {
    /// Every account the GitHub CLI is signed in to, and the one this
    /// folder uses.
    Accounts,
    /// Make this folder (and the folders in it) use an account for git
    /// pushes and fetches, gh, and Monk's terminals. gh's own active
    /// account stays as it is unless --gh-default. Without LOGIN, show the
    /// account in use.
    Use {
        /// The account's login, with or without `@`.
        login: Option<String>,
        /// The account's host, when the login is on more than one.
        #[arg(long)]
        host: Option<String>,
        /// Remove this folder's own binding: gh's active account (or a
        /// binding on a folder above) holds again.
        #[arg(long, conflicts_with = "login")]
        clear: bool,
        /// Also make it gh's active account for its host (`gh auth switch`),
        /// for every terminal on this computer.
        #[arg(long)]
        gh_default: bool,
        /// Also set the repository's commit identity (`user.name`,
        /// `user.email` in `.git/config`) to the account's name and its
        /// no-reply address.
        #[arg(long)]
        identity: bool,
    },
    /// The repositories of OWNER (a user or an organization), or of the
    /// folder's account.
    Repos { owner: Option<String> },
    /// Clone OWNER/NAME into a new folder NAME in DIR (default: the current
    /// folder), as the folder's account. Over SSH when gh uses SSH.
    Clone {
        /// `owner/name`.
        repo: String,
        dir: Option<PathBuf>,
    },
    /// Put the folder on GitHub as a new private repository (git is
    /// started and a first commit made when needed), as the folder's
    /// account, and push it. Shows what it will do; runs only with --apply.
    Publish {
        /// The repository's name (default: the folder's name), or owner/name
        /// for an organization.
        #[arg(long)]
        name: Option<String>,
        /// A public repository instead of a private one.
        #[arg(long)]
        public: bool,
        #[arg(long)]
        apply: bool,
    },
    /// The open pull requests of the folder's repository.
    Prs,
    /// The open issues of the folder's repository.
    Issues,
    /// Show an issue (or a pull request) as the note it becomes, in
    /// `GitHub/`, or as an update of the note already imported from it.
    /// Writes it only with --apply.
    Import {
        /// `12`, `#12`, or the issue's or pull request's URL.
        number: String,
        /// A pull request (a URL with `/pull/` says so itself).
        #[arg(long)]
        pr: bool,
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum ConflictsCmd {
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
pub(crate) enum KeepSide {
    /// The original; trash the copy.
    Original,
    /// The copy's content; trash the copy.
    Copy,
    /// Add the copy's extra lines to the original (notes only).
    Both,
}

#[derive(Subcommand)]
pub(crate) enum TrashCmd {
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
pub(crate) enum BaseFormat {
    Table,
    Json,
    Csv,
    /// A chart view as SVG.
    Svg,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ChartFormat {
    Table,
    Json,
    Svg,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum CiteMode {
    Cites,
    CoCitation,
    Coupling,
}

impl CiteMode {
    pub(crate) fn mode(self) -> monk_app::research::model::citegraph::Mode {
        use monk_app::research::model::citegraph::Mode;
        match self {
            CiteMode::Cites => Mode::Cites,
            CiteMode::CoCitation => Mode::CoCitation,
            CiteMode::Coupling => Mode::Coupling,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum MapFormat {
    /// Interactive page: mind map and graph views, works offline.
    Html,
    /// Mermaid `mindmap` block to paste into a note.
    Mermaid,
    /// Nodes and edges as JSON.
    Json,
}
