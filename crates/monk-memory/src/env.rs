//! Neo4j's address and credentials: from the vault's env file
//! (`[neo4j] env_file`, `.monk/neo4j.env`), overridden by the process
//! environment. `NEO4J_URI` may be `bolt://`/`neo4j://` (the Query API is
//! then on 7474 for 7687) or the Query API's own `http(s)://` origin;
//! `NEO4J_HTTP_URI` names that origin when the ports differ.
//!
//! The password comes from, in order: `NEO4J_PASSWORD` in the environment,
//! the env file, then the OS keychain (account [`keychain_account`], saved
//! by `monk memory login`).

use std::fs;
use std::path::Path;

use crate::MemoryError;

/// Where Neo4j is and how to sign in. `Debug` hides the password.
#[derive(Clone)]
pub struct Neo4jEnv {
    /// `NEO4J_URI`: a `bolt://`, `neo4j://` or `http(s)://` address.
    pub uri: String,
    /// `NEO4J_HTTP_URI`: the Query API's origin, when it is not on the default port.
    pub http_uri: Option<String>,
    /// `NEO4J_USERNAME`, `neo4j` if unset.
    pub username: String,
    /// `NEO4J_PASSWORD`.
    pub password: String,
    /// `NEO4J_DATABASE`, `neo4j` if unset.
    pub database: String,
    /// Where the password came from.
    pub password_from: PasswordSource,
}

/// Where the backup's password was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordSource {
    /// `NEO4J_PASSWORD` in the process environment.
    Environment,
    /// `NEO4J_PASSWORD` in the env file.
    EnvFile,
    /// The OS keychain.
    Keychain,
}

impl PasswordSource {
    /// For `monk memory status` and the app: "the keychain", ….
    pub fn label(self) -> &'static str {
        match self {
            PasswordSource::Environment => "the environment",
            PasswordSource::EnvFile => "the env file",
            PasswordSource::Keychain => "the keychain",
        }
    }
}

/// The keychain account holding the password for the Neo4j at `uri`:
/// `neo4j-backup:<host>`, so two backups can coexist.
pub fn keychain_account(uri: &str) -> String {
    let host = monk_core::net::url_host(uri).unwrap_or(uri);
    format!("neo4j-backup:{host}")
}

impl std::fmt::Debug for Neo4jEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Neo4jEnv")
            .field("uri", &self.uri)
            .field("http_uri", &self.http_uri)
            .field("username", &self.username)
            .field("password", &"…")
            .field("database", &self.database)
            .field("password_from", &self.password_from)
            .finish()
    }
}

const KEYS: [&str; 5] = [
    "NEO4J_URI",
    "NEO4J_HTTP_URI",
    "NEO4J_USERNAME",
    "NEO4J_PASSWORD",
    "NEO4J_DATABASE",
];

