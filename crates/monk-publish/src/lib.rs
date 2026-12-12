//! Publishing (docs/adr/0010): a static site from the notes marked
//! `publish: true`, and single notes exported as a self-contained HTML page
//! (and from there to PDF).
//!
//! The site loads nothing from elsewhere: no CDN, no remote fonts or
//! images, and a Content-Security-Policy that allows only its own files.
//! A link to a note that is not published shows only its text (no link,
//! path or content), and `%%comments%%` are dropped, so a page never
//! reveals a private note or a hidden remark.

pub mod bundle;
mod html;
mod infographic;
mod pdf;
mod views;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use base64::Engine;
use monk_core::{MONK_DIR, Note, NoteId};
use monk_editor::render::{Node, plain_text, render_at};
use monk_graph::map::{MapEdge, MapNode, NodeKind, Subgraph};
use monk_vault::{EditError, FileKind, Resolver, Target, Vault, VaultError};
use regex::Regex;
use serde::Serialize;

use crate::html::{Links, Writer, escape, text_of};

pub use infographic::{Infographic, SourceRef, Tile, export_infographic, infographic};
pub use pdf::{find_browser, print_pdf};

/// What an export's ` ```base ` and ` ```chart ` blocks may use.
#[derive(Default)]
pub struct ExportOptions<'a> {
    /// The harness graph, read-only, for Cypher charts; without it they
    /// show as code.
    pub graph: Option<&'a monk_graph::Relate>,
    /// Today and now; the current UTC day when `None`.
    pub clock: Option<monk_vault::base::Clock>,
}

const STYLE: &str = include_str!("style.css");
const SEARCH_JS: &str = include_str!("search.js");
/// Marks a folder `monk publish` made, so it may be replaced next time.
pub const MARKER: &str = ".monk-site";
/// Pages may load only the site's own files.
const SITE_CSP: &str = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'";
/// An export is one file: its style and images are inside it.
const EXPORT_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'";
/// Page names the site uses itself.
const RESERVED: &[&str] = &["index", "search", "graph", "style", "search-index"];
/// Characters of a note's text kept in the search index.
const INDEX_CHARS: usize = 5000;

static COMMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)%%.*?(?:%%|\z)").expect("valid regex"));

/// Why a site, export or bundle could not be made.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    /// Opening or scanning a vault failed.
    #[error(transparent)]
    Vault(#[from] VaultError),
    /// Reading a vault file failed.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// A file or folder could not be written.
    #[error("cannot write {path}: {source}")]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
    /// Nothing was written, and why.
    #[error("{0}")]
    Refused(String),
}

/// How [`build_site`] builds a site.
#[derive(Debug, Clone, Default)]
pub struct SiteOptions {
    /// Site title, shown on every page.
    pub title: String,
    /// The note shown on the home page; it must be published.
    pub home: Option<NoteId>,
    /// Publish every note except those marked `publish: false`.
    pub all: bool,
}

/// One published note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageInfo {
    /// The note.
    pub id: NoteId,
    /// The note's title.
    pub title: String,
    /// Relative URL, e.g. `projects-monk.html`.
    pub url: String,
}

/// A built site, in memory until [`Site::write`].
#[derive(Debug, Default)]
pub struct Site {
    /// Site-relative path -> content.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The published notes.
    pub pages: Vec<PageInfo>,
    /// Attachments copied (vault paths).
    pub assets: Vec<String>,
    /// Links shown as plain text because their note is not published (or
    /// does not exist).
    pub hidden_links: usize,
}

