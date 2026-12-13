//! What the side panes show for the open note: outgoing links, unlinked
//! mentions and saved versions (with restore). Also bookmarks
//! (`.monk/bookmarks.toml`) and the recently opened notes
//! (`.monk/workspace.json`; a project keeps both in its state folder,
//! docs/adr/0026). Those two are Monk's own files, not vault notes, so they
//! are written here directly (atomically), not as patches.

use std::path::PathBuf;

use monk_vault::diff::{Hunk, line_diff};
use monk_vault::history::Snapshot;
use monk_vault::mentions::{Mention, find_mentions};
use monk_vault::{Applied, Patch, Resolver, Target};
use serde::{Deserialize, Serialize};

use crate::layout::{Layout, is_app_tab};
use crate::{App, AppError};

/// A link from the open note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outgoing {
    /// As written (with `#heading` when there is one).
    pub target: String,
    /// The note or file it reaches; `None` when nothing has that name.
    pub path: Option<String>,
    /// It is an embed (`![[...]]`).
    pub embed: bool,
    /// The frontmatter property it is the value of.
    pub via: Option<String>,
}

impl App {
    /// The links in note `path`, in order, each once.
    pub fn outgoing(&self, path: &str) -> Vec<Outgoing> {
        let notes = self.notes();
        let Some(note) = notes.iter().find(|n| n.path == path) else {
            return Vec::new();
        };
        let resolver = Resolver::new(&notes);
        let mut out: Vec<Outgoing> = Vec::new();
        for l in &note.links {
            let target = match &l.heading {
                Some(h) => format!("{}#{h}", l.target),
                None => l.target.clone(),
            };
            if out.iter().any(|o| o.target == target) {
                continue;
            }
            let reached = l
                .file
                .clone()
                .or_else(|| match resolver.resolve(&l.target) {
                    Target::Note(id) => notes.iter().find(|n| n.id == id).map(|n| n.path.clone()),
                    Target::Missing(_) => None,
                });
            out.push(Outgoing {
                target,
                path: reached,
                embed: l.kind == monk_core::LinkKind::Embed,
                via: l.via.clone(),
            });
        }
        out
    }

    /// Places in other notes that name note `path` (its title, file name
    /// or an alias) without linking to it.
    pub fn mentions(&self, path: &str) -> Vec<Mention> {
        let notes = self.notes();
        let Some(note) = notes.iter().find(|n| n.path == path) else {
            return Vec::new();
        };
        find_mentions(note, &notes, |p| {
            self.vault.read_text(p).ok().map(|(t, _)| t)
        })
    }

    /// Saved versions of `path`, newest first.
    pub fn versions(&self, path: &str) -> Result<Vec<Snapshot>, AppError> {
        let mut snaps = self
            .vault
            .history()
            .of(path)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        snaps.sort_by_key(|s| std::cmp::Reverse(s.at));
        Ok(snaps)
    }

    /// What restoring version `hash` of `path` would change: the hunks from
    /// the current text to that version.
    pub fn version_diff(&self, path: &str, hash: &str) -> Result<Vec<Hunk>, AppError> {
        let old = self.version_text(hash)?;
        let (current, _) = self.vault.read_text(path)?;
        Ok(line_diff(&current, &old))
    }

    /// Put version `hash` back as `path`'s text: a hash-checked patch, the
    /// current version saved to the history first.
    pub fn restore_version(&self, path: &str, hash: &str) -> Result<Applied, AppError> {
        let old = self.version_text(hash)?;
        let (current, _) = self.vault.read_text(path)?;
        if current == old {
            return Ok(Applied::Skipped("it already has this content".into()));
        }
        Ok(self.vault.apply_patch(&Patch::new(path, &current, old))?)
    }

    fn version_text(&self, hash: &str) -> Result<String, AppError> {
        let bytes = self
            .vault
            .history()
            .read(hash)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        String::from_utf8(bytes).map_err(|_| AppError::Invalid("that version is not text".into()))
    }

    /// A note picked at random, never `not` when there is another.
    pub fn random_note(&self, not: Option<&str>) -> Option<String> {
        let notes = self.notes();
        let pool: Vec<&str> = notes
            .iter()
            .map(|n| n.path.as_str())
            .filter(|p| Some(*p) != not)
            .collect();
        if pool.is_empty() {
            return notes.first().map(|n| n.path.clone());
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize);
        Some(pool[nanos % pool.len()].to_owned())
    }

    fn monk_file(&self, name: &str) -> PathBuf {
        self.state_dir().join(name)
    }

    /// Bookmarked files, in the order they were added.
    pub fn bookmarks(&self) -> Vec<String> {
        std::fs::read_to_string(self.monk_file(BOOKMARKS))
            .ok()
            .and_then(|t| toml::from_str::<Bookmarks>(&t).ok())
            .map(|b| b.items.into_iter().map(|i| i.path).collect())
            .unwrap_or_default()
    }

