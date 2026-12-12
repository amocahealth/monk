//! Import notes from other apps' exports: Notion, Logseq and AnyType.
//!
//! An import is planned in full first: every file it would create, as
//! [`FileOp::Put`]s that never replace a file, plus what it skipped and
//! why. `monk import` shows the plan and writes it only with `--apply`.
//! Links between imported pages become `[[wikilinks]]` to where the pages
//! land; attachments are copied and their links follow.

mod anytype;
pub mod dataview;
mod logseq;
mod notion;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::edit::FileOp;
use crate::{Vault, frontmatter};

/// The app an export comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A Notion "Markdown & CSV" export.
    Notion,
    /// A Logseq graph folder.
    Logseq,
    /// An AnyType Markdown export.
    AnyType,
}

impl Source {
    /// The folder an import goes to unless another is named.
    pub fn default_folder(self) -> &'static str {
        match self {
            Source::Notion => "Notion",
            Source::Logseq => "Logseq",
            Source::AnyType => "AnyType",
        }
    }
}

/// Why an import could not be planned.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// Reading the export failed.
    #[error("cannot read {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The export is not what the source writes: not a folder, or missing its
    /// expected layout.
    #[error("{0}")]
    Invalid(String),
}

/// What an import would write.
#[derive(Debug, Default)]
pub struct ImportPlan {
    /// Files to create, in order; none replaces a file.
    pub ops: Vec<FileOp>,
    /// Notes it creates.
    pub notes: usize,
    /// Attachments and other files it creates.
    pub files: usize,
    /// Note types written to `.monk/types/`.
    pub types: Vec<String>,
    /// `(path, why)` for what is left out.
    pub skipped: Vec<(String, String)>,
    /// What was imported but may not look the same, such as frontmatter kept
    /// as text.
    pub warnings: Vec<String>,
}

/// A file an importer produces, at its vault path.
#[derive(Debug, Clone)]
pub(crate) struct Out {
    pub path: String,
    pub content: Vec<u8>,
    pub kind: OutKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutKind {
    Note,
    File,
    Type,
}

/// What an importer hands back.
#[derive(Debug, Default)]
pub(crate) struct Converted {
    pub out: Vec<Out>,
    pub skipped: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

/// Plan importing the export at `src` into the vault folder `into`.
pub fn plan(
    vault: &Vault,
    source: Source,
    src: &Path,
    into: &str,
) -> Result<ImportPlan, ImportError> {
    if !src.is_dir() {
        return Err(ImportError::Invalid(format!(
            "{} is not a folder; unzip the export first",
            src.display()
        )));
    }
    let into = into.trim_matches('/');
    let converted = match source {
        Source::Notion => notion::convert(src, into)?,
        Source::Logseq => logseq::convert(vault, src, into)?,
        Source::AnyType => anytype::convert(src, into)?,
    };
    let mut plan = ImportPlan {
        skipped: converted.skipped,
        warnings: converted.warnings,
        ..ImportPlan::default()
    };
    let mut taken = HashSet::new();
    for o in converted.out {
        if !taken.insert(o.path.to_lowercase()) {
            plan.skipped
                .push((o.path, "two imported files land here".into()));
            continue;
        }
        if vault.root().join(&o.path).exists() {
            plan.skipped.push((o.path, "already in the vault".into()));
            continue;
        }
        match o.kind {
            OutKind::Note => plan.notes += 1,
            OutKind::File => plan.files += 1,
            OutKind::Type => plan.types.push(o.path.clone()),
        }
        plan.ops.push(FileOp::Put {
            path: o.path,
            base_hash: None,
            content: o.content,
        });
    }
    Ok(plan)
}

/// Every file under `dir`, as `/`-separated paths relative to it, sorted;
/// hidden files and folders left out.
pub(crate) fn walk(dir: &Path) -> Result<Vec<String>, ImportError> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
    {
        let entry = entry.map_err(|e| ImportError::Invalid(e.to_string()))?;
        if entry.file_type().is_file() {
            let rel = entry.path().strip_prefix(dir).expect("under dir");
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    out.sort();
    Ok(out)
}

pub(crate) fn read(dir: &Path, rel: &str) -> Result<Vec<u8>, ImportError> {
    let path = dir.join(rel);
    fs::read(&path).map_err(|source| ImportError::Io { path, source })
}

pub(crate) fn read_text(dir: &Path, rel: &str) -> Result<String, ImportError> {
    Ok(String::from_utf8_lossy(&read(dir, rel)?).into_owned())
}

/// `a/b` joined under `into`.
pub(crate) fn under(into: &str, rel: &str) -> String {
    if into.is_empty() {
        rel.to_owned()
    } else {
        format!("{into}/{rel}")
    }
}

/// `%20` and friends decoded; invalid escapes kept.
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `target` relative to the folder `dir`, with `.` and `..` worked out.
pub(crate) fn join(dir: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for p in target.split('/') {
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

pub(crate) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}

/// `path`, or `path` with ` 2`, ` 3`… before the extension, whichever is
/// not in `taken` (case ignored); recorded as taken.
pub(crate) fn unique(path: String, taken: &mut HashSet<String>) -> String {
    if taken.insert(path.to_lowercase()) {
        return path;
    }
    let (stem, ext) = match path.rsplit_once('.') {
        Some((s, e)) if !e.contains('/') => (s.to_owned(), format!(".{e}")),
        _ => (path.clone(), String::new()),
    };
    (2..)
        .map(|n| format!("{stem} {n}{ext}"))
        .find(|p| taken.insert(p.to_lowercase()))
        .expect("some number is free")
}

static MD_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!?)\[([^\]\n]*)\]\(([^)\n]+)\)").expect("valid regex"));

/// Markdown links between the export's files, re-pointed: `from` is the
/// source path of the file holding them, `moved` maps source paths to
/// vault paths. A link to a page becomes `[[page|text]]`, one to a file
/// `![[file]]` (or `[[file|text]]`); others are left alone.
pub(crate) fn rewrite_links(text: &str, from: &str, moved: &HashMap<String, String>) -> String {
    let lower: HashMap<String, &String> =
        moved.iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
    MD_LINK
        .replace_all(text, |c: &regex::Captures<'_>| {
            let (bang, label, raw) = (&c[1], &c[2], c[3].trim());
            let raw = raw.split_once(" \"").map_or(raw, |(t, _)| t);
            let raw = raw.trim_start_matches('<').trim_end_matches('>');
            if raw.contains("://") || raw.starts_with("mailto:") || raw.starts_with('#') {
                return c[0].to_owned();
            }
            let (path, frag) = raw
                .split_once('#')
                .map_or((raw, None), |(p, f)| (p, Some(f)));
            let Some(src) = join(folder_of(from), &percent_decode(path)) else {
                return c[0].to_owned();
            };
            let Some(to) = moved
                .get(&src)
                .or_else(|| lower.get(&src.to_lowercase()).copied())
            else {
                return c[0].to_owned();
            };
            wiki(
                to,
                frag.map(percent_decode).as_deref(),
                label,
                !bang.is_empty(),
            )
        })
        .into_owned()
}

