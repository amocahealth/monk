//! Scholarly and ontology identifiers (docs/adr/0030): DOI, arXiv, PubMed,
//! ISBN, ORCID, Wikidata and MeSH. Each is normalised to one spelling, so
//! the same paper or concept written twice, by hand or by an import, is
//! recognised as one: in a vault (duplicates, merges on re-import) and in
//! long-term memory, where `<kind>:<id>` is an entity's key.

use std::fmt;

/// A kind of identifier. The name is also the frontmatter property that
/// holds it and the prefix of its key (`doi:10.1038/nature12373`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdKind {
    /// A Digital Object Identifier, lower-cased: `10.1038/nature12373`.
    Doi,
    /// An arXiv id without its version: `2101.00001`, `hep-th/9901001`.
    Arxiv,
    /// A PubMed id: digits.
    Pmid,
    /// An ISBN, as ISBN-13 digits.
    Isbn,
    /// An ORCID iD: `0000-0002-1825-0097`.
    Orcid,
    /// A Wikidata item: `Q11173`.
    Wikidata,
    /// A MeSH descriptor (`D009369`) or supplementary concept (`C000657245`).
    Mesh,
}

impl IdKind {
    /// Every kind, in the order a key prefers them: a work's own ids before
    /// a person's, before an ontology's.
    pub const ALL: [IdKind; 7] = [
        IdKind::Doi,
        IdKind::Arxiv,
        IdKind::Pmid,
        IdKind::Isbn,
        IdKind::Orcid,
        IdKind::Wikidata,
        IdKind::Mesh,
    ];

    /// The property name and key prefix: `doi`, `arxiv`, `mesh`.
    pub fn as_str(self) -> &'static str {
        match self {
            IdKind::Doi => "doi",
            IdKind::Arxiv => "arxiv",
            IdKind::Pmid => "pmid",
            IdKind::Isbn => "isbn",
            IdKind::Orcid => "orcid",
            IdKind::Wikidata => "wikidata",
            IdKind::Mesh => "mesh",
        }
    }

    /// How people write its name: `DOI`, `arXiv`, `PubMed`.
    pub fn label(self) -> &'static str {
        match self {
            IdKind::Doi => "DOI",
            IdKind::Arxiv => "arXiv",
            IdKind::Pmid => "PubMed",
            IdKind::Isbn => "ISBN",
            IdKind::Orcid => "ORCID",
            IdKind::Wikidata => "Wikidata",
            IdKind::Mesh => "MeSH",
        }
    }

    /// The kind a property name stands for, case ignored.
    pub fn from_property(name: &str) -> Option<IdKind> {
        IdKind::ALL
            .into_iter()
            .find(|k| k.as_str().eq_ignore_ascii_case(name.trim()))
    }

    /// `raw` in this kind's one spelling; `None` when it is not such an id.
    /// Accepts the usual prefixes and URLs (`doi:`, `https://doi.org/…`,
    /// `arXiv:2101.00001v2`, `https://orcid.org/…`).
    pub fn normalize(self, raw: &str) -> Option<String> {
        let s = raw.trim();
        match self {
            IdKind::Doi => doi(s),
            IdKind::Arxiv => arxiv(s),
            IdKind::Pmid => pmid(s),
            IdKind::Isbn => isbn(s),
            IdKind::Orcid => orcid(s),
            IdKind::Wikidata => wikidata(s),
            IdKind::Mesh => mesh(s),
        }
    }

    /// The entity key for `raw`: `doi:10.1038/nature12373`.
    pub fn key(self, raw: &str) -> Option<String> {
        Some(format!("{}:{}", self.as_str(), self.normalize(raw)?))
    }

    /// The web page of a normalised id.
    pub fn url(self, id: &str) -> String {
        match self {
            IdKind::Doi => format!("https://doi.org/{id}"),
            IdKind::Arxiv => format!("https://arxiv.org/abs/{id}"),
            IdKind::Pmid => format!("https://pubmed.ncbi.nlm.nih.gov/{id}/"),
            IdKind::Isbn => format!("https://openlibrary.org/isbn/{id}"),
            IdKind::Orcid => format!("https://orcid.org/{id}"),
            IdKind::Wikidata => format!("https://www.wikidata.org/wiki/{id}"),
            IdKind::Mesh => format!("https://id.nlm.nih.gov/mesh/{id}.html"),
        }
    }
}