    /// Bookmark `path`, or remove its bookmark. Returns whether it is
    /// bookmarked now.
    pub fn toggle_bookmark(&self, path: &str) -> Result<bool, AppError> {
        let mut items = self.bookmarks();
        let on = match items.iter().position(|p| p == path) {
            Some(i) => {
                items.remove(i);
                false
            }
            None => {
                items.push(path.to_owned());
                true
            }
        };
        let file = Bookmarks {
            items: items.into_iter().map(|path| Bookmark { path }).collect(),
        };
        let text = toml::to_string(&file).map_err(|e| AppError::Invalid(e.to_string()))?;
        write_atomic(&self.monk_file(BOOKMARKS), text.as_bytes())?;
        Ok(on)
    }

    /// Notes opened lately, newest first.
    pub fn recent_files(&self) -> Vec<String> {
        self.workspace().recent
    }

    /// Note that `path` was opened.
    pub fn touch_recent(&self, path: &str) -> Result<(), AppError> {
        let mut w = self.workspace();
        w.recent.retain(|p| p != path);
        w.recent.insert(0, path.to_owned());
        w.recent.truncate(RECENT);
        self.save_workspace(&w)
    }

    /// `.monk/workspace.json`, or an empty one. Read entry by entry: a
    /// layout this version cannot read (hand-edited, or from a newer Monk)
    /// is skipped, and the rest is kept.
    pub fn workspace(&self) -> Workspace {
        std::fs::read_to_string(self.monk_file(WORKSPACE))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .map(|v| Workspace::lenient(&v))
            .unwrap_or_default()
    }

    /// Write `.monk/workspace.json`. A file there that is not JSON at all
    /// is kept beside it as `workspace.broken.json` first.
    pub fn save_workspace(&self, w: &Workspace) -> Result<(), AppError> {
        let path = self.monk_file(WORKSPACE);
        if let Ok(old) = std::fs::read_to_string(&path)
            && serde_json::from_str::<serde_json::Value>(&old).is_err()
        {
            write_atomic(&self.monk_file(WORKSPACE_BROKEN), old.as_bytes())?;
        }
        let text = serde_json::to_string_pretty(w).map_err(|e| AppError::Invalid(e.to_string()))?;
        write_atomic(&path, text.as_bytes())
    }

    /// The layout as last left, without tabs of files that are gone.
    pub fn layout(&self) -> Layout {
        let mut l = self.workspace().layout.unwrap_or_default();
        l.retain(|p| self.tab_exists(p));
        l
    }

    fn tab_exists(&self, tab: &str) -> bool {
        is_app_tab(tab) || self.vault.file_path(tab).is_ok_and(|f| f.is_file())
    }

    /// Keep `layout` for the next start.
    pub fn save_layout(&self, layout: &Layout) -> Result<(), AppError> {
        let mut w = self.workspace();
        if w.layout.as_ref() == Some(layout) {
            return Ok(());
        }
        w.layout = Some(layout.clone());
        self.save_workspace(&w)
    }

    /// Save `layout` as the workspace `name` (replacing one of that name).
    pub fn save_named_layout(&self, name: &str, layout: &Layout) -> Result<(), AppError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::Invalid("a workspace needs a name".into()));
        }
        let mut w = self.workspace();
        w.saved.insert(name.to_owned(), layout.clone());
        self.save_workspace(&w)
    }

    /// The workspace `name`, without tabs of files that are gone.
    pub fn named_layout(&self, name: &str) -> Option<Layout> {
        let mut l = self.workspace().saved.remove(name)?;
        l.retain(|p| self.tab_exists(p));
        Some(l)
    }

    /// Forget the saved workspace `name`.
    pub fn delete_named_layout(&self, name: &str) -> Result<(), AppError> {
        let mut w = self.workspace();
        if w.saved.remove(name).is_some() {
            self.save_workspace(&w)?;
        }
        Ok(())
    }

    /// The saved workspaces' names, sorted.
    pub fn layout_names(&self) -> Vec<String> {
        self.workspace().saved.into_keys().collect()
    }
}

const BOOKMARKS: &str = "bookmarks.toml";
const WORKSPACE: &str = "workspace.json";
const WORKSPACE_BROKEN: &str = "workspace.broken.json";
const RECENT: usize = 20;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Bookmarks {
    #[serde(default)]
    items: Vec<Bookmark>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Bookmark {
    path: String,
}

/// The window's state kept between runs (`.monk/workspace.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    /// Notes opened lately, newest first.
    pub recent: Vec<String>,
    /// The tabs and splits as last left.
    pub layout: Option<Layout>,
    /// Layouts saved by name.
    pub saved: std::collections::BTreeMap<String, Layout>,
    /// The terminal panel and its terminals (docs/terminal.md).
    pub terminals: crate::terminal::TerminalsState,
}

impl Workspace {
    fn lenient(v: &serde_json::Value) -> Workspace {
        let layout = |v: &serde_json::Value| serde_json::from_value::<Layout>(v.clone()).ok();
        Workspace {
            recent: v["recent"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            layout: layout(&v["layout"]),
            saved: v["saved"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, l)| Some((k.clone(), layout(l)?)))
                        .collect()
                })
                .unwrap_or_default(),
            terminals: serde_json::from_value(v["terminals"].clone()).unwrap_or_default(),
        }
    }
}

pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), AppError> {
    let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}
