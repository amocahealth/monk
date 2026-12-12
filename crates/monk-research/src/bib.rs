//! Reading bibliographies: BibTeX and BibLaTeX (`.bib`), and CSL-JSON
//! (what Zotero, Better BibTeX and DOI content negotiation give).
//!
//! The BibTeX reader is tolerant, as real libraries need: an entry it
//! cannot read is reported with its line and skipped, and the others are
//! still read. `@string` macros, `#` concatenation and month names work;
//! common LaTeX accents become Unicode (`{\"o}` -> `ö`).

use std::collections::HashMap;

use monk_core::ident::IdKind;
use serde_json::Value;

use crate::ResearchError;
use crate::reference::{Person, Reference};

/// What reading a bibliography gave: the records, and the entries that
/// could not be read.
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    /// Records, in file order.
    pub references: Vec<Reference>,
    /// `line N: why`, one per entry left out.
    pub problems: Vec<String>,
}

/// The format of a bibliography file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// BibTeX or BibLaTeX.
    Bibtex,
    /// CSL-JSON: an array of items (or one item).
    CslJson,
}

impl Format {
    /// The format of `text`, from the file name's extension, else from how
    /// it starts.
    pub fn detect(name: &str, text: &str) -> Format {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".json") || lower.ends_with(".csljson") {
            return Format::CslJson;
        }
        if lower.ends_with(".bib") || lower.ends_with(".bibtex") || lower.ends_with(".biblatex") {
            return Format::Bibtex;
        }
        match text.trim_start().chars().next() {
            Some('[' | '{') => Format::CslJson,
            _ => Format::Bibtex,
        }
    }
}

/// Read a bibliography in either format.
pub fn parse(name: &str, text: &str) -> Result<Parsed, ResearchError> {
    match Format::detect(name, text) {
        Format::Bibtex => Ok(parse_bibtex(text)),
        Format::CslJson => parse_csl_json(text),
    }
}

// ---------------------------------------------------------------- BibTeX

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn line(&self) -> usize {
        self.src[..self.pos].matches('\n').count() + 1
    }

    /// An identifier: a field name, entry type or macro.
    fn ident(&mut self) -> String {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.' | '+' | '/'))
        {
            self.bump();
        }
        self.src[start..self.pos].to_owned()
    }

    /// The text inside balanced braces; the opening brace is consumed.
    fn braced(&mut self) -> Result<String, String> {
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    self.bump();
                }
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(self.src[start..self.pos - 1].to_owned());
                    }
                }
                _ => {}
            }
        }
        Err("a brace is not closed".to_owned())
    }

    /// The text inside quotes (braces inside may hold quotes); the opening
    /// quote is consumed.
    fn quoted(&mut self) -> Result<String, String> {
        let start = self.pos;
        let mut depth = 0usize;
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    self.bump();
                }
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                '"' if depth == 0 => return Ok(self.src[start..self.pos - 1].to_owned()),
                _ => {}
            }
        }
        Err("a quote is not closed".to_owned())
    }

    /// A field value: parts joined by `#`.
    fn value(&mut self, macros: &HashMap<String, String>) -> Result<String, String> {
        let mut out = String::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some('{') => {
                    self.bump();
                    out.push_str(&self.braced()?);
                }
                Some('"') => {
                    self.bump();
                    out.push_str(&self.quoted()?);
                }
                Some(c) if c.is_ascii_digit() => {
                    let start = self.pos;
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.bump();
                    }
                    out.push_str(&self.src[start..self.pos]);
                }
                Some(c) if c.is_alphabetic() => {
                    let name = self.ident().to_lowercase();
                    match macros.get(&name) {
                        Some(v) => out.push_str(v),
                        None => out.push_str(month(&name).unwrap_or(&name)),
                    }
                }
                _ => return Err("a field has no value".to_owned()),
            }
            self.skip_ws();
            if self.peek() == Some('#') {
                self.bump();
            } else {
                return Ok(out);
            }
        }
    }

    /// Move past the current entry: to the next `@` at the start of a line.
    fn recover(&mut self) {
        while let Some(c) = self.bump() {
            if c == '\n' && self.peek() == Some('@') {
                return;
            }
        }
    }
}