impl fmt::Display for IdKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An identifier pasted on its own (a DOI, an arXiv id or URL, a PubMed
/// URL or `PMID:` number, an ISBN, an ORCID, a Wikidata or MeSH id): its
/// kind and normalised form. Bare digits are read as a PubMed id.
pub fn detect(raw: &str) -> Option<(IdKind, String)> {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    let prefixed = |p: &[&str]| p.iter().any(|p| lower.starts_with(p));
    let order: &[IdKind] = if prefixed(&["arxiv", "https://arxiv.org", "http://arxiv.org"]) {
        &[IdKind::Arxiv]
    } else if prefixed(&["pmid", "https://pubmed", "http://pubmed"]) {
        &[IdKind::Pmid]
    } else if prefixed(&["isbn"]) {
        &[IdKind::Isbn]
    } else if lower.contains("orcid.org") {
        &[IdKind::Orcid]
    } else if lower.contains("wikidata.org") {
        &[IdKind::Wikidata]
    } else if prefixed(&["mesh:"]) || lower.contains("nlm.nih.gov/mesh") {
        &[IdKind::Mesh]
    } else {
        // A DOI first (it has a `10.` and a `/`), then the shapes that
        // cannot be confused: arXiv's `NNNN.NNNNN`, ORCID's four groups,
        // `Q…`, `D……`; ISBN before PubMed, since both are digits.
        &[
            IdKind::Doi,
            IdKind::Arxiv,
            IdKind::Orcid,
            IdKind::Wikidata,
            IdKind::Mesh,
            IdKind::Isbn,
            IdKind::Pmid,
        ]
    };
    order.iter().find_map(|k| k.normalize(s).map(|id| (*k, id)))
}

/// Cut any of `prefixes` (case ignored) from the start of `s`, repeatedly.
fn strip<'a>(mut s: &'a str, prefixes: &[&str]) -> &'a str {
    loop {
        let before = s;
        for p in prefixes {
            if s.len() >= p.len() && s[..p.len()].eq_ignore_ascii_case(p) {
                s = s[p.len()..].trim_start();
            }
        }
        if s == before {
            return s;
        }
    }
}

fn doi(s: &str) -> Option<String> {
    let s = strip(
        s,
        &[
            "https://",
            "http://",
            "dx.doi.org/",
            "www.doi.org/",
            "doi.org/",
            "doi:",
            "doi ",
        ],
    );
    let s = s.trim_end_matches(['.', ',', ';']).to_lowercase();
    let (prefix, suffix) = s.split_once('/')?;
    let registrant = prefix.strip_prefix("10.")?;
    (!registrant.is_empty()
        && registrant.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !suffix.is_empty()
        && !suffix.chars().any(char::is_whitespace))
    .then_some(s)
}

fn arxiv(s: &str) -> Option<String> {
    let s = strip(
        s,
        &[
            "https://",
            "http://",
            "www.",
            "export.",
            "arxiv.org/abs/",
            "arxiv.org/pdf/",
            "arxiv:",
        ],
    );
    let s = s.strip_suffix(".pdf").unwrap_or(s).trim_end_matches('/');
    // Without its version: `2101.00001v3` -> `2101.00001`.
    let s = match s.rfind('v') {
        Some(i) if i > 0 && s[i + 1..].bytes().all(|b| b.is_ascii_digit()) && i + 1 < s.len() => {
            &s[..i]
        }
        _ => s,
    };
    // New style: YYMM.NNNN(N).
    if let Some((ym, n)) = s.split_once('.')
        && ym.len() == 4
        && ym.bytes().all(|b| b.is_ascii_digit())
        && (4..=5).contains(&n.len())
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(s.to_owned());
    }
    // Old style: archive(.SUB)/YYMMNNN.
    let (archive, num) = s.split_once('/')?;
    let valid_archive = !archive.is_empty()
        && archive
            .chars()
            .all(|c| c.is_ascii_alphabetic() || c == '-' || c == '.');
    (valid_archive && num.len() == 7 && num.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{}/{num}", archive.to_ascii_lowercase()))
}

