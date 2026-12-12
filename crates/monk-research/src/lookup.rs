//! Metadata for a work from its identifier, on request (docs/adr/0030):
//!
//! - a DOI, through DOI content negotiation (Crossref, DataCite) as
//!   CSL-JSON;
//! - an arXiv id, through its DataCite DOI (`10.48550/arXiv.<id>`), so no
//!   XML is read;
//! - a PubMed id, through NCBI's E-utilities summary (JSON);
//! - an ISBN, through Open Library.
//!
//! And what a work cites, through OpenAlex. Only the identifier is sent.

use monk_core::ident::{self, IdKind};
use serde_json::Value;

use crate::ResearchError;
use crate::bib::from_csl;
use crate::fetch::{Fetch, FetchError, encode};
use crate::reference::{Person, Reference};

const CSL: &str = "application/vnd.citationstyles.csl+json";
const JSON: &str = "application/json";

/// The record for `raw`, a pasted identifier or URL (see
/// [`monk_core::ident::detect`]).
pub fn by_id(fetch: &dyn Fetch, raw: &str) -> Result<Reference, ResearchError> {
    let Some((kind, id)) = ident::detect(raw) else {
        return Err(ResearchError::Invalid(format!(
            "{:?} is not a DOI, arXiv id, PubMed id or ISBN",
            raw.trim()
        )));
    };
    match kind {
        IdKind::Doi => by_doi(fetch, &id),
        IdKind::Arxiv => {
            let mut r = by_doi(fetch, &format!("10.48550/arxiv.{id}"))?;
            r.set_id(IdKind::Arxiv, &id);
            r.kind = "preprint".into();
            Ok(r)
        }
        IdKind::Pmid => by_pmid(fetch, &id),
        IdKind::Isbn => by_isbn(fetch, &id),
        other => Err(ResearchError::Invalid(format!(
            "{} ids name people and concepts, not works",
            other.label()
        ))),
    }
}

pub(crate) fn get_json(
    fetch: &dyn Fetch,
    url: &str,
    accept: &str,
    what: &str,
) -> Result<Value, ResearchError> {
    let body = fetch.get(url, accept).map_err(|e| match e {
        FetchError::NotFound => ResearchError::NotFound(format!("no record for {what}")),
        FetchError::Failed(why) => ResearchError::Fetch(why),
    })?;
    serde_json::from_slice(&body)
        .map_err(|e| ResearchError::Parse(format!("the answer for {what} is not JSON: {e}")))
}

/// The CSL-JSON record of DOI `doi` (normalised).
pub fn by_doi(fetch: &dyn Fetch, doi: &str) -> Result<Reference, ResearchError> {
    let url = format!("https://doi.org/{}", encode(doi, "/:;()"));
    let v = get_json(fetch, &url, CSL, &format!("DOI {doi}"))?;
    let mut r = from_csl(&v)
        .ok_or_else(|| ResearchError::Parse(format!("the record for DOI {doi} has no title")))?;
    r.set_id(IdKind::Doi, doi);
    Ok(r)
}

/// PubMed's summary of article `pmid`.
pub fn by_pmid(fetch: &dyn Fetch, pmid: &str) -> Result<Reference, ResearchError> {
    let url = format!(
        "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esummary.fcgi?db=pubmed&retmode=json&id={}",
        encode(pmid, "")
    );
    let v = get_json(fetch, &url, JSON, &format!("PubMed {pmid}"))?;
    let doc = v
        .get("result")
        .and_then(|r| r.get(pmid))
        .filter(|d| d.get("error").is_none())
        .ok_or_else(|| ResearchError::NotFound(format!("no PubMed record {pmid}")))?;
    let s = |k: &str| {
        doc.get(k)
            .and_then(Value::as_str)
            .map(|s| s.trim().trim_end_matches('.').to_owned())
            .filter(|s| !s.is_empty())
    };
    let title =
        s("title").ok_or_else(|| ResearchError::Parse(format!("PubMed {pmid} has no title")))?;
    let mut r = Reference {
        kind: "paper".into(),
        title,
        authors: doc
            .get("authors")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.get("name").and_then(Value::as_str))
                    .map(Person::parse)
                    .collect()
            })
            .unwrap_or_default(),
        year: s("pubdate").and_then(|d| d.get(..4)?.parse().ok()),
        venue: s("fulljournalname").or_else(|| s("source")),
        volume: s("volume"),
        issue: s("issue"),
        pages: s("pages"),
        ..Reference::default()
    };
    r.set_id(IdKind::Pmid, pmid);
    if let Some(ids) = doc.get("articleids").and_then(Value::as_array) {
        for id in ids {
            if id.get("idtype").and_then(Value::as_str) == Some("doi")
                && let Some(v) = id.get("value").and_then(Value::as_str)
            {
                r.set_id(IdKind::Doi, v);
            }
        }
    }
    Ok(r)
}