/// A wikilink to the vault path `to`.
pub(crate) fn wiki(to: &str, heading: Option<&str>, label: &str, embed: bool) -> String {
    let is_note = to.to_ascii_lowercase().ends_with(".md");
    let target = if is_note { &to[..to.len() - 3] } else { to };
    let base = target.rsplit('/').next().unwrap_or(target);
    let heading = heading
        .filter(|h| !h.is_empty())
        .map(|h| format!("#{h}"))
        .unwrap_or_default();
    let bang = if embed || (!is_note && is_image(to)) {
        "!"
    } else {
        ""
    };
    let label = label.trim();
    if label.is_empty() || label == base || label == target || bang == "!" {
        format!("{bang}[[{target}{heading}]]")
    } else {
        format!("{bang}[[{target}{heading}|{label}]]")
    }
}

fn is_image(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".bmp", ".avif",
    ]
    .iter()
    .any(|e| lower.ends_with(e))
}

/// `body` with frontmatter holding `props`, in order.
pub(crate) fn with_props(body: &str, props: &[(String, Value)]) -> String {
    let mut text = body.to_owned();
    for (k, v) in props {
        text = frontmatter::set_property(&text, k, v);
    }
    text
}

/// A note type definition with these properties, as `.monk/types/` holds it.
pub(crate) fn type_toml(props: &[(String, monk_core::PropType)]) -> String {
    let mut out =
        String::from("# Imported. See docs/vault-format.md#properties-and-types\n\n[properties]\n");
    for (name, ty) in props {
        let key = serde_json::to_string(name).expect("a string serializes");
        out.push_str(&format!("{key} = \"{}\"\n", ty.as_str()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(percent_decode("My%20Note%2Fx.md%zz"), "My Note/x.md%zz");
        assert_eq!(join("a/b", "../c/./d.md").as_deref(), Some("a/c/d.md"));
        assert_eq!(join("", "../x"), None);
        let mut taken = HashSet::new();
        assert_eq!(unique("A/b.md".into(), &mut taken), "A/b.md");
        assert_eq!(unique("a/B.md".into(), &mut taken), "a/B 2.md");
        let moved: HashMap<String, String> = [
            ("Pages/Dune 1a.md".to_owned(), "N/Pages/Dune.md".to_owned()),
            ("Pages/img.png".to_owned(), "N/Pages/img.png".to_owned()),
        ]
        .into();
        assert_eq!(
            rewrite_links(
                "[Dune](Dune%201a.md#Plot) ![x](img.png) [w](https://x.org/a.md) [o](Other.md)",
                "Pages/Index.md",
                &moved
            ),
            "[[N/Pages/Dune#Plot]] ![[N/Pages/img.png]] [w](https://x.org/a.md) [o](Other.md)"
        );
        assert_eq!(
            wiki("N/Dune.md", None, "the book", false),
            "[[N/Dune|the book]]"
        );
    }
}
