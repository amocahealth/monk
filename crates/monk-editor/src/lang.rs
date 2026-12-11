//! The languages Monk edits code in: how a file's name picks one, its
//! editing settings (comments, brackets, indent), and its tree-sitter
//! grammar with the grammar's own highlights query (ADR 0027). Grammars
//! are compiled in; a language without one is edited as plain text.
//!
//! Ids are the Language Server Protocol's language identifiers
//! (`rust`, `typescriptreact`, `shellscript`, ...), so a language server
//! is told the same id.

use std::sync::OnceLock;

use tree_sitter::{Language, Query};

use crate::highlight::Class;

/// A grammar ready to parse with, and its highlights query.
pub struct Grammar {
    /// The tree-sitter language.
    pub language: Language,
    /// The highlights query, one capture name per token kind.
    pub query: Query,
    /// The class of each of the query's capture names, by index.
    pub classes: Vec<Option<Class>>,
}

impl std::fmt::Debug for Grammar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grammar")
            .field("patterns", &self.query.pattern_count())
            .finish()
    }
}

/// How a language's grammar is made: the language and its query source.
type Load = fn() -> (Language, String);

/// A language Monk knows.
pub struct Lang {
    /// The LSP language id.
    pub id: &'static str,
    /// Its name, for people.
    pub name: &'static str,
    /// File extensions, lowercase, without the dot.
    pub extensions: &'static [&'static str],
    /// Whole file names (`Cargo.lock`, `.bashrc`).
    pub file_names: &'static [&'static str],
    /// What starts a line comment.
    pub line_comment: Option<&'static str>,
    /// What opens and closes a block comment.
    pub block_comment: Option<(&'static str, &'static str)>,
    /// Pairs that brackets match.
    pub brackets: &'static [(char, char)],
    /// Pairs typed together: the closing one is added after the caret.
    pub auto_close: &'static [(char, char)],
    /// One level of indent.
    pub indent: &'static str,
    load: Option<Load>,
    grammar: OnceLock<Option<Grammar>>,
}

impl std::fmt::Debug for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lang").field("id", &self.id).finish()
    }
}

impl PartialEq for Lang {
    fn eq(&self, other: &Lang) -> bool {
        self.id == other.id
    }
}

impl Eq for Lang {}

const BRACKETS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}')];
const C_LIKE: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\'')];
const JS_LIKE: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
];

/// One row of the [`LANGS`] table.
#[allow(clippy::too_many_arguments)] // a table row, field by field
const fn lang(
    id: &'static str,
    name: &'static str,
    extensions: &'static [&'static str],
    file_names: &'static [&'static str],
    line_comment: Option<&'static str>,
    block_comment: Option<(&'static str, &'static str)>,
    auto_close: &'static [(char, char)],
    indent: &'static str,
    load: Option<Load>,
) -> Lang {
    Lang {
        id,
        name,
        extensions,
        file_names,
        line_comment,
        block_comment,
        brackets: BRACKETS,
        auto_close,
        indent,
        load,
        grammar: OnceLock::new(),
    }
}

const SLASHES: Option<&str> = Some("//");
const HASH: Option<&str> = Some("#");
const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));

