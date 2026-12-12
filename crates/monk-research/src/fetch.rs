//! The network, only on request (docs/adr/0030): a [`Fetch`] sends a GET
//! with Monk's user agent and nothing about the user; [`Cached`] keeps each
//! answer under `.monk/cache/lookup/`, so asking twice goes online once;
//! [`Canned`] answers from a table, for tests.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// The largest answer read: lookups are small JSON documents.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The server has nothing at that address (HTTP 404 or 410).
    NotFound,
    /// Anything else: no network, a timeout, another HTTP error.
    Failed(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::NotFound => f.write_str("not found"),
            FetchError::Failed(why) => f.write_str(why),
        }
    }
}

/// Something that can GET a URL.
pub trait Fetch: Send + Sync {
    /// The body at `url`, asking for media type `accept`.
    fn get(&self, url: &str, accept: &str) -> Result<Vec<u8>, FetchError>;
}

/// HTTPS through `reqwest`, with Monk's user agent and a time limit.
pub struct Http {
    client: reqwest::blocking::Client,
}

impl Http {
    /// A client that gives up after `timeout`.
    pub fn new(timeout: Duration) -> Result<Http, FetchError> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(monk_core::brand::user_agent())
            .timeout(timeout)
            .build()
            .map_err(|e| FetchError::Failed(e.to_string()))?;
        Ok(Http { client })
    }
}

impl Fetch for Http {
    fn get(&self, url: &str, accept: &str) -> Result<Vec<u8>, FetchError> {
        let resp = self
            .client
            .get(url)
            .header(reqwest::header::ACCEPT, accept)
            .send()
            .map_err(|e| FetchError::Failed(format!("{}: {e}", host(url))))?;
        let status = resp.status();
        if status.as_u16() == 404 || status.as_u16() == 410 {
            return Err(FetchError::NotFound);
        }
        if !status.is_success() {
            return Err(FetchError::Failed(format!(
                "{} answered {status}",
                host(url)
            )));
        }
        let mut body = Vec::new();
        resp.take(MAX_BYTES)
            .read_to_end(&mut body)
            .map_err(|e| FetchError::Failed(e.to_string()))?;
        Ok(body)
    }
}

fn host(url: &str) -> &str {
    monk_core::net::url_host(url).unwrap_or(url)
}

/// A [`Fetch`] that keeps every answer in a folder (`.monk/cache/lookup/`)
/// and answers from it next time. Not-found answers are not kept.
pub struct Cached<'a> {
    inner: &'a dyn Fetch,
    dir: PathBuf,
    /// Ask the network again even when an answer is kept.
    pub refresh: bool,
}

impl<'a> Cached<'a> {
    /// Answers from `dir`, else from `inner`.
    pub fn new(inner: &'a dyn Fetch, dir: impl Into<PathBuf>) -> Cached<'a> {
        Cached {
            inner,
            dir: dir.into(),
            refresh: false,
        }
    }

    fn file(&self, url: &str, accept: &str) -> PathBuf {
        let key = blake3::hash(format!("{accept}\n{url}").as_bytes()).to_hex();
        self.dir.join(format!("{}.json", &key[..32]))
    }
}

impl Fetch for Cached<'_> {
    fn get(&self, url: &str, accept: &str) -> Result<Vec<u8>, FetchError> {
        let file = self.file(url, accept);
        if !self.refresh
            && let Ok(body) = std::fs::read(&file)
        {
            return Ok(body);
        }
        let body = self.inner.get(url, accept)?;
        // A cache that cannot be written is only slower.
        if std::fs::create_dir_all(&self.dir).is_ok() {
            let tmp = file.with_extension("tmp");
            if std::fs::write(&tmp, &body).is_ok() {
                _ = std::fs::rename(&tmp, &file);
            }
        }
        Ok(body)
    }
}

/// Answers from a table, and remembers what was asked: for tests, so that
/// they never touch the network.
#[derive(Default)]
pub struct Canned {
    answers: HashMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Canned {
    /// No answers yet: every URL is not found.
    pub fn new() -> Canned {
        Canned::default()
    }

    /// Answer `url` with `body`.
    pub fn with(mut self, url: &str, body: &str) -> Canned {
        self.answers
            .insert(url.to_owned(), body.as_bytes().to_vec());
        self
    }

    /// The URLs asked for, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().map(|a| a.clone()).unwrap_or_default()
    }
}

impl Fetch for Canned {
    fn get(&self, url: &str, _accept: &str) -> Result<Vec<u8>, FetchError> {
        if let Ok(mut a) = self.asked.lock() {
            a.push(url.to_owned());
        }
        self.answers.get(url).cloned().ok_or(FetchError::NotFound)
    }
}

/// Percent-encode the characters of `s` that cannot stand in a URL path or
/// query value as they are. `keep` lists extra characters left alone
/// (`/` in a DOI path).
pub fn encode(s: &str, keep: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric() || "-._~".contains(c) || keep.contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_answers_the_second_time() {
        let dir = tempfile::tempdir().unwrap();
        let canned = Canned::new().with("https://x/a", "{\"a\":1}");
        let cached = Cached::new(&canned, dir.path());
        assert_eq!(
            cached.get("https://x/a", "application/json").unwrap(),
            b"{\"a\":1}"
        );
        assert_eq!(
            cached.get("https://x/a", "application/json").unwrap(),
            b"{\"a\":1}"
        );
        assert_eq!(canned.asked().len(), 1);
        assert_eq!(cached.get("https://x/b", "x"), Err(FetchError::NotFound));
        let mut fresh = Cached::new(&canned, dir.path());
        fresh.refresh = true;
        fresh.get("https://x/a", "application/json").unwrap();
        assert_eq!(canned.asked().len(), 3);
    }

    #[test]
    fn encoding() {
        assert_eq!(encode("10.1/a<b> c", "/"), "10.1/a%3Cb%3E%20c");
        assert_eq!(encode("a/b", ""), "a%2Fb");
    }
}