fn month(name: &str) -> Option<&'static str> {
    Some(match name {
        "jan" => "1",
        "feb" => "2",
        "mar" => "3",
        "apr" => "4",
        "may" => "5",
        "jun" => "6",
        "jul" => "7",
        "aug" => "8",
        "sep" => "9",
        "oct" => "10",
        "nov" => "11",
        "dec" => "12",
        _ => return None,
    })
}

/// Read BibTeX or BibLaTeX. Never fails: entries it cannot read are listed
/// in [`Parsed::problems`].
pub fn parse_bibtex(src: &str) -> Parsed {
    let mut lx = Lexer { src, pos: 0 };
    let mut macros: HashMap<String, String> = HashMap::new();
    let mut parsed = Parsed::default();
    // Text outside entries is a comment.
    while let Some(i) = src[lx.pos..].find('@') {
        lx.pos += i;
        let line = lx.line();
        lx.bump();
        let kind = lx.ident().to_lowercase();
        lx.skip_ws();
        let close = match lx.bump() {
            Some('{') => '}',
            Some('(') => ')',
            _ => {
                // An `@` in a comment, not an entry.
                continue;
            }
        };
        match kind.as_str() {
            "comment" | "preamble" => {
                if close == '}' {
                    _ = lx.braced();
                } else {
                    lx.recover();
                }
                continue;
            }
            "string" => {
                lx.skip_ws();
                let name = lx.ident().to_lowercase();
                lx.skip_ws();
                if lx.bump() == Some('=')
                    && let Ok(v) = lx.value(&macros)
                {
                    macros.insert(name, v);
                }
                lx.skip_ws();
                if lx.peek() == Some(close) {
                    lx.bump();
                }
                continue;
            }
            _ => {}
        }
        match entry(&mut lx, &macros, close) {
            Ok((key, fields)) => {
                let r = from_bibtex(&kind, key, &fields);
                if r.title.is_empty() {
                    parsed
                        .problems
                        .push(format!("line {line}: an entry has no title"));
                } else {
                    parsed.references.push(r);
                }
            }
            Err(why) => {
                parsed.problems.push(format!("line {line}: {why}"));
                lx.recover();
            }
        }
    }
    parsed
}

type Fields = Vec<(String, String)>;

fn entry(
    lx: &mut Lexer<'_>,
    macros: &HashMap<String, String>,
    close: char,
) -> Result<(Option<String>, Fields), String> {
    lx.skip_ws();
    let start = lx.pos;
    while lx
        .peek()
        .is_some_and(|c| c != ',' && c != close && c != '\n')
    {
        lx.bump();
    }
    let key = lx.src[start..lx.pos].trim().to_owned();
    let mut fields = Vec::new();
    loop {
        lx.skip_ws();
        match lx.peek() {
            Some(',') => {
                lx.bump();
            }
            Some(c) if c == close => {
                lx.bump();
                return Ok(((!key.is_empty()).then_some(key), fields));
            }
            Some(c) if c.is_alphabetic() || c == '_' => {
                let name = lx.ident().to_lowercase();
                lx.skip_ws();
                if lx.bump() != Some('=') {
                    return Err(format!("field {name:?} has no `=`"));
                }
                let value = lx.value(macros)?;
                fields.push((name, value));
            }
            Some('@') | None => return Err("the entry is not closed".to_owned()),
            Some(c) => return Err(format!("unexpected {c:?}")),
        }
    }
}