/// A note's `publish` property: `Some(true)`, `Some(false)`, or `None`
/// when it has none.
pub fn publish_flag(note: &Note) -> Option<bool> {
    match note.frontmatter.get("publish")? {
        serde_json::Value::Bool(b) => Some(*b),
        serde_json::Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" => Some(true),
            "false" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Build the site from a fresh scan of `vault`.
pub fn build_site(vault: &Vault, notes: &[Note], opts: &SiteOptions) -> Result<Site, PublishError> {
    let mut published: Vec<&Note> = notes
        .iter()
        .filter(|n| match publish_flag(n) {
            Some(flag) => flag,
            None => opts.all,
        })
        .collect();
    published.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then(a.id.cmp(&b.id))
    });

    let mut urls: HashMap<NoteId, String> = HashMap::new();
    let mut taken: HashSet<String> = RESERVED.iter().map(|r| (*r).to_owned()).collect();
    let mut by_id: Vec<&Note> = published.clone();
    by_id.sort_by(|a, b| a.id.cmp(&b.id)); // stable names whatever the titles
    for n in &by_id {
        let name = free_name(&html::slug(n.id.as_str()), &mut taken);
        urls.insert(n.id.clone(), format!("{name}.html"));
    }

    let resolver = Resolver::new(notes);
    let attachments = Attachments::of(vault)?;
    let mut site = Site::default();
    let mut assets = AssetTable::default();

    // Backlinks and graph edges between published notes.
    let mut backlinks: HashMap<NoteId, BTreeSet<&NoteId>> = HashMap::new();
    let mut edges = BTreeSet::new();
    for l in resolver.resolve_all(notes) {
        let Target::Note(to) = l.target else { continue };
        if l.from == &to || !urls.contains_key(l.from) || !urls.contains_key(&to) {
            continue;
        }
        edges.insert(MapEdge {
            from: l.from.to_string(),
            to: to.to_string(),
            kind: l.link.kind.as_str().to_owned(),
        });
        backlinks.entry(to).or_default().insert(l.from);
    }
    let title_of: HashMap<&NoteId, &str> = published
        .iter()
        .map(|n| (&n.id, n.title.as_str()))
        .collect();

    let mut index = Vec::new();
    let mut home_html = None;
    // Views on a page read the published notes only (docs/adr/0031).
    let visible: Vec<Note> = published.iter().map(|n| (*n).clone()).collect();
    let clock = views::now();
    for note in &published {
        let url = urls[&note.id].clone();
        let nodes = render_at(&strip_comments(&note.body), 0);
        let mut links = SiteLinks {
            vault,
            resolver: &resolver,
            urls: &urls,
            attachments: &attachments,
            dir: folder_of(&note.path).to_owned(),
            assets: &mut assets,
            hidden: 0,
            inline: false,
            views: Some(views::Views {
                notes: &visible,
                this: note,
                clock: clock.clone(),
                graph: None,
            }),
            charts: Vec::new(),
        };
        let article = article(note, &nodes, &mut links);
        site.hidden_links += links.hidden;
        for (path, svg) in std::mem::take(&mut links.charts) {
            site.files.insert(path, svg.into_bytes());
        }

        let mut extra = String::new();
        if !note.tags.is_empty() {
            extra.push_str("<p class=\"tags\">");
            for t in &note.tags {
                extra.push_str(&format!("<span class=\"tag\">#{}</span> ", escape(t)));
            }
            extra.push_str("</p>\n");
        }
        if let Some(from) = backlinks.get(&note.id) {
            extra.push_str(&format!(
                "<section class=\"backlinks\"><h2>Linked from ({})</h2>\n<ul>\n",
                from.len()
            ));
            for id in from {
                extra.push_str(&format!(
                    "<li><a class=\"internal\" href=\"{}\">{}</a></li>\n",
                    escape(&urls[*id]),
                    escape(title_of[id])
                ));
            }
            extra.push_str("</ul></section>\n");
        }
        if opts.home.as_ref() == Some(&note.id) {
            home_html = Some(article.clone());
        }
        site.files.insert(
            url.clone(),
            page(&opts.title, &note.title, &format!("{article}{extra}"), "").into_bytes(),
        );

        let mut text = String::new();
        text_of(&nodes, &mut text);
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        index.push(SearchEntry {
            t: note.title.clone(),
            u: url.clone(),
            g: note.tags.clone(),
            x: text.chars().take(INDEX_CHARS).collect(),
        });
        site.pages.push(PageInfo {
            id: note.id.clone(),
            title: note.title.clone(),
            url,
        });
    }
    if let Some(home) = &opts.home
        && home_html.is_none()
    {
        return Err(PublishError::Refused(format!(
            "the home note {home} is not published; add `publish: true` to it"
        )));
    }

    // Home: the home note, then every page.
    let mut body = home_html.unwrap_or_else(|| format!("<h1>{}</h1>\n", escape(&opts.title)));
    body.push_str(&format!(
        "<section class=\"all\"><h2>All notes ({})</h2>\n<ul>\n",
        site.pages.len()
    ));
    for p in &site.pages {
        body.push_str(&format!(
            "<li><a class=\"internal\" href=\"{}\">{}</a></li>\n",
            escape(&p.url),
            escape(&p.title)
        ));
    }
    body.push_str("</ul></section>\n");
    site.files.insert(
        "index.html".into(),
        page(&opts.title, "Home", &body, "").into_bytes(),
    );

    // Search.
    let search_body = "<h1>Search</h1>\n<input id=\"q\" type=\"search\" placeholder=\"Search notes\" autocomplete=\"off\" autofocus>\n<p id=\"count\" class=\"meta\"></p>\n<ol id=\"results\" class=\"results\"></ol>\n";
    let scripts =
        "<script src=\"search-index.js\"></script>\n<script src=\"search.js\"></script>\n";
    site.files.insert(
        "search.html".into(),
        page(&opts.title, "Search", search_body, scripts).into_bytes(),
    );
    let data = serde_json::to_string(&index).expect("index serializes");
    site.files.insert(
        "search-index.js".into(),
        format!("window.MONK_SEARCH = {};\n", script_safe(&data)).into_bytes(),
    );
    site.files
        .insert("search.js".into(), SEARCH_JS.as_bytes().to_vec());
    site.files
        .insert("style.css".into(), STYLE.as_bytes().to_vec());

    // Graph: the mind map / graph page from `monk map`, linked to pages.
    let graph = Subgraph {
        center: opts.home.as_ref().map(ToString::to_string),
        nodes: published
            .iter()
            .map(|n| MapNode {
                key: n.id.to_string(),
                label: n.title.clone(),
                kind: NodeKind::Note,
                path: None,
                tags: n.tags.clone(),
                depth: None,
            })
            .collect(),
        edges: edges.into_iter().collect(),
        truncated: false,
    };
    let pages = urls
        .iter()
        .map(|(id, u)| (id.to_string(), u.clone()))
        .collect();
    site.files.insert(
        "graph.html".into(),
        monk_view::html(
            &graph,
            &monk_view::HtmlOptions {
                title: opts.title.clone(),
                vault_root: None,
                pages: Some(pages),
            },
        )
        .into_bytes(),
    );

    for (path, url) in &assets.urls {
        site.files.insert(url.clone(), vault.read_bytes(path)?);
        site.assets.push(path.clone());
    }
    Ok(site)
}

