//! A bibliographic record: what an import, a lookup or a `Source` note
//! says about a work. Identifiers are kept normalised
//! ([`monk_core::ident`]), so records from two places compare equal.

use monk_core::Note;
use monk_core::ident::IdKind;
use serde_json::Value;

/// A person who wrote a work.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Person {
    /// Family name, or the whole name of an organisation.
    pub family: String,
    /// Given names (may be initials); empty for an organisation.
    pub given: String,
    /// Their ORCID iD, normalised, when the record has one.
    pub orcid: Option<String>,
}

impl Person {
    /// A name as people write it: `Walker, Matthew P.`, `Matthew P. Walker`,
    /// `{World Health Organization}`, or PubMed's `Walker MP`.
    pub fn parse(raw: &str) -> Person {
        let raw = raw.trim();
        if raw.starts_with('{') && raw.ends_with('}') {
            return Person {
                family: raw[1..raw.len() - 1].trim().to_owned(),
                ..Person::default()
            };
        }
        if let Some((family, given)) = raw.split_once(',') {
            // `Family, Jr, Given`: the given name is the last part.
            let given = given.rsplit(',').next().unwrap_or(given);
            return Person {
                family: family.trim().to_owned(),
                given: given.trim().to_owned(),
                orcid: None,
            };
        }
        let words: Vec<&str> = raw.split_whitespace().collect();
        match words.as_slice() {
            [] => Person::default(),
            [one] => Person {
                family: (*one).to_owned(),
                ..Person::default()
            },
            // PubMed: `Walker MP`, initials last and in capitals.
            [family @ .., initials]
                if initials.len() <= 3 && initials.chars().all(|c| c.is_ascii_uppercase()) =>
            {
                Person {
                    family: family.join(" "),
                    given: initials
                        .chars()
                        .map(|c| format!("{c}."))
                        .collect::<Vec<_>>()
                        .join(" "),
                    orcid: None,
                }
            }
            [given @ .., family] => {
                // Particles stay with the family name: `Ludwig van Beethoven`.
                let split = given
                    .iter()
                    .position(|w| w.starts_with(|c: char| c.is_lowercase()))
                    .unwrap_or(given.len());
                let mut fam: Vec<&str> = given[split..].to_vec();
                fam.push(family);
                Person {
                    family: fam.join(" "),
                    given: given[..split].join(" "),
                    orcid: None,
                }
            }
        }
    }

    /// `Matthew P. Walker`: the title of the person's `Author` note.
    pub fn display(&self) -> String {
        if self.given.is_empty() {
            self.family.clone()
        } else {
            format!("{} {}", self.given, self.family)
        }
    }

    /// `Walker, Matthew P.`, as BibTeX writes a name.
    pub fn bibtex(&self) -> String {
        if self.given.is_empty() {
            format!("{{{}}}", self.family)
        } else {
            format!("{}, {}", self.family, self.given)
        }
    }

    /// The family name for citekeys and short citations: the last word,
    /// without a particle (`van Beethoven` -> `Beethoven`).
    pub fn surname(&self) -> &str {
        if self.given.is_empty() {
            return &self.family;
        }
        self.family
            .split_whitespace()
            .rfind(|w| !w.starts_with(|c: char| c.is_lowercase()))
            .unwrap_or(&self.family)
    }
}

/// A work: a paper, preprint, book, chapter, talk, dataset or web page.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reference {
    /// The citekey as given (`walker2017`), without `@`.
    pub citekey: Option<String>,
    /// `paper`, `preprint`, `book`, `chapter`, `thesis`, `report`, `talk`,
    /// `dataset`, `software` or `web` (the `Source` type's `kind`).
    pub kind: String,
    /// The title, LaTeX and markup taken out.
    pub title: String,
    /// Authors, in order.
    pub authors: Vec<Person>,
    /// Editors, in order (for chapters and edited books).
    pub editors: Vec<Person>,
    /// Year published.
    pub year: Option<i32>,
    /// Journal, proceedings, book or site.
    pub venue: Option<String>,
    /// Volume.
    pub volume: Option<String>,
    /// Issue or number.
    pub issue: Option<String>,
    /// Pages, `start-end`.
    pub pages: Option<String>,
    /// Publisher.
    pub publisher: Option<String>,
    /// The abstract.
    pub abstract_text: Option<String>,
    /// Keywords.
    pub keywords: Vec<String>,
    /// A web address.
    pub url: Option<String>,
    /// Normalised identifiers, in [`IdKind::ALL`] order, one per kind.
    pub ids: Vec<(IdKind, String)>,
}

