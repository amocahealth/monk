//! Syntax highlighting for code blocks, as token classes: no theme and no
//! HTML. The view styles each [`Class`] itself. Grammars are syntect's
//! bundled set (pure Rust, compiled in); a language it does not know is
//! plain text.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};
use syntect::util::LinesWithEndings;

/// A token's class, from its grammar scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    /// Keywords and storage types and modifiers.
    Keyword,
    /// String literals.
    String,
    /// Comments.
    Comment,
    /// Numeric literals.
    Number,
    /// Function names, defined or called.
    Function,
    /// Type, class and other entity names.
    Type,
    /// Other constants, and language variables such as `self`.
    Constant,
    /// Operators.
    Operator,
    /// Punctuation.
    Punctuation,
    /// Fields and properties, and keys of a map.
    Property,
    /// Attributes, annotations and decorators.
    Attribute,
    /// Markup elements: HTML and JSX tag names.
    Element,
    /// Anything else.
    Plain,
    // Markdown, for the source editor (`crate::engine::syntax`).
    /// A heading's text.
    Heading,
    /// `**strong**` text.
    Strong,
    /// `*emphasised*` text.
    Emphasis,
    /// `~~struck~~` text.
    Strike,
    /// A link's text, or a `[[wikilink]]`.
    Link,
    /// A link's destination, or a bare URL.
    Url,
    /// A fenced or indented code block's text.
    Code,
    /// An inline `code span`.
    CodeSpan,
    /// Syntax marks: `#`, `-`, `>`, `**`, fences, brackets.
    Marker,
    /// A block quote's text.
    Quote,
    /// The YAML or TOML frontmatter block.
    Frontmatter,
    /// A `#tag`.
    Tag,
    /// `==highlighted==`.
    Mark,
    /// `$inline$` or `$$display$$` math.
    Math,
}

impl Class {
    /// The CSS class the view gives the token.
    pub fn css(self) -> &'static str {
        match self {
            Class::Keyword => "hl-keyword",
            Class::String => "hl-string",
            Class::Comment => "hl-comment",
            Class::Number => "hl-number",
            Class::Function => "hl-function",
            Class::Type => "hl-type",
            Class::Constant => "hl-constant",
            Class::Operator => "hl-operator",
            Class::Punctuation => "hl-punct",
            Class::Property => "hl-property",
            Class::Attribute => "hl-attribute",
            Class::Element => "hl-tag",
            Class::Plain => "hl-plain",
            Class::Heading => "md-heading",
            Class::Strong => "md-strong",
            Class::Emphasis => "md-em",
            Class::Strike => "md-strike",
            Class::Link => "md-link",
            Class::Url => "md-url",
            Class::Code => "md-code",
            Class::CodeSpan => "md-code-span",
            Class::Marker => "md-marker",
            Class::Quote => "md-quote",
            Class::Frontmatter => "md-frontmatter",
            Class::Tag => "md-tag",
            Class::Mark => "md-mark",
            Class::Math => "md-math",
        }
    }
}

/// A run of code with one class.
pub type Token = (Class, String);

/// Highlighted blocks by language and code.
type Cache = Mutex<HashMap<(String, String), Arc<Vec<Token>>>>;

/// Blocks bigger than this are left plain: highlighting is per keystroke
/// of nothing, but a pasted log should not stall the editor.
const MAX_BYTES: usize = 64 * 1024;
/// Highlighted blocks kept, so drawing the note again costs nothing.
const CACHE: usize = 128;