impl Site {
    /// Write the site to `out`, replacing an earlier site there. Refuses a
    /// folder among the vault's notes (it would become vault content), the
    /// vault itself or a folder above it, and a non-empty folder that
    /// `monk publish` did not make.
    pub fn write(&self, out: &Path, vault_root: &Path) -> Result<(), PublishError> {
        let root = vault_root
            .canonicalize()
            .map_err(|e| io_err(vault_root, e))?;
        let out = real_path(out).map_err(|e| io_err(out, e))?;
        if root.starts_with(&out) {
            return Err(PublishError::Refused(format!(
                "{} holds the vault; publish to another folder",
                out.display()
            )));
        }
        if out.starts_with(&root) && !out.starts_with(root.join(MONK_DIR)) {
            return Err(PublishError::Refused(format!(
                "{} is among the vault's notes; publish under {MONK_DIR}/ or outside the vault",
                out.display()
            )));
        }
        if out.exists() {
            let ours = out.join(MARKER).is_file();
            let empty = fs::read_dir(&out)
                .map_err(|e| io_err(&out, e))?
                .next()
                .is_none();
            if !ours && !empty {
                return Err(PublishError::Refused(format!(
                    "{} is not empty and was not made by `monk publish`; choose an empty folder",
                    out.display()
                )));
            }
            if ours {
                fs::remove_dir_all(&out).map_err(|e| io_err(&out, e))?;
            }
        }
        for (rel, bytes) in &self.files {
            let path = out.join(rel);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
            }
            fs::write(&path, bytes).map_err(|e| io_err(&path, e))?;
        }
        fs::create_dir_all(&out).map_err(|e| io_err(&out, e))?;
        fs::write(
            out.join(MARKER),
            "Made by `monk publish`, which replaces this folder each time it runs.\n",
        )
        .map_err(|e| io_err(&out, e))?;
        Ok(())
    }
}

/// One note as a self-contained HTML page: style inside, images as `data:`
/// URIs, links to other notes as plain text. Ready to share or print.
pub fn export_note(vault: &Vault, notes: &[Note], id: &NoteId) -> Result<String, PublishError> {
    export_note_with(vault, notes, id, &ExportOptions::default())
}