impl Reference {
    /// The normalised identifier of `kind`, if the record has one.
    pub fn id(&self, kind: IdKind) -> Option<&str> {
        self.ids
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| v.as_str())
    }

    /// Record `raw` as the identifier of `kind`, if it is one; a later
    /// value for the same kind is ignored.
    pub fn set_id(&mut self, kind: IdKind, raw: &str) {
        if self.id(kind).is_some() {
            return;
        }
        if let Some(id) = kind.normalize(raw) {
            self.ids.push((kind, id));
            self.ids.sort_by_key(|(k, _)| *k);
        }
    }

    /// `Walker 2017`, `Walker & Stickgold 2004`, `Walker et al. 2017`: the
    /// author-year form a citation chip shows.
    pub fn short(&self) -> String {
        let names = match self.authors.as_slice() {
            [] => String::new(),
            [a] => a.surname().to_owned(),
            [a, b] => format!("{} & {}", a.surname(), b.surname()),
            [a, ..] => format!("{} et al.", a.surname()),
        };
        match (names.is_empty(), self.year) {
            (true, Some(y)) => y.to_string(),
            (true, None) => self.title.clone(),
            (false, Some(y)) => format!("{names} {y}"),
            (false, None) => names,
        }
    }

    /// A citekey Pandoc and BibTeX accept, made from the first author's
    /// surname, the year and the title's first long word:
    /// `walker2017sleep`. ASCII letters and digits only.
    pub fn make_citekey(&self) -> String {
        let ascii = |s: &str| -> String {
            fold_ascii(s)
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        let who = self
            .authors
            .first()
            .map(|a| ascii(a.surname()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "anon".to_owned());
        let year = self.year.map(|y| y.to_string()).unwrap_or_default();
        const SMALL: &[&str] = &[
            "the", "a", "an", "of", "on", "in", "for", "and", "to", "with", "from", "is", "are",
            "by", "at", "its", "how", "why", "what",
        ];
        let word = self
            .title
            .split(|c: char| !c.is_alphanumeric())
            .map(ascii)
            .find(|w| w.len() > 2 && !SMALL.contains(&w.as_str()))
            .unwrap_or_default();
        format!("{who}{year}{word}")
    }

    /// The record as a BibTeX entry, keyed `key`.
    pub fn to_bibtex(&self, key: &str) -> String {
        let entry = match self.kind.as_str() {
            "book" => "book",
            "chapter" => "incollection",
            "thesis" => "phdthesis",
            "report" => "techreport",
            "dataset" => "dataset",
            "software" => "software",
            "web" => "online",
            "preprint" | "talk" => "misc",
            _ if self
                .venue
                .as_deref()
                .is_some_and(|v| v.to_lowercase().contains("proceedings")) =>
            {
                "inproceedings"
            }
            _ => "article",
        };
        let mut fields: Vec<(&str, String)> = vec![("title", self.title.clone())];
        if !self.authors.is_empty() {
            fields.push(("author", join_people(&self.authors)));
        }
        if !self.editors.is_empty() {
            fields.push(("editor", join_people(&self.editors)));
        }
        if let Some(y) = self.year {
            fields.push(("year", y.to_string()));
        }
        if let Some(v) = &self.venue {
            let name = match entry {
                "inproceedings" | "incollection" => "booktitle",
                "article" => "journal",
                _ => "howpublished",
            };
            fields.push((name, v.clone()));
        }
        for (name, v) in [
            ("volume", &self.volume),
            ("number", &self.issue),
            ("pages", &self.pages),
            ("publisher", &self.publisher),
            ("url", &self.url),
        ] {
            if let Some(v) = v {
                let v = if name == "pages" {
                    v.replace('-', "--")
                } else {
                    v.clone()
                };
                fields.push((name, v));
            }
        }
        for (kind, id) in &self.ids {
            match kind {
                IdKind::Doi => fields.push(("doi", id.clone())),
                IdKind::Arxiv => {
                    fields.push(("eprint", id.clone()));
                    fields.push(("archiveprefix", "arXiv".to_owned()));
                }
                IdKind::Pmid => fields.push(("pmid", id.clone())),
                IdKind::Isbn => fields.push(("isbn", id.clone())),
                _ => {}
            }
        }
        if !self.keywords.is_empty() {
            fields.push(("keywords", self.keywords.join(", ")));
        }
        let mut out = format!("@{entry}{{{key},\n");
        for (name, value) in fields {
            out.push_str(&format!("  {name} = {{{}}},\n", balanced(&value)));
        }
        out.push_str("}\n");
        out
    }

    /// A `Source` note as a record: its properties, and its authors from
    /// the titles of the notes its `authors` property links to (or the
    /// names written there).
    pub fn from_note(note: &Note) -> Reference {
        // Read below: frontmatter, author links, ids, the abstract callout.
        let fm = &note.frontmatter;
        let text = |k: &str| -> Option<String> {
            match fm.get(k)? {
                Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        };
        let mut r = Reference {
            citekey: text("citekey").map(|k| k.trim_start_matches('@').to_owned()),
            kind: text("kind").unwrap_or_else(|| "paper".to_owned()),
            title: note.title.clone(),
            year: text("year").and_then(|y| y.get(..4)?.parse().ok()),
            venue: text("venue"),
            volume: text("volume"),
            issue: text("issue"),
            pages: text("pages"),
            publisher: text("publisher"),
            url: text("url"),
            abstract_text: abstract_of(&note.body),
            ..Reference::default()
        };
        let mut authors: Vec<(Option<usize>, String)> = note
            .links
            .iter()
            .filter(|l| l.via.as_deref() == Some("authors"))
            .map(|l| (l.order, l.alias.clone().unwrap_or_else(|| l.target.clone())))
            .collect();
        authors.sort_by_key(|(o, _)| *o);
        if authors.is_empty() {
            // Names written as plain text: `authors: [Jane Doe]`.
            if let Some(Value::Array(items)) = fm.get("authors") {
                authors = items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|s| (None, s.to_owned()))
                    .collect();
            }
        }
        r.authors = authors
            .into_iter()
            .map(|(_, name)| Person::parse(name.rsplit('/').next().unwrap_or(&name)))
            .filter(|p| !p.family.is_empty())
            .collect();
        for kind in IdKind::ALL {
            if let Some(v) = text(kind.as_str()) {
                r.set_id(kind, &v);
            }
        }
        r
    }
}

fn join_people(people: &[Person]) -> String {
    people
        .iter()
        .map(Person::bibtex)
        .collect::<Vec<_>>()
        .join(" and ")
}

/// `value` with unbalanced braces dropped, so it cannot end a BibTeX field.
fn balanced(value: &str) -> String {
    let mut depth = 0usize;
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '{' => {
                depth += 1;
                out.push(c);
            }
            '}' if depth == 0 => {}
            '}' => {
                depth -= 1;
                out.push(c);
            }
            c => out.push(c),
        }
    }
    // Drop opening braces left without a match, from the end.
    while depth > 0 {
        if let Some(i) = out.rfind('{') {
            out.remove(i);
        }
        depth -= 1;
    }
    out
}

