//! Zotero, through the Better BibTeX add-on's local endpoints
//! (docs/adr/0030). Zotero must be running with Better BibTeX; Monk asks
//! it, on this machine only, for the library or one collection as
//! CSL-JSON, which then imports like a file. Nothing leaves the machine:
//! an address that is not loopback is refused.

use monk_core::net::is_loopback_url;

use crate::ResearchError;
use crate::bib::{Parsed, parse_csl_json};
use crate::fetch::{Fetch, FetchError, encode};

/// Where Better BibTeX listens by default.
pub const DEFAULT_URL: &str = "http://127.0.0.1:23119";

/// A Zotero on this machine.
pub struct Zotero<'a> {
    fetch: &'a dyn Fetch,
    base: String,
}

impl<'a> Zotero<'a> {
    /// Zotero at `base` (e.g. [`DEFAULT_URL`]); refused unless it is this
    /// machine.
    pub fn new(fetch: &'a dyn Fetch, base: &str) -> Result<Zotero<'a>, ResearchError> {
        let base = base.trim().trim_end_matches('/');
        if !is_loopback_url(base) {
            return Err(ResearchError::Invalid(format!(
                "Zotero must be on this machine (localhost or 127.0.0.1), not {base}"
            )));
        }
        Ok(Zotero {
            fetch,
            base: base.to_owned(),
        })
    }

    /// Whether Zotero is running with Better BibTeX.
    pub fn ready(&self) -> Result<(), ResearchError> {
        let url = format!("{}/better-bibtex/cayw?probe=true", self.base);
        match self.fetch.get(&url, "text/plain") {
            Ok(body) if String::from_utf8_lossy(&body).trim() == "ready" => Ok(()),
            Ok(_) => Err(ResearchError::Fetch(
                "Zotero answered, but Better BibTeX is not ready yet".into(),
            )),
            Err(FetchError::NotFound) => Err(ResearchError::Fetch(
                "Zotero is running without the Better BibTeX add-on".into(),
            )),
            Err(FetchError::Failed(_)) => Err(ResearchError::Fetch(
                "Zotero is not running (start it, with Better BibTeX installed)".into(),
            )),
        }
    }

    /// The whole library, or the collection at `collection` (its path,
    /// `Thesis/Chapter 2`), as records.
    pub fn export(&self, collection: Option<&str>) -> Result<Parsed, ResearchError> {
        let url = match collection.map(str::trim).filter(|c| !c.is_empty()) {
            None => format!("{}/better-bibtex/export/library?/1/library.json", self.base),
            Some(c) => {
                let path = c
                    .trim_matches('/')
                    .split('/')
                    .map(|part| encode(part, ""))
                    .collect::<Vec<_>>()
                    .join("/");
                format!(
                    "{}/better-bibtex/export/collection?/1/{path}.json",
                    self.base
                )
            }
        };
        let body = self
            .fetch
            .get(&url, "application/json")
            .map_err(|e| match e {
                FetchError::NotFound => ResearchError::NotFound(match collection {
                    Some(c) => format!("Zotero has no collection {c:?}"),
                    None => "Zotero did not export its library".into(),
                }),
                FetchError::Failed(why) => ResearchError::Fetch(why),
            })?;
        parse_csl_json(&String::from_utf8_lossy(&body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::Canned;

    #[test]
    fn only_this_machine() {
        let f = Canned::new();
        assert!(Zotero::new(&f, "http://zotero.example.com:23119").is_err());
        assert!(Zotero::new(&f, "http://192.168.1.4:23119").is_err());
        assert!(Zotero::new(&f, DEFAULT_URL).is_ok());
        assert!(Zotero::new(&f, "http://localhost:23119/").is_ok());
    }

    #[test]
    fn ready_and_export_a_collection() {
        let f = Canned::new()
            .with(
                "http://127.0.0.1:23119/better-bibtex/cayw?probe=true",
                "ready",
            )
            .with(
                "http://127.0.0.1:23119/better-bibtex/export/collection?/1/Thesis/Chapter%202.json",
                r#"[{"id":"doe2020","type":"article-journal","title":"T"}]"#,
            );
        let z = Zotero::new(&f, DEFAULT_URL).unwrap();
        z.ready().unwrap();
        let p = z.export(Some("Thesis/Chapter 2")).unwrap();
        assert_eq!(p.references[0].citekey.as_deref(), Some("doe2020"));
        assert!(matches!(z.export(None), Err(ResearchError::NotFound(_))));
        let down = Canned::new();
        let z = Zotero::new(&down, DEFAULT_URL).unwrap();
        assert!(z.ready().is_err());
    }
}