/// [`export_note`], with the graph and day its views use.
pub fn export_note_with(
    vault: &Vault,
    notes: &[Note],
    id: &NoteId,
    opts: &ExportOptions<'_>,
) -> Result<String, PublishError> {
    let note = notes
        .iter()
        .find(|n| &n.id == id)
        .ok_or_else(|| PublishError::Refused(format!("no note {id}")))?;
    let resolver = Resolver::new(notes);
    let attachments = Attachments::of(vault)?;
    let urls = HashMap::new();
    let mut assets = AssetTable::default();
    let mut links = SiteLinks {
        vault,
        resolver: &resolver,
        urls: &urls,
        attachments: &attachments,
        dir: folder_of(&note.path).to_owned(),
        assets: &mut assets,
        hidden: 0,
        inline: true,
        views: Some(views::Views {
            notes,
            this: note,
            clock: opts.clock.clone().unwrap_or_else(views::now),
            graph: opts.graph,
        }),
        charts: Vec::new(),
    };
    let nodes = render_at(&strip_comments(&note.body), 0);
    let article = article(note, &nodes, &mut links);
    let title = escape(&note.title);
    Ok(format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{EXPORT_CSP}\">\n\
         <meta name=\"generator\" content=\"{GENERATOR}\">\n\
         <title>{title}</title>\n<style>\n{STYLE}</style>\n</head>\n<body class=\"export\">\n\
         <main>\n{article}</main>\n</body>\n</html>\n"
    ))
}

/// The note's article: its title (unless the note starts with the same
/// heading) and its content.
fn article(note: &Note, nodes: &[Node], links: &mut SiteLinks<'_>) -> String {
    let mut w = Writer::new(links);
    let starts_with_title = matches!(
        nodes.first(),
        Some(Node::Heading { level: 1, content }) if plain_text(content).trim() == note.title.trim()
    );
    w.out.push_str("<article>\n");
    if !starts_with_title {
        w.out
            .push_str(&format!("<h1>{}</h1>\n", escape(&note.title)));
    }
    w.nodes(nodes);
    w.out.push_str("</article>\n");
    w.out
}

/// Every page says what made it, in a `generator` tag only (ADR 0024).
const GENERATOR: &str = monk_core::brand::BYLINE;

/// A page of the site.
fn page(site: &str, title: &str, body: &str, scripts: &str) -> String {
    let site = escape(site);
    let title = escape(title);
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{SITE_CSP}\">\n\
         <meta name=\"generator\" content=\"{GENERATOR}\">\n\
         <title>{title} · {site}</title>\n<link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n\
         <header class=\"site\"><a class=\"home\" href=\"index.html\">{site}</a>\
         <nav><a href=\"search.html\">Search</a><a href=\"graph.html\">Graph</a></nav></header>\n\
         <main>\n{body}</main>\n{scripts}</body>\n</html>\n"
    )
}

/// `%%hidden%%` removed (an unclosed `%%` hides the rest, as in Obsidian).
fn strip_comments(body: &str) -> String {
    COMMENT.replace_all(body, "").into_owned()
}

#[derive(Serialize)]
struct SearchEntry {
    t: String,
    u: String,
    g: Vec<String>,
    x: String,
}

/// The vault's non-note files, by path and by file name (lower-cased).
struct Attachments {
    by_path: HashMap<String, String>,
    by_name: HashMap<String, String>,
}

impl Attachments {
    fn of(vault: &Vault) -> Result<Self, VaultError> {
        let mut a = Attachments {
            by_path: HashMap::new(),
            by_name: HashMap::new(),
        };
        for f in vault.files()? {
            // Views and boards name other notes: never published as files.
            if matches!(
                f.kind,
                FileKind::Folder | FileKind::Note | FileKind::Base | FileKind::Canvas
            ) {
                continue;
            }
            let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_lowercase();
            a.by_name.entry(name).or_insert_with(|| f.path.clone());
            a.by_path.insert(f.path.to_lowercase(), f.path);
        }
        Ok(a)
    }

    /// Obsidian's order: the exact path, the path from the note's folder,
    /// then the file name anywhere.
    fn find(&self, target: &str, dir: &str) -> Option<&String> {
        let target = target.trim().trim_start_matches('/');
        let key = target.to_lowercase();
        self.by_path
            .get(&key)
            .or_else(|| self.by_path.get(&normalize(&format!("{dir}/{key}"))?))
            .or_else(|| self.by_name.get(key.rsplit('/').next().unwrap_or(&key)))
    }
}

/// Assets in use: vault path -> URL (site) or data URI (export).
/// A stable short name for generated content (FNV-1a, 64 bits).
fn short_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[derive(Default)]
struct AssetTable {
    urls: BTreeMap<String, String>,
    taken: HashSet<String>,
    inline: HashMap<String, String>,
}

struct SiteLinks<'a> {
    vault: &'a Vault,
    resolver: &'a Resolver<'a>,
    urls: &'a HashMap<NoteId, String>,
    attachments: &'a Attachments,
    dir: String,
    assets: &'a mut AssetTable,
    hidden: usize,
    /// Export: images as data URIs, no other files.
    inline: bool,
    /// What ` ```base ` and ` ```chart ` blocks read; `None` shows them as
    /// code.
    views: Option<views::Views<'a>>,
    /// Chart images a site page made: site path and SVG.
    charts: Vec<(String, String)>,
}