fn pmid(s: &str) -> Option<String> {
    let s = strip(
        s,
        &[
            "https://",
            "http://",
            "www.",
            "pubmed.ncbi.nlm.nih.gov/",
            "ncbi.nlm.nih.gov/pubmed/",
            "pmid:",
            "pmid",
        ],
    );
    let s = s.trim_end_matches('/').trim();
    let s = s.trim_start_matches('0');
    (!s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.to_owned())
}

fn isbn(s: &str) -> Option<String> {
    let s = strip(s, &["isbn-13:", "isbn-10:", "isbn:", "isbn"]);
    let chars: String = s
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    match chars.len() {
        13 if chars.bytes().all(|b| b.is_ascii_digit()) => {
            let sum: u32 = chars
                .bytes()
                .enumerate()
                .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 1 } else { 3 })
                .sum();
            (sum % 10 == 0).then_some(chars)
        }
        10 => {
            let (body, check) = chars.split_at(9);
            if !body.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let check = match check {
                "X" => 10,
                d => d.parse::<u32>().ok()?,
            };
            let sum: u32 = body
                .bytes()
                .enumerate()
                .map(|(i, b)| u32::from(b - b'0') * (10 - i as u32))
                .sum::<u32>()
                + check;
            if sum % 11 != 0 {
                return None;
            }
            // As ISBN-13, so the two spellings of one book are one key.
            let thirteen = format!("978{body}");
            let sum: u32 = thirteen
                .bytes()
                .enumerate()
                .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 1 } else { 3 })
                .sum();
            Some(format!("{thirteen}{}", (10 - sum % 10) % 10))
        }
        _ => None,
    }
}

fn orcid(s: &str) -> Option<String> {
    let s = strip(
        s,
        &[
            "https://",
            "http://",
            "www.",
            "orcid.org/",
            "orcid:",
            "orcid",
        ],
    );
    let digits: String = s
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if digits.len() != 16
        || !digits[..15].bytes().all(|b| b.is_ascii_digit())
        || !matches!(digits.as_bytes()[15], b'0'..=b'9' | b'X')
    {
        return None;
    }
    // ISO 7064 11,2 check digit.
    let total = digits[..15]
        .bytes()
        .fold(0u32, |t, b| (t + u32::from(b - b'0')) * 2);
    let check = (12 - total % 11) % 11;
    let want = if check == 10 {
        'X'
    } else {
        char::from(b'0' + check as u8)
    };
    if !digits.ends_with(want) {
        return None;
    }
    Some(format!(
        "{}-{}-{}-{}",
        &digits[..4],
        &digits[4..8],
        &digits[8..12],
        &digits[12..]
    ))
}

fn wikidata(s: &str) -> Option<String> {
    let s = strip(
        s,
        &[
            "https://",
            "http://",
            "www.",
            "m.",
            "wikidata.org/wiki/",
            "wikidata.org/entity/",
            "wikidata:",
            "wd:",
        ],
    );
    let s = s.trim_end_matches('/');
    let rest = s.strip_prefix(['Q', 'q'])?;
    (!rest.is_empty() && !rest.starts_with('0') && rest.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("Q{rest}"))
}