impl Neo4jEnv {
    /// From `file` (if it exists), each key overridden by the process
    /// environment.
    pub fn load(file: &Path) -> Result<Neo4jEnv, MemoryError> {
        let text = match fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(source) => {
                return Err(MemoryError::Io {
                    path: file.to_path_buf(),
                    source,
                });
            }
        };
        Neo4jEnv::from_pairs(
            &text,
            |k| std::env::var(k).ok(),
            |account| monk_core::keychain::get(account).ok().flatten(),
        )
    }

    fn from_pairs(
        text: &str,
        process: impl Fn(&str) -> Option<String>,
        keychain: impl Fn(&str) -> Option<String>,
    ) -> Result<Neo4jEnv, MemoryError> {
        let mut values: [Option<String>; 5] = Default::default();
        for line in text.lines() {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if let Some(i) = KEYS.iter().position(|key| *key == k.trim()) {
                let v = v.trim().trim_matches('"').trim_matches('\'');
                values[i] = Some(v.to_owned()).filter(|v| !v.is_empty());
            }
        }
        let mut password_from = PasswordSource::EnvFile;
        for (i, k) in KEYS.iter().enumerate() {
            if let Some(v) = process(k).filter(|v| !v.is_empty()) {
                values[i] = Some(v);
                if *k == "NEO4J_PASSWORD" {
                    password_from = PasswordSource::Environment;
                }
            }
        }
        if values[3].is_none()
            && let Some(uri) = &values[0]
            && let Some(p) = keychain(&keychain_account(uri)).filter(|p| !p.is_empty())
        {
            values[3] = Some(p);
            password_from = PasswordSource::Keychain;
        }
        let [uri, http_uri, username, password, database] = values;
        let missing = |k: &str| {
            MemoryError::Env(format!(
                "{k} is not set: run `monk memory login`, or put it in the env file (see .env.example) or the environment"
            ))
        };
        Ok(Neo4jEnv {
            uri: uri.ok_or_else(|| missing("NEO4J_URI"))?,
            http_uri,
            username: username.unwrap_or_else(|| "neo4j".into()),
            password: password.ok_or_else(|| missing("NEO4J_PASSWORD"))?,
            database: database.unwrap_or_else(|| "neo4j".into()),
            password_from,
        })
    }

    /// The Query API's origin, `http(s)://host:port`.
    pub fn query_api_origin(&self) -> Result<String, MemoryError> {
        if let Some(h) = &self.http_uri {
            return Ok(h.trim_end_matches('/').to_owned());
        }
        let (scheme, rest) = self
            .uri
            .split_once("://")
            .ok_or_else(|| MemoryError::Env(format!("NEO4J_URI {:?} has no scheme", self.uri)))?;
        let authority = rest.split('/').next().unwrap_or(rest);
        let (host, port) = split_port(authority);
        let (http, default_port) = match scheme {
            "http" => return Ok(format!("http://{authority}")),
            "https" => return Ok(format!("https://{authority}")),
            "bolt" | "neo4j" => ("http", "7474"),
            "bolt+s" | "neo4j+s" | "bolt+ssc" | "neo4j+ssc" => ("https", "7473"),
            other => {
                return Err(MemoryError::Env(format!(
                    "NEO4J_URI scheme {other}:// is not one Monk knows"
                )));
            }
        };
        match port {
            None | Some("7687") => Ok(format!("{http}://{host}:{default_port}")),
            Some(p) => Err(MemoryError::Env(format!(
                "NEO4J_URI uses bolt port {p}; set NEO4J_HTTP_URI to the Query API's address (http://{host}:…)"
            ))),
        }
    }

    /// Refuse a Neo4j that Monk must not send credentials and notes to:
    /// one on another machine when `allow_remote` is off, and any on
    /// another machine reached in plaintext (`bolt://`, `neo4j://`,
    /// `http://`). A remote backup takes `neo4j+s://`, `bolt+s://` or
    /// `https://`.
    pub fn check_transport(&self, allow_remote: bool) -> Result<(), MemoryError> {
        let origin = self.query_api_origin()?;
        if monk_core::net::is_loopback_url(&origin) {
            return Ok(());
        }
        let host = monk_core::net::url_host(&origin)
            .unwrap_or(&origin)
            .to_owned();
        if !allow_remote {
            return Err(MemoryError::Refused(format!(
                "Neo4j at {host} is not on this machine; set [memory] allow_remote = true to back up to it"
            )));
        }
        if !origin.starts_with("https://") {
            return Err(MemoryError::Refused(format!(
                "Neo4j at {host} would be reached in plaintext; use neo4j+s://, bolt+s:// or https:// for a server on another machine"
            )));
        }
        Ok(())
    }
}