/// Latin letters without their accents, for citekeys: `Müller` -> `Muller`.
pub fn fold_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let folded = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' => "A",
            'ç' | 'ć' | 'č' => "c",
            'Ç' | 'Ć' | 'Č' => "C",
            'ď' | 'đ' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' | 'ę' => "e",
            'È' | 'É' | 'Ê' | 'Ë' | 'Ě' => "E",
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => "i",
            'Ì' | 'Í' | 'Î' | 'Ï' | 'İ' => "I",
            'ł' => "l",
            'Ł' => "L",
            'ñ' | 'ń' | 'ň' => "n",
            'Ñ' | 'Ń' => "N",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => "O",
            'ř' => "r",
            'Ř' => "R",
            'ś' | 'š' | 'ş' => "s",
            'Ś' | 'Š' | 'Ş' => "S",
            'ß' => "ss",
            'ť' | 'ţ' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ů' => "U",
            'ý' | 'ÿ' => "y",
            'Ý' => "Y",
            'ź' | 'ż' | 'ž' => "z",
            'Ź' | 'Ż' | 'Ž' => "Z",
            'æ' => "ae",
            'Æ' => "AE",
            'œ' => "oe",
            other => {
                out.push(other);
                continue;
            }
        };
        out.push_str(folded);
    }
    out
}