fn from_bibtex(kind: &str, key: Option<String>, fields: &Fields) -> Reference {
    let get = |name: &str| -> Option<String> {
        fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| latex_to_text(v))
            .filter(|v| !v.is_empty())
    };
    let raw = |name: &str| -> Option<&str> {
        fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let eprint_arxiv = get("archiveprefix")
        .or_else(|| get("eprinttype"))
        .is_some_and(|a| a.eq_ignore_ascii_case("arxiv"));
    let kind = match kind {
        "article" | "inproceedings" | "conference" | "periodical" => "paper",
        "book" | "mvbook" | "collection" | "mvcollection" | "proceedings" => "book",
        "inbook" | "incollection" | "bookinbook" | "suppbook" | "inreference" => "chapter",
        "phdthesis" | "mastersthesis" | "thesis" => "thesis",
        "techreport" | "report" => "report",
        "online" | "www" | "electronic" => "web",
        "dataset" | "data" => "dataset",
        "software" | "code" => "software",
        "unpublished" => "preprint",
        "misc" if eprint_arxiv || get("arxiv").is_some() => "preprint",
        "misc" if get("url").is_some() && get("journal").is_none() => "web",
        _ => "paper",
    };
    let mut r = Reference {
        citekey: key,
        kind: kind.to_owned(),
        title: get("title").unwrap_or_default(),
        authors: people(raw("author").unwrap_or("")),
        editors: people(raw("editor").unwrap_or("")),
        year: get("year")
            .or_else(|| get("date"))
            .and_then(|y| year_in(&y)),
        venue: get("journal")
            .or_else(|| get("journaltitle"))
            .or_else(|| get("booktitle"))
            .or_else(|| get("howpublished"))
            .or_else(|| get("school"))
            .or_else(|| get("institution")),
        volume: get("volume"),
        issue: get("number").or_else(|| get("issue")),
        pages: get("pages").map(|p| p.replace(['–', '—'], "-").replace("--", "-")),
        publisher: get("publisher"),
        abstract_text: get("abstract"),
        keywords: get("keywords")
            .map(|k| {
                k.split([',', ';'])
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        url: get("url"),
        ids: Vec::new(),
    };
    for kind in IdKind::ALL {
        if let Some(v) = get(kind.as_str()) {
            r.set_id(kind, &v);
        }
    }
    if eprint_arxiv && let Some(e) = get("eprint") {
        r.set_id(IdKind::Arxiv, &e);
    }
    if let Some(u) = r.url.clone() {
        for kind in [IdKind::Doi, IdKind::Arxiv, IdKind::Pmid] {
            if u.contains(match kind {
                IdKind::Doi => "doi.org/",
                IdKind::Arxiv => "arxiv.org/",
                _ => "pubmed",
            }) {
                r.set_id(kind, &u);
            }
        }
    }
    r
}

/// `A and B and {C D}`: the people, split at a top-level `and`.
fn people(raw: &str) -> Vec<Person> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b' ' | b'\n' | b'\t' if depth == 0 => {
                let rest = &raw[i..];
                let trimmed = rest.trim_start();
                if trimmed.len() > 4
                    && trimmed[..3].eq_ignore_ascii_case("and")
                    && trimmed.as_bytes()[3].is_ascii_whitespace()
                {
                    out.push(&raw[start..i]);
                    let skip = rest.len() - trimmed.len() + 3;
                    i += skip;
                    start = i;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&raw[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case("others"))
        .map(|n| {
            // `{World Health Organization}` stays one name.
            if n.starts_with('{') && n.ends_with('}') && n[1..n.len() - 1].find('{').is_none() {
                Person::parse(&format!("{{{}}}", latex_to_text(&n[1..n.len() - 1])))
            } else {
                Person::parse(&latex_to_text(n))
            }
        })
        .collect()
}

fn year_in(s: &str) -> Option<i32> {
    let digits: String = s
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    (digits.len() == 4).then(|| digits.parse().ok()).flatten()
}

/// LaTeX markup to plain text: accents to letters, `\&` to `&`, `--` to a
/// dash, braces and other commands dropped.
pub fn latex_to_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                i += 1;
                let Some(&next) = chars.get(i) else { break };
                if "\"'`^~=.".contains(next) {
                    // `\"o`, `\"{o}`
                    i += 1;
                    let (letter, used) = accent_target(&chars[i..]);
                    i += used;
                    out.push_str(&accent(next, letter));
                    continue;
                }
                if "&%$#_{}".contains(next) {
                    out.push(next);
                    i += 1;
                    continue;
                }
                // A command name.
                let start = i;
                while chars.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
                    i += 1;
                }
                let name: String = chars[start..i].iter().collect();
                if name.is_empty() {
                    // `\\` or `\ `: a space.
                    out.push(' ');
                    i += 1;
                    continue;
                }
                match name.as_str() {
                    "c" | "v" | "u" | "H" | "k" | "r" => {
                        while chars.get(i) == Some(&' ') {
                            i += 1;
                        }
                        let (letter, used) = accent_target(&chars[i..]);
                        i += used;
                        let mark = match name.as_str() {
                            "c" => 'c',
                            "v" => 'v',
                            "u" => 'u',
                            "H" => 'H',
                            "k" => 'k',
                            _ => 'r',
                        };
                        out.push_str(&accent(mark, letter));
                    }
                    "ss" => out.push('ß'),
                    "o" => out.push('ø'),
                    "O" => out.push('Ø'),
                    "aa" => out.push('å'),
                    "AA" => out.push('Å'),
                    "ae" => out.push('æ'),
                    "AE" => out.push('Æ'),
                    "oe" => out.push('œ'),
                    "l" => out.push('ł'),
                    "L" => out.push('Ł'),
                    "i" => out.push('ı'),
                    "textendash" => out.push('–'),
                    "textemdash" => out.push('—'),
                    "textasciitilde" => out.push('~'),
                    // `\emph{x}`, `\textit{x}`: keep the argument.
                    _ => {}
                }
                // A space after a command name ends it.
                if chars.get(i) == Some(&' ') && !name.is_empty() && i > start {
                    let after_letter_cmd = matches!(
                        name.as_str(),
                        "ss" | "o" | "O" | "aa" | "AA" | "ae" | "AE" | "oe" | "l" | "L" | "i"
                    );
                    if after_letter_cmd {
                        i += 1;
                    }
                }
            }
            '{' | '}' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            '-' if chars.get(i + 1) == Some(&'-') => {
                if chars.get(i + 2) == Some(&'-') {
                    out.push('—');
                    i += 3;
                } else {
                    out.push('–');
                    i += 2;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The letter an accent applies to: `o` or `{o}`, and how many characters
/// that took.
fn accent_target(rest: &[char]) -> (char, usize) {
    match rest {
        ['{', '\\', 'i', '}', ..] => ('i', 4),
        ['{', c, '}', ..] => (*c, 3),
        ['\\', 'i', ..] => ('i', 2),
        [c, ..] => (*c, 1),
        [] => (' ', 0),
    }
}

fn accent(mark: char, letter: char) -> String {
    const TABLE: &[(char, &str, &str)] = &[
        ('"', "aeiouyAEIOUY", "äëïöüÿÄËÏÖÜŸ"),
        ('\'', "aeiouycnszAEIOUYCNSZ", "áéíóúýćńśźÁÉÍÓÚÝĆŃŚŹ"),
        ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ('~', "anoANO", "ãñõÃÑÕ"),
        ('=', "aeiouAEIOU", "āēīōūĀĒĪŌŪ"),
        ('.', "zZI", "żŻİ"),
        ('c', "cstCST", "çşţÇŞŢ"),
        ('v', "cdenrstzCDENRSTZ", "čďěňřšťžČĎĚŇŘŠŤŽ"),
        ('u', "agAG", "ăğĂĞ"),
        ('H', "ouOU", "őűŐŰ"),
        ('k', "aeAE", "ąęĄĘ"),
        ('r', "auAU", "åůÅŮ"),
    ];
    for (m, from, to) in TABLE {
        if *m == mark
            && let Some(i) = from.chars().position(|c| c == letter)
        {
            return to.chars().nth(i).map(String::from).unwrap_or_default();
        }
    }
    letter.to_string()
}

// -------------------------------------------------------------- CSL-JSON

/// Read CSL-JSON: an array of items, one item, or `{"items": [...]}`.
pub fn parse_csl_json(text: &str) -> Result<Parsed, ResearchError> {
    let v: Value = serde_json::from_str(text)
        .map_err(|e| ResearchError::Parse(format!("not CSL-JSON: {e}")))?;
    let items = match v {
        Value::Array(items) => items,
        Value::Object(ref m) if m.get("items").is_some_and(Value::is_array) => {
            m["items"].as_array().cloned().unwrap_or_default()
        }
        Value::Object(_) => vec![v],
        _ => return Err(ResearchError::Parse("not CSL-JSON: no items".into())),
    };
    let mut parsed = Parsed::default();
    for (i, item) in items.iter().enumerate() {
        match from_csl(item) {
            Some(r) => parsed.references.push(r),
            None => parsed.problems.push(format!("item {}: no title", i + 1)),
        }
    }
    Ok(parsed)
}

/// One CSL-JSON item as a record; `None` without a title.
pub fn from_csl(item: &Value) -> Option<Reference> {
    let s = |k: &str| -> Option<String> {
        match item.get(k)? {
            Value::String(s) => Some(strip_markup(s)).filter(|s| !s.is_empty()),
            Value::Number(n) => Some(n.to_string()),
            Value::Array(a) => a.first().and_then(Value::as_str).map(strip_markup),
            _ => None,
        }
    };
    let title = s("title")?;
    let people = |k: &str| -> Vec<Person> {
        item.get(k)
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|p| {
                        let family = p.get("family").and_then(Value::as_str).unwrap_or("");
                        let given = p.get("given").and_then(Value::as_str).unwrap_or("");
                        let literal = p.get("literal").and_then(Value::as_str).unwrap_or("");
                        let mut person = if family.is_empty() {
                            Person {
                                family: literal.trim().to_owned(),
                                ..Person::default()
                            }
                        } else {
                            Person {
                                family: family.trim().to_owned(),
                                given: given.trim().to_owned(),
                                orcid: None,
                            }
                        };
                        person.orcid = p
                            .get("ORCID")
                            .or_else(|| p.get("orcid"))
                            .and_then(Value::as_str)
                            .and_then(|o| IdKind::Orcid.normalize(o));
                        (!person.family.is_empty()).then_some(person)
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let year = ["issued", "published-print", "published-online", "created"]
        .iter()
        .find_map(|k| {
            let d = item.get(*k)?;
            d.get("date-parts")
                .and_then(|p| p.get(0)?.get(0)?.as_i64())
                .map(|y| y as i32)
                .or_else(|| d.get("raw").and_then(Value::as_str).and_then(year_in))
                .or_else(|| d.as_str().and_then(year_in))
        });
    let ty = s("type").unwrap_or_default();
    let kind = match ty.as_str() {
        "article-journal"
        | "paper-conference"
        | "article-magazine"
        | "article-newspaper"
        | "journal-article"
        | "proceedings-article" => "paper",
        "article" | "posted-content" | "manuscript" => "preprint",
        "book" | "monograph" | "edited-book" | "reference-book" => "book",
        "chapter" | "book-chapter" | "entry-encyclopedia" | "entry-dictionary" => "chapter",
        "thesis" | "dissertation" => "thesis",
        "report" => "report",
        "speech" | "presentation" => "talk",
        "dataset" => "dataset",
        "software" => "software",
        "webpage" | "post" | "post-weblog" => "web",
        _ => "paper",
    };
    let citekey = s("citation-key").or_else(|| s("citationKey")).or_else(|| {
        // Better BibTeX uses the citekey as the id; other tools use numbers
        // or URLs, which are not keys.
        s("id").filter(|id| {
            !id.contains("://")
                && id.starts_with(|c: char| c.is_alphabetic())
                && !id.contains(char::is_whitespace)
        })
    });
    let mut r = Reference {
        citekey,
        kind: kind.to_owned(),
        title,
        authors: people("author"),
        editors: people("editor"),
        year,
        venue: s("container-title").or_else(|| s("event-title")),
        volume: s("volume"),
        issue: s("issue"),
        pages: s("page").map(|p| p.replace(['–', '—'], "-")),
        publisher: s("publisher"),
        abstract_text: s("abstract"),
        keywords: s("keyword")
            .map(|k| {
                k.split([',', ';'])
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        url: s("URL"),
        ids: Vec::new(),
    };
    for (key, kind) in [
        ("DOI", IdKind::Doi),
        ("PMID", IdKind::Pmid),
        ("ISBN", IdKind::Isbn),
        ("arxiv", IdKind::Arxiv),
    ] {
        if let Some(v) = s(key) {
            r.set_id(kind, &v);
        }
    }
    // arXiv's DataCite records: DOI 10.48550/arXiv.NNNN.
    if let Some(a) = r
        .id(IdKind::Doi)
        .and_then(|d| d.strip_prefix("10.48550/arxiv."))
        .map(str::to_owned)
    {
        r.set_id(IdKind::Arxiv, &a);
        r.kind = "preprint".into();
    }
    if let Some(n) = s("number").filter(|n| n.to_ascii_lowercase().starts_with("arxiv:")) {
        r.set_id(IdKind::Arxiv, &n);
    }
    Some(r)
}

/// CSL titles may hold HTML-like markup (`<i>E. coli</i>`).
fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIB: &str = r#"
Comments outside entries are ignored, even with an @ sign.
@string{nat = "Nature"}
@article{walker2017,
  title = {Why {We} Sleep: a {Review}},
  author = {Walker, Matthew P. and Stickgold, Robert and others},
  journal = nat # { Reviews},
  year = 2017,
  month = oct,
  pages = {1--20},
  doi = {https://doi.org/10.1038/NRN.2017.55},
}
@misc{vaswani2017,
  title = "Attention is all you need",
  author = "Ashish Vaswani and Noam Shazeer",
  eprint = {1706.03762v7}, archivePrefix = {arXiv},
  year = {2017}
}
@article{broken, title {no equals sign}}
@book{mueller,
  title = {G{\"o}del, Escher, {\c{C}}a\~nada \& co.},
  author = {M{\"u}ller, J{\"u}rgen and {World Health Organization}},
  date = {1999-03},
  isbn = {0-306-40615-2},
}
@comment{ @article{nope, title={x}} }
"#;

    #[test]
    fn tolerant_bibtex() {
        let p = parse_bibtex(BIB);
        let keys: Vec<_> = p
            .references
            .iter()
            .map(|r| r.citekey.clone().unwrap_or_default())
            .collect();
        assert_eq!(keys, ["walker2017", "vaswani2017", "mueller"]);
        assert_eq!(p.problems.len(), 1, "{:?}", p.problems);
        assert!(p.problems[0].starts_with("line 19:"), "{:?}", p.problems);

        let w = &p.references[0];
        assert_eq!(w.title, "Why We Sleep: a Review");
        assert_eq!(w.authors.len(), 2);
        assert_eq!(w.authors[1].display(), "Robert Stickgold");
        assert_eq!(w.venue.as_deref(), Some("Nature Reviews"));
        assert_eq!(w.year, Some(2017));
        assert_eq!(w.pages.as_deref(), Some("1-20"));
        assert_eq!(w.id(IdKind::Doi), Some("10.1038/nrn.2017.55"));

        let v = &p.references[1];
        assert_eq!(v.kind, "preprint");
        assert_eq!(v.id(IdKind::Arxiv), Some("1706.03762"));
        assert_eq!(v.authors[0].family, "Vaswani");

        let m = &p.references[2];
        assert_eq!(m.title, "Gödel, Escher, Çañada & co.");
        assert_eq!(m.authors[0].display(), "Jürgen Müller");
        assert_eq!(m.authors[1].display(), "World Health Organization");
        assert_eq!(m.year, Some(1999));
        assert_eq!(m.id(IdKind::Isbn), Some("9780306406157"));
        assert_eq!(m.kind, "book");
    }

    #[test]
    fn csl_json_from_zotero_and_doi() {
        let text = r#"[
          {"id": "walker2017", "type": "article-journal", "title": "Why <i>we</i> sleep",
           "author": [{"family": "Walker", "given": "Matthew", "ORCID": "https://orcid.org/0000-0002-1825-0097"}],
           "issued": {"date-parts": [[2017, 10]]}, "container-title": "Nature",
           "DOI": "10.1/X", "page": "1–9"},
          {"id": "https://doi.org/10.48550/arxiv.1706.03762", "type": "article",
           "title": "Attention", "DOI": "10.48550/arXiv.1706.03762",
           "author": [{"literal": "Google Brain"}], "issued": {"raw": "2017"}},
          {"type": "book"}
        ]"#;
        let p = parse_csl_json(text).unwrap();
        assert_eq!(p.problems, ["item 3: no title"]);
        let w = &p.references[0];
        assert_eq!(w.citekey.as_deref(), Some("walker2017"));
        assert_eq!(w.title, "Why we sleep");
        assert_eq!(w.authors[0].orcid.as_deref(), Some("0000-0002-1825-0097"));
        assert_eq!(w.pages.as_deref(), Some("1-9"));
        let a = &p.references[1];
        assert_eq!(a.citekey, None);
        assert_eq!(a.kind, "preprint");
        assert_eq!(a.id(IdKind::Arxiv), Some("1706.03762"));
        assert_eq!(a.authors[0].display(), "Google Brain");
        assert_eq!(a.year, Some(2017));
    }

    #[test]
    fn a_large_library_reads_in_full() {
        let mut big = String::new();
        for i in 0..200 {
            big.push_str(&format!(
                "@article{{key{i},\n  title = {{Paper {i}}},\n  author = {{Doe, Jane and Roe, Rick}},\n  year = {{{}}},\n  doi = {{10.1000/{i}}}\n}}\n\n",
                1990 + i % 30
            ));
        }
        let p = parse_bibtex(&big);
        assert_eq!(p.references.len(), 200);
        assert!(p.problems.is_empty());
    }
}