fn rust() -> (Language, String) {
    (
        tree_sitter_rust::LANGUAGE.into(),
        tree_sitter_rust::HIGHLIGHTS_QUERY.into(),
    )
}
fn python() -> (Language, String) {
    (
        tree_sitter_python::LANGUAGE.into(),
        tree_sitter_python::HIGHLIGHTS_QUERY.into(),
    )
}
fn javascript() -> (Language, String) {
    (
        tree_sitter_javascript::LANGUAGE.into(),
        [
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            tree_sitter_javascript::HIGHLIGHT_QUERY,
        ]
        .join("\n"),
    )
}
fn typescript() -> (Language, String) {
    (
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        [
            tree_sitter_typescript::HIGHLIGHTS_QUERY,
            tree_sitter_javascript::HIGHLIGHT_QUERY,
        ]
        .join("\n"),
    )
}
fn tsx() -> (Language, String) {
    (
        tree_sitter_typescript::LANGUAGE_TSX.into(),
        [
            tree_sitter_typescript::HIGHLIGHTS_QUERY,
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            tree_sitter_javascript::HIGHLIGHT_QUERY,
        ]
        .join("\n"),
    )
}
fn json() -> (Language, String) {
    (
        tree_sitter_json::LANGUAGE.into(),
        tree_sitter_json::HIGHLIGHTS_QUERY.into(),
    )
}
fn toml() -> (Language, String) {
    (
        tree_sitter_toml_ng::LANGUAGE.into(),
        tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(),
    )
}
fn yaml() -> (Language, String) {
    (
        tree_sitter_yaml::LANGUAGE.into(),
        tree_sitter_yaml::HIGHLIGHTS_QUERY.into(),
    )
}
fn go() -> (Language, String) {
    (
        tree_sitter_go::LANGUAGE.into(),
        tree_sitter_go::HIGHLIGHTS_QUERY.into(),
    )
}
fn c() -> (Language, String) {
    (
        tree_sitter_c::LANGUAGE.into(),
        tree_sitter_c::HIGHLIGHT_QUERY.into(),
    )
}
fn cpp() -> (Language, String) {
    (
        tree_sitter_cpp::LANGUAGE.into(),
        [
            tree_sitter_cpp::HIGHLIGHT_QUERY,
            tree_sitter_c::HIGHLIGHT_QUERY,
        ]
        .join("\n"),
    )
}
fn bash() -> (Language, String) {
    (
        tree_sitter_bash::LANGUAGE.into(),
        tree_sitter_bash::HIGHLIGHT_QUERY.into(),
    )
}
fn html() -> (Language, String) {
    (
        tree_sitter_html::LANGUAGE.into(),
        tree_sitter_html::HIGHLIGHTS_QUERY.into(),
    )
}
fn css() -> (Language, String) {
    (
        tree_sitter_css::LANGUAGE.into(),
        tree_sitter_css::HIGHLIGHTS_QUERY.into(),
    )
}

/// Every language, plain text last.
#[rustfmt::skip]
pub static LANGS: [Lang; 18] = [
    lang("rust", "Rust", &["rs"], &[], SLASHES, C_BLOCK, &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"')], "    ", Some(rust)),
    lang("python", "Python", &["py", "pyi", "pyw"], &[], HASH, None, C_LIKE, "    ", Some(python)),
    lang("javascript", "JavaScript", &["js", "mjs", "cjs"], &[], SLASHES, C_BLOCK, JS_LIKE, "  ", Some(javascript)),
    lang("javascriptreact", "JavaScript JSX", &["jsx"], &[], SLASHES, C_BLOCK, JS_LIKE, "  ", Some(javascript)),
    lang("typescript", "TypeScript", &["ts", "mts", "cts"], &[], SLASHES, C_BLOCK, JS_LIKE, "  ", Some(typescript)),
    lang("typescriptreact", "TypeScript JSX", &["tsx"], &[], SLASHES, C_BLOCK, JS_LIKE, "  ", Some(tsx)),
    lang("json", "JSON", &["json", "jsonc", "code-workspace"], &[".prettierrc", ".babelrc"], SLASHES, C_BLOCK, C_LIKE, "  ", Some(json)),
    lang("toml", "TOML", &["toml"], &["Cargo.lock", "Pipfile"], HASH, None, C_LIKE, "  ", Some(toml)),
    lang("yaml", "YAML", &["yaml", "yml"], &[], HASH, None, C_LIKE, "  ", Some(yaml)),
    lang("go", "Go", &["go"], &[], SLASHES, C_BLOCK, JS_LIKE, "\t", Some(go)),
    lang("c", "C", &["c", "h"], &[], SLASHES, C_BLOCK, C_LIKE, "    ", Some(c)),
    lang("cpp", "C++", &["cpp", "cc", "cxx", "hpp", "hh", "hxx", "ipp"], &[], SLASHES, C_BLOCK, C_LIKE, "    ", Some(cpp)),
    lang("shellscript", "Shell", &["sh", "bash", "zsh"], &[".bashrc", ".bash_profile", ".zshrc", ".profile", "PKGBUILD"], HASH, None, JS_LIKE, "  ", Some(bash)),
    lang("html", "HTML", &["html", "htm", "xhtml"], &[], None, Some(("<!--", "-->")), C_LIKE, "  ", Some(html)),
    lang("css", "CSS", &["css"], &[], None, C_BLOCK, C_LIKE, "  ", Some(css)),
    lang("markdown", "Markdown", &["md", "markdown"], &[], None, Some(("%%", "%%")), &[('(', ')'), ('[', ']'), ('{', '}')], "  ", None),
    lang("dockerfile", "Dockerfile", &["dockerfile"], &["Dockerfile", "Containerfile"], HASH, None, C_LIKE, "  ", None),
    lang("plaintext", "Plain text", &["txt"], &[], None, None, &[], "    ", None),
];

/// Plain text: the language of a file nothing else claims.
pub fn plain() -> &'static Lang {
    &LANGS[LANGS.len() - 1]
}