/// The text of a note's `> [!abstract]` callout, as an import writes it.
pub fn abstract_of(body: &str) -> Option<String> {
    let mut lines = body.lines();
    lines.find(|l| {
        l.trim_start().strip_prefix('>').is_some_and(|r| {
            r.trim_start()
                .to_ascii_lowercase()
                .starts_with("[!abstract]")
        })
    })?;
    let text: Vec<&str> = lines
        .map_while(|l| l.trim_start().strip_prefix('>'))
        .map(str::trim)
        .collect();
    let text = text.join("\n").trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_every_spelling() {
        let p = Person::parse("Walker, Matthew P.");
        assert_eq!(
            (p.family.as_str(), p.given.as_str()),
            ("Walker", "Matthew P.")
        );
        let p = Person::parse("Matthew P. Walker");
        assert_eq!(
            (p.family.as_str(), p.given.as_str()),
            ("Walker", "Matthew P.")
        );
        let p = Person::parse("Ludwig van Beethoven");
        assert_eq!(p.family, "van Beethoven");
        assert_eq!(p.surname(), "Beethoven");
        let p = Person::parse("{World Health Organization}");
        assert_eq!(p.display(), "World Health Organization");
        let p = Person::parse("Walker MP");
        assert_eq!(p.display(), "M. P. Walker");
    }

    #[test]
    fn short_citations_and_citekeys() {
        let mut r = Reference {
            title: "Why We Sleep: the new science".into(),
            year: Some(2017),
            authors: vec![Person::parse("Müller, Jürgen")],
            ..Reference::default()
        };
        assert_eq!(r.short(), "Müller 2017");
        assert_eq!(r.make_citekey(), "muller2017sleep");
        r.authors.push(Person::parse("Jane Doe"));
        assert_eq!(r.short(), "Müller & Doe 2017");
        r.authors.push(Person::parse("Bo Li"));
        assert_eq!(r.short(), "Müller et al. 2017");
    }

    #[test]
    fn bibtex_out_keeps_ids_and_balances_braces() {
        let mut r = Reference {
            kind: "paper".into(),
            title: "A {broken title".into(),
            year: Some(2020),
            venue: Some("Nature".into()),
            pages: Some("1-9".into()),
            authors: vec![Person::parse("Doe, Jane")],
            ..Reference::default()
        };
        r.set_id(IdKind::Doi, "https://doi.org/10.1/ABC");
        r.set_id(IdKind::Arxiv, "2101.00001v2");
        let bib = r.to_bibtex("doe2020");
        assert!(bib.starts_with("@article{doe2020,\n"), "{bib}");
        assert!(bib.contains("title = {A broken title}"), "{bib}");
        assert!(bib.contains("journal = {Nature}"));
        assert!(bib.contains("pages = {1--9}"));
        assert!(bib.contains("doi = {10.1/abc}"));
        assert!(bib.contains("eprint = {2101.00001}"));
    }
}