impl SiteLinks<'_> {
    fn note(&self, target: &str) -> Option<NoteId> {
        let relative = normalize(&format!("{}/{target}", self.dir));
        for t in relative.as_deref().into_iter().chain([target]) {
            if let Target::Note(id) = self.resolver.resolve(t) {
                return Some(id);
            }
        }
        None
    }
}

impl Links for SiteLinks<'_> {
    fn block(&mut self, lang: &str, code: &str) -> Option<String> {
        let v = self.views.as_ref()?;
        let today = v.clock.today.clone();
        match v.run(lang, code)? {
            views::Shown::Table(html) => Some(html),
            views::Shown::Chart(data) => {
                let svg = views::chart_svg(&data);
                let src = if self.inline {
                    format!(
                        "data:image/svg+xml;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(svg.as_bytes())
                    )
                } else {
                    // A file of its own: the site's CSP allows only its files,
                    // and an image's own stylesheet still applies inside it.
                    let name = format!("charts/{}.svg", short_hash(&svg));
                    if !self.charts.iter().any(|(p, _)| *p == name) {
                        self.charts.push((name.clone(), svg));
                    }
                    name
                };
                Some(views::chart_figure(&data, &src, &today))
            }
        }
    }

    fn page(&mut self, target: &str) -> Option<String> {
        let url = self.note(target).and_then(|id| self.urls.get(&id).cloned());
        if url.is_none() {
            self.hidden += 1;
        }
        url
    }

    fn asset(&mut self, target: &str) -> Option<String> {
        let path = self.attachments.find(target, &self.dir)?.clone();
        if self.inline {
            if !html::is_image(&path) {
                return None;
            }
            if let Some(uri) = self.assets.inline.get(&path) {
                return Some(uri.clone());
            }
            let bytes = self.vault.read_bytes(&path).ok()?;
            let uri = format!(
                "data:{};base64,{}",
                mime(&path),
                base64::engine::general_purpose::STANDARD.encode(bytes)
            );
            self.assets.inline.insert(path, uri.clone());
            return Some(uri);
        }
        if let Some(url) = self.assets.urls.get(&path) {
            return Some(url.clone());
        }
        let name = path.rsplit('/').next().unwrap_or(&path);
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
        let ext: String = ext
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let stem = free_name(&html::slug(stem), &mut self.assets.taken);
        let url = format!("assets/{stem}.{ext}");
        self.assets.urls.insert(path, url.clone());
        Some(url)
    }
}

fn mime(path: &str) -> &'static str {
    match monk_editor::path::ext_of(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

/// `name`, or `name-2`, `name-3`, ... if taken; marks the result taken.
fn free_name(name: &str, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.to_owned();
    let mut n = 1;
    while !taken.insert(candidate.clone()) {
        n += 1;
        candidate = format!("{name}-{n}");
    }
    candidate
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `a/./b/../c` -> `a/c`; `None` if it climbs out of the vault.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// An absolute path with `..` resolved and symlinks in its existing part
/// followed.
fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let abs = std::path::absolute(path)?;
    let mut clean = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            c => clean.push(c),
        }
    }
    let mut existing = clean.as_path();
    let mut rest = Vec::new();
    while !existing.exists() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return Ok(clean),
        }
    }
    let mut real = existing.canonicalize()?;
    for name in rest.iter().rev() {
        real.push(name);
    }
    Ok(real)
}

fn io_err(path: &Path, source: std::io::Error) -> PublishError {
    PublishError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// JSON inside a script file: no `</script>`-like sequences either.
fn script_safe(json: &str) -> String {
    json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_dropped() {
        assert_eq!(strip_comments("a %%secret [[X]]%% b"), "a  b");
        assert_eq!(strip_comments("a\n%%\nmulti\n%%\nb"), "a\n\nb");
        assert_eq!(strip_comments("a %%unclosed\nrest"), "a ");
    }

    #[test]
    fn paths_normalize_inside_the_vault() {
        assert_eq!(
            normalize("Books/../Concepts/./X.md").as_deref(),
            Some("Concepts/X.md")
        );
        assert_eq!(normalize("../X.md"), None);
        let mut taken = HashSet::new();
        assert_eq!(free_name("a", &mut taken), "a");
        assert_eq!(free_name("a", &mut taken), "a-2");
    }
}