fn split_port(authority: &str) -> (&str, Option<&str>) {
    if authority.starts_with('[') {
        // [::1]:7687
        return match authority.find(']') {
            Some(end) => (&authority[..=end], authority[end + 1..].strip_prefix(':')),
            None => (authority, None),
        };
    }
    match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, Some(p)),
        _ => (authority, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(text: &str) -> Neo4jEnv {
        Neo4jEnv::from_pairs(text, |_| None, |_| None).unwrap()
    }

    #[test]
    fn origins_and_the_loopback_guard() {
        let e = env("NEO4J_URI=bolt://127.0.0.1:7687\nNEO4J_PASSWORD='pw'\n# comment\n");
        assert_eq!(e.query_api_origin().unwrap(), "http://127.0.0.1:7474");
        assert_eq!(
            (
                e.username.as_str(),
                e.password.as_str(),
                e.database.as_str()
            ),
            ("neo4j", "pw", "neo4j")
        );
        assert!(e.check_transport(false).is_ok());
        assert!(!format!("{e:?}").contains("pw"));
        let e = env("NEO4J_URI=neo4j+s://db.example.org\nNEO4J_PASSWORD=x");
        assert_eq!(e.query_api_origin().unwrap(), "https://db.example.org:7473");
        assert!(matches!(
            e.check_transport(false),
            Err(MemoryError::Refused(_))
        ));
        assert!(e.check_transport(true).is_ok());
        // Plaintext off this machine is refused even when remote is allowed.
        let e = env("NEO4J_URI=bolt://db.example.org:7687\nNEO4J_PASSWORD=x");
        assert!(matches!(
            e.check_transport(true),
            Err(MemoryError::Refused(_))
        ));
        let e = env("NEO4J_URI=bolt://localhost:17687\nNEO4J_PASSWORD=x");
        assert!(e.query_api_origin().is_err());
        let e = env(
            "NEO4J_URI=bolt://localhost:17687\nNEO4J_HTTP_URI=http://localhost:17474/\nNEO4J_PASSWORD=x",
        );
        assert_eq!(e.query_api_origin().unwrap(), "http://localhost:17474");
        let e = env("NEO4J_URI=http://[::1]:7474\nNEO4J_PASSWORD=x");
        assert!(e.check_transport(false).is_ok());
        assert!(Neo4jEnv::from_pairs("NEO4J_URI=bolt://x", |_| None, |_| None).is_err());
        let over = Neo4jEnv::from_pairs(
            "NEO4J_URI=bolt://a\nNEO4J_PASSWORD=f",
            |k| (k == "NEO4J_PASSWORD").then(|| "p".into()),
            |_| None,
        )
        .unwrap();
        assert_eq!(over.password, "p");
        assert_eq!(over.password_from, PasswordSource::Environment);
    }

    #[test]
    fn the_password_comes_from_the_environment_then_the_file_then_the_keychain() {
        let kc = |account: &str| (account == "neo4j-backup:db.example.org").then(|| "kc".into());
        let uri = "NEO4J_URI=neo4j+s://db.example.org:7687\n";
        let e = Neo4jEnv::from_pairs(uri, |_| None, kc).unwrap();
        assert_eq!(
            (e.password.as_str(), e.password_from),
            ("kc", PasswordSource::Keychain)
        );
        let e = Neo4jEnv::from_pairs(&format!("{uri}NEO4J_PASSWORD=file"), |_| None, kc).unwrap();
        assert_eq!(
            (e.password.as_str(), e.password_from),
            ("file", PasswordSource::EnvFile)
        );
        let e = Neo4jEnv::from_pairs(
            &format!("{uri}NEO4J_PASSWORD=file"),
            |k| (k == "NEO4J_PASSWORD").then(|| "env".into()),
            kc,
        )
        .unwrap();
        assert_eq!(
            (e.password.as_str(), e.password_from),
            ("env", PasswordSource::Environment)
        );
        // Another host's password is not used.
        assert!(Neo4jEnv::from_pairs("NEO4J_URI=bolt://localhost", |_| None, kc).is_err());
        assert_eq!(keychain_account("bolt://[::1]:7687"), "neo4j-backup:::1");
    }
}