/// The language with LSP id `id`.
pub fn by_id(id: &str) -> Option<&'static Lang> {
    LANGS.iter().find(|l| l.id == id)
}

/// The language of the file at `path` (a vault path or a file name),
/// plain text when none claims it.
pub fn for_path(path: &str) -> &'static Lang {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if let Some(l) = LANGS.iter().find(|l| l.file_names.contains(&name)) {
        return l;
    }
    let ext = name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, e)| e.to_ascii_lowercase());
    ext.and_then(|e| LANGS.iter().find(|l| l.extensions.contains(&e.as_str())))
        .unwrap_or_else(plain)
}

impl Lang {
    /// Its grammar, compiled on first use; `None` for a language without
    /// one (or one whose query does not compile, which a test rules out).
    pub fn grammar(&self) -> Option<&Grammar> {
        self.grammar
            .get_or_init(|| {
                let (language, source) = (self.load?)();
                let query = Query::new(&language, &source).ok()?;
                let classes = query
                    .capture_names()
                    .iter()
                    .map(|n| capture_class(n))
                    .collect();
                Some(Grammar {
                    language,
                    query,
                    classes,
                })
            })
            .as_ref()
    }

    /// Whether files of this language are notes (Monk's Markdown editor).
    pub fn is_markdown(&self) -> bool {
        self.id == "markdown"
    }
}

/// The class of a highlights capture: the longest known prefix of its
/// dotted name decides (`function.method` is a function).
pub fn capture_class(name: &str) -> Option<Class> {
    let mut name = name;
    loop {
        let class = match name {
            "keyword" | "import" | "include" | "media" | "supports" | "charset" | "keyframes"
            | "conditional" | "repeat" | "exception" | "storageclass" => Some(Class::Keyword),
            "string.special.key" => Some(Class::Property),
            "string" | "string.special" | "character" => Some(Class::String),
            "escape" | "string.escape" => Some(Class::Constant),
            "comment" => Some(Class::Comment),
            "number" | "float" => Some(Class::Number),
            "boolean" | "constant" | "constant.builtin" | "variable.builtin" | "label" => {
                Some(Class::Constant)
            }
            "function" | "function.macro" | "method" => Some(Class::Function),
            "constructor" | "type" | "namespace" | "module" => Some(Class::Type),
            "property" | "field" | "variable.member" => Some(Class::Property),
            "attribute" => Some(Class::Attribute),
            "tag" => Some(Class::Element),
            "operator" => Some(Class::Operator),
            "punctuation" | "delimiter" => Some(Class::Punctuation),
            "variable" | "embedded" | "none" => None,
            _ => match name.rsplit_once('.') {
                Some((head, _)) => {
                    name = head;
                    continue;
                }
                None => None,
            },
        };
        return class;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_grammar_and_query_loads() {
        for l in &LANGS {
            if l.load.is_some() {
                let g = l
                    .grammar()
                    .unwrap_or_else(|| panic!("{} has no grammar", l.id));
                assert!(g.query.pattern_count() > 0, "{}", l.id);
                assert!(
                    g.classes.iter().any(Option::is_some),
                    "{} colours nothing",
                    l.id
                );
            }
        }
    }

    #[test]
    fn files_pick_their_language() {
        assert_eq!(for_path("src/main.rs").id, "rust");
        assert_eq!(for_path("a/b/App.TSX").id, "typescriptreact");
        assert_eq!(for_path("Cargo.lock").id, "toml");
        assert_eq!(for_path("Dockerfile").id, "dockerfile");
        assert_eq!(for_path(".bashrc").id, "shellscript");
        assert_eq!(for_path("notes/Idea.md").id, "markdown");
        assert_eq!(for_path("README").id, "plaintext");
        assert_eq!(
            for_path(".gitignore").id,
            "plaintext",
            "a dot file has no extension"
        );
        assert_eq!(by_id("go").map(|l| l.indent), Some("\t"));
    }

    #[test]
    fn capture_names_fall_back_to_their_prefix() {
        assert_eq!(capture_class("function.method.call"), Some(Class::Function));
        assert_eq!(
            capture_class("punctuation.bracket"),
            Some(Class::Punctuation)
        );
        assert_eq!(capture_class("string.special.key"), Some(Class::Property));
        assert_eq!(capture_class("variable.parameter"), None);
        assert_eq!(capture_class("variable.builtin"), Some(Class::Constant));
        assert_eq!(capture_class("nonsense"), None);
    }
}