/// Open Library's record of book `isbn` (ISBN-13).
pub fn by_isbn(fetch: &dyn Fetch, isbn: &str) -> Result<Reference, ResearchError> {
    let url = format!(
        "https://openlibrary.org/api/books?format=json&jscmd=data&bibkeys=ISBN:{}",
        encode(isbn, "")
    );
    let v = get_json(fetch, &url, JSON, &format!("ISBN {isbn}"))?;
    let doc = v.get(format!("ISBN:{isbn}")).ok_or_else(|| {
        ResearchError::NotFound(format!("no Open Library record for ISBN {isbn}"))
    })?;
    let title = doc
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(|| ResearchError::Parse(format!("ISBN {isbn} has no title")))?;
    let title = match doc.get("subtitle").and_then(Value::as_str) {
        Some(sub) => format!("{title}: {sub}"),
        None => title.to_owned(),
    };
    let names = |k: &str| -> Vec<String> {
        doc.get(k)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.get("name").and_then(Value::as_str))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut r = Reference {
        kind: "book".into(),
        title,
        authors: names("authors").iter().map(|n| Person::parse(n)).collect(),
        publisher: names("publishers").into_iter().next(),
        year: doc
            .get("publish_date")
            .and_then(Value::as_str)
            .and_then(|d| {
                d.split(|c: char| !c.is_ascii_digit())
                    .find(|p| p.len() == 4)
                    .and_then(|y| y.parse().ok())
            }),
        url: doc.get("url").and_then(Value::as_str).map(str::to_owned),
        ..Reference::default()
    };
    r.set_id(IdKind::Isbn, isbn);
    Ok(r)
}

/// The DOIs of the works `doi` cites, as OpenAlex knows them (those without
/// a DOI are left out).
pub fn references(fetch: &dyn Fetch, doi: &str) -> Result<Vec<String>, ResearchError> {
    let url = format!(
        "https://api.openalex.org/works/doi:{}?select=referenced_works",
        encode(doi, "/:")
    );
    let v = get_json(fetch, &url, JSON, &format!("DOI {doi} in OpenAlex"))?;
    let works: Vec<String> = v
        .get("referenced_works")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter_map(|w| w.rsplit('/').next())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut dois = Vec::new();
    for chunk in works.chunks(50) {
        let url = format!(
            "https://api.openalex.org/works?per-page=50&select=doi&filter=openalex_id:{}",
            chunk.join("|")
        );
        let v = get_json(fetch, &url, JSON, "the works it cites")?;
        for w in v
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(d) = w
                .get("doi")
                .and_then(Value::as_str)
                .and_then(|d| IdKind::Doi.normalize(d))
                && !dois.contains(&d)
            {
                dois.push(d);
            }
        }
    }
    Ok(dois)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::Canned;

    #[test]
    fn a_doi_an_arxiv_id_a_pmid_and_an_isbn() {
        let fetch = Canned::new()
            .with(
                "https://doi.org/10.1038/nrn.2017.55",
                r#"{"type":"article-journal","title":"Sleep","author":[{"family":"Walker","given":"M"}],"issued":{"date-parts":[[2017]]},"DOI":"10.1038/NRN.2017.55"}"#,
            )
            .with(
                "https://doi.org/10.48550/arxiv.1706.03762",
                r#"{"type":"article","title":"Attention Is All You Need","DOI":"10.48550/ARXIV.1706.03762","issued":{"date-parts":[[2017]]}}"#,
            )
            .with(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esummary.fcgi?db=pubmed&retmode=json&id=123",
                r#"{"result":{"uids":["123"],"123":{"title":"A trial.","authors":[{"name":"Doe J","authtype":"Author"}],"pubdate":"2019 Mar 4","fulljournalname":"The Lancet","articleids":[{"idtype":"doi","value":"10.1/LANCET"}]}}}"#,
            )
            .with(
                "https://openlibrary.org/api/books?format=json&jscmd=data&bibkeys=ISBN:9780306406157",
                r#"{"ISBN:9780306406157":{"title":"Book","subtitle":"Sub","authors":[{"name":"Jane Roe"}],"publishers":[{"name":"Pub"}],"publish_date":"March 1999"}}"#,
            );
        let r = by_id(&fetch, "https://doi.org/10.1038/NRN.2017.55").unwrap();
        assert_eq!((r.title.as_str(), r.year), ("Sleep", Some(2017)));
        assert_eq!(r.id(IdKind::Doi), Some("10.1038/nrn.2017.55"));
        let r = by_id(&fetch, "arXiv:1706.03762v7").unwrap();
        assert_eq!(r.kind, "preprint");
        assert_eq!(r.id(IdKind::Arxiv), Some("1706.03762"));
        let r = by_id(&fetch, "PMID: 123").unwrap();
        assert_eq!(r.title, "A trial");
        assert_eq!(r.authors[0].display(), "J. Doe");
        assert_eq!(r.year, Some(2019));
        assert_eq!(r.id(IdKind::Doi), Some("10.1/lancet"));
        let r = by_id(&fetch, "0-306-40615-2").unwrap();
        assert_eq!(r.title, "Book: Sub");
        assert_eq!(r.year, Some(1999));
        assert!(matches!(
            by_id(&fetch, "10.1/missing"),
            Err(ResearchError::NotFound(_))
        ));
        assert!(matches!(
            by_id(&fetch, "Q42"),
            Err(ResearchError::Invalid(_))
        ));
        assert!(matches!(
            by_id(&fetch, "nonsense"),
            Err(ResearchError::Invalid(_))
        ));
    }

    #[test]
    fn openalex_references_as_dois() {
        let fetch = Canned::new()
            .with(
                "https://api.openalex.org/works/doi:10.1/a?select=referenced_works",
                r#"{"referenced_works":["https://openalex.org/W1","https://openalex.org/W2"]}"#,
            )
            .with(
                "https://api.openalex.org/works?per-page=50&select=doi&filter=openalex_id:W1|W2",
                r#"{"results":[{"doi":"https://doi.org/10.1/B"},{"doi":null}]}"#,
            );
        assert_eq!(references(&fetch, "10.1/a").unwrap(), ["10.1/b"]);
    }
}