fn mesh(s: &str) -> Option<String> {
    let s = strip(s, &["https://", "http://", "id.nlm.nih.gov/mesh/", "mesh:"]);
    let s = s.strip_suffix(".html").unwrap_or(s).trim_end_matches('/');
    let mut chars = s.chars();
    let head = chars.next()?.to_ascii_uppercase();
    let rest = chars.as_str();
    (matches!(head, 'D' | 'C')
        && (6..=9).contains(&rest.len())
        && rest.bytes().all(|b| b.is_ascii_digit()))
    .then(|| format!("{head}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dois_lose_their_prefixes_and_case() {
        for raw in [
            "10.1038/Nature12373",
            "doi:10.1038/nature12373",
            "https://doi.org/10.1038/nature12373",
            "http://dx.doi.org/10.1038/NATURE12373.",
        ] {
            assert_eq!(
                IdKind::Doi.normalize(raw).as_deref(),
                Some("10.1038/nature12373"),
                "{raw}"
            );
        }
        assert_eq!(IdKind::Doi.normalize("11.1/x"), None);
        assert_eq!(IdKind::Doi.normalize("10.1038"), None);
    }

    #[test]
    fn arxiv_ids_lose_versions_and_urls() {
        assert_eq!(
            IdKind::Arxiv.normalize("arXiv:2101.00001v3").as_deref(),
            Some("2101.00001")
        );
        assert_eq!(
            IdKind::Arxiv
                .normalize("https://arxiv.org/pdf/1706.03762v7.pdf")
                .as_deref(),
            Some("1706.03762")
        );
        assert_eq!(
            IdKind::Arxiv.normalize("hep-th/9901001v1").as_deref(),
            Some("hep-th/9901001")
        );
        assert_eq!(IdKind::Arxiv.normalize("1706.3"), None);
    }

    #[test]
    fn isbn_10_becomes_13() {
        assert_eq!(
            IdKind::Isbn.normalize("0-306-40615-2").as_deref(),
            Some("9780306406157")
        );
        assert_eq!(
            IdKind::Isbn.normalize("ISBN 978-0-306-40615-7").as_deref(),
            Some("9780306406157")
        );
        assert_eq!(IdKind::Isbn.normalize("978-0-306-40615-8"), None);
    }

    #[test]
    fn orcid_wikidata_mesh_pmid() {
        assert_eq!(
            IdKind::Orcid
                .normalize("https://orcid.org/0000-0002-1825-0097")
                .as_deref(),
            Some("0000-0002-1825-0097")
        );
        assert_eq!(IdKind::Orcid.normalize("0000-0002-1825-0098"), None);
        assert_eq!(
            IdKind::Wikidata
                .normalize("https://www.wikidata.org/wiki/q11173")
                .as_deref(),
            Some("Q11173")
        );
        assert_eq!(
            IdKind::Mesh.normalize("mesh:d009369").as_deref(),
            Some("D009369")
        );
        assert_eq!(IdKind::Mesh.normalize("D12"), None);
        assert_eq!(
            IdKind::Pmid
                .normalize("https://pubmed.ncbi.nlm.nih.gov/23831764/")
                .as_deref(),
            Some("23831764")
        );
        assert_eq!(IdKind::Doi.key("DOI:10.1/A").as_deref(), Some("doi:10.1/a"));
    }

    #[test]
    fn pasted_ids_are_recognised() {
        let kind = |s: &str| detect(s).map(|(k, _)| k);
        assert_eq!(kind("10.1038/nature12373"), Some(IdKind::Doi));
        assert_eq!(kind("https://doi.org/10.1/x"), Some(IdKind::Doi));
        assert_eq!(kind("2101.00001"), Some(IdKind::Arxiv));
        assert_eq!(kind("arXiv:hep-th/9901001"), Some(IdKind::Arxiv));
        assert_eq!(kind("PMID: 23831764"), Some(IdKind::Pmid));
        assert_eq!(kind("23831764"), Some(IdKind::Pmid));
        assert_eq!(kind("9780306406157"), Some(IdKind::Isbn));
        assert_eq!(kind("0000-0002-1825-0097"), Some(IdKind::Orcid));
        assert_eq!(kind("Q42"), Some(IdKind::Wikidata));
        assert_eq!(kind("D009369"), Some(IdKind::Mesh));
        assert_eq!(kind("hello world"), None);
    }
}
