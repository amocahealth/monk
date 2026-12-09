//! Neo4j's address and credentials: from the vault's env file
//! (`[neo4j] env_file`, `.monk/neo4j.env`), overridden by the process
//! environment. `NEO4J_URI` may be `bolt://`/`neo4j://` (the Query API is
//! then on 7474 for 7687) or the Query API's own `http(s)://` origin;
//! `NEO4J_HTTP_URI` names that origin when the ports differ.

use std::fs;
use std::path::Path;

use crate::MemoryError;

#[derive(Clone)]
pub struct Neo4jEnv {
    pub uri: String,
    pub http_uri: Option<String>,
    pub username: String,
    pub password: String,
    pub database: String,
}

impl std::fmt::Debug for Neo4jEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Neo4jEnv")
            .field("uri", &self.uri)
            .field("http_uri", &self.http_uri)
            .field("username", &self.username)
            .field("password", &"…")
            .field("database", &self.database)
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
        Neo4jEnv::from_pairs(&text, |k| std::env::var(k).ok())
    }

    fn from_pairs(
        text: &str,
        process: impl Fn(&str) -> Option<String>,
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
        for (i, k) in KEYS.iter().enumerate() {
            if let Some(v) = process(k).filter(|v| !v.is_empty()) {
                values[i] = Some(v);
            }
        }
        let [uri, http_uri, username, password, database] = values;
        let missing = |k: &str| {
            MemoryError::Env(format!(
                "{k} is not set: put it in the vault's .monk/neo4j.env (see .env.example) or the environment"
            ))
        };
        Ok(Neo4jEnv {
            uri: uri.ok_or_else(|| missing("NEO4J_URI"))?,
            http_uri,
            username: username.unwrap_or_else(|| "neo4j".into()),
            password: password.ok_or_else(|| missing("NEO4J_PASSWORD"))?,
            database: database.unwrap_or_else(|| "neo4j".into()),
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

    /// Refuse a Neo4j that is not on this machine unless allowed.
    pub fn check_local(&self, allow_remote: bool) -> Result<(), MemoryError> {
        if allow_remote {
            return Ok(());
        }
        let origin = self.query_api_origin()?;
        let authority = origin.split_once("://").map_or(origin.as_str(), |(_, r)| r);
        let (host, _) = split_port(authority);
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let local = host == "localhost"
            || host == "::1"
            || host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| ip.is_loopback());
        if local {
            Ok(())
        } else {
            Err(MemoryError::Refused(format!(
                "Neo4j at {host} is not on this machine; set [memory] allow_remote = true to use it"
            )))
        }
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
        Neo4jEnv::from_pairs(text, |_| None).unwrap()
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
        assert!(e.check_local(false).is_ok());
        assert!(!format!("{e:?}").contains("pw"));
        let e = env("NEO4J_URI=neo4j+s://db.example.org\nNEO4J_PASSWORD=x");
        assert_eq!(e.query_api_origin().unwrap(), "https://db.example.org:7473");
        assert!(matches!(e.check_local(false), Err(MemoryError::Refused(_))));
        assert!(e.check_local(true).is_ok());
        let e = env("NEO4J_URI=bolt://localhost:17687\nNEO4J_PASSWORD=x");
        assert!(e.query_api_origin().is_err());
        let e = env(
            "NEO4J_URI=bolt://localhost:17687\nNEO4J_HTTP_URI=http://localhost:17474/\nNEO4J_PASSWORD=x",
        );
        assert_eq!(e.query_api_origin().unwrap(), "http://localhost:17474");
        let e = env("NEO4J_URI=http://[::1]:7474\nNEO4J_PASSWORD=x");
        assert!(e.check_local(false).is_ok());
        assert!(Neo4jEnv::from_pairs("NEO4J_URI=bolt://x", |_| None).is_err());
        let over = Neo4jEnv::from_pairs("NEO4J_URI=bolt://a\nNEO4J_PASSWORD=f", |k| {
            (k == "NEO4J_PASSWORD").then(|| "p".into())
        })
        .unwrap();
        assert_eq!(over.password, "p");
    }
}