struct Rules {
    syntaxes: SyntaxSet,
    /// Comment and string win anywhere on the scope stack.
    enclosing: Vec<(Scope, Class)>,
    /// Otherwise the innermost scope that matches one of these, in order.
    rules: Vec<(Scope, Class)>,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        let scope = |p: &str| Scope::new(p).ok();
        let table = |pairs: &[(&str, Class)]| {
            pairs
                .iter()
                .filter_map(|(p, c)| Some((scope(p)?, *c)))
                .collect()
        };
        Rules {
            syntaxes: SyntaxSet::load_defaults_newlines(),
            enclosing: table(&[("comment", Class::Comment), ("string", Class::String)]),
            rules: table(&[
                ("constant.numeric", Class::Number),
                ("constant", Class::Constant),
                ("entity.name.function", Class::Function),
                ("support.function", Class::Function),
                ("variable.function", Class::Function),
                ("entity.name", Class::Type),
                ("support.type", Class::Type),
                ("support.class", Class::Type),
                ("storage.type", Class::Keyword),
                ("storage.modifier", Class::Keyword),
                ("keyword.operator", Class::Operator),
                ("keyword", Class::Keyword),
                ("punctuation", Class::Punctuation),
                ("variable.language", Class::Constant),
            ]),
        }
    })
}

fn classify(r: &Rules, stack: &ScopeStack) -> Class {
    let scopes = stack.as_slice();
    for (sel, c) in &r.enclosing {
        if scopes.iter().any(|s| sel.is_prefix_of(*s)) {
            return *c;
        }
    }
    scopes
        .iter()
        .rev()
        .find_map(|s| {
            r.rules
                .iter()
                .find(|(sel, _)| sel.is_prefix_of(*s))
                .map(|(_, c)| *c)
        })
        .unwrap_or(Class::Plain)
}

/// Whether `lang` (a fence's info word: `rust`, `py`, `sh`) has a grammar.
pub fn knows(lang: &str) -> bool {
    !lang.is_empty() && rules().syntaxes.find_syntax_by_token(lang).is_some()
}

/// `code` as tokens for `lang`, adjacent tokens of a class merged. `None`
/// when the language is unknown, or the block too big; show it plain.
pub fn highlight(lang: &str, code: &str) -> Option<Arc<Vec<Token>>> {
    if code.len() > MAX_BYTES || !knows(lang) {
        return None;
    }
    static CACHED: OnceLock<Cache> = OnceLock::new();
    let cache = CACHED.get_or_init(Default::default);
    let key = (lang.to_owned(), code.to_owned());
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Some(hit.clone());
    }
    let tokens = Arc::new(tokens(lang, code)?);
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= CACHE {
        map.clear();
    }
    map.insert(key, tokens.clone());
    Some(tokens)
}

fn tokens(lang: &str, code: &str) -> Option<Vec<Token>> {
    let r = rules();
    let syntax = r.syntaxes.find_syntax_by_token(lang)?;
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut out: Vec<Token> = Vec::new();
    for line in LinesWithEndings::from(code) {
        let ops = state.parse_line(line, &r.syntaxes).ok()?;
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            stack.apply(op).ok()?;
            if range.is_empty() {
                continue;
            }
            let class = classify(r, &stack);
            let text = &line[range];
            match out.last_mut() {
                Some((c, t)) if *c == class => t.push_str(text),
                _ => out.push((class, text.to_owned())),
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_gets_classes_and_keeps_every_byte() {
        let code = "fn main() {\n    let x = 42; // hi\n    println!(\"s\");\n}\n";
        let tokens = highlight("rust", code).unwrap();
        let joined: String = tokens.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(joined, code);
        let has =
            |class: Class, text: &str| tokens.iter().any(|(c, t)| *c == class && t.contains(text));
        assert!(has(Class::Keyword, "fn"));
        assert!(has(Class::Number, "42"));
        assert!(has(Class::Comment, "hi"));
        assert!(has(Class::String, "s"));
    }

    #[test]
    fn unknown_languages_and_huge_blocks_stay_plain() {
        assert!(highlight("no-such-lang", "x").is_none());
        assert!(highlight("", "x").is_none());
        assert!(highlight("rust", &"x".repeat(MAX_BYTES + 1)).is_none());
        assert!(knows("py") && knows("json"));
    }
}
