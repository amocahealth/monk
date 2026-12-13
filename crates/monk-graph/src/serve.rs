//! A long-lived `relate serve` for one store (docs/adr/0014), and the HTTP
//! Query API client that writable [`Relate`](crate::Relate) handles use
//! while it runs.
//!
//! Whoever serves a store (the desktop app, `monk watch`) writes
//! `<store>.serve.json` beside it, readable only by the user: the port and a
//! random password. A writable handle that finds the file sends its
//! statements to that server, so the CLI keeps working while the app holds
//! the store. Read-only handles never use it: Relate 1.5 does not enforce
//! read-only access over HTTP, while `relate query --read-only` does.

use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::{GraphError, Params, Row};

/// What a running server publishes for clients.
#[derive(Debug, Clone, PartialEq)]
pub struct Discovery {
    /// The server's process (on Unix, the shell that runs it).
    pub pid: u32,
    /// The HTTP port on `127.0.0.1`.
    pub port: u16,
    /// The user name to send.
    pub user: String,
    /// The random password to send.
    pub password: String,
}

/// `<store>.serve.json`: `.monk/graph` is served as `.monk/graph.serve.json`.
pub fn discovery_path(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push(".serve.json");
    db.with_file_name(name)
}

/// The server for `db`, if a file says one runs. Whether it answers is
/// found out by the first request. A store deleted under its server has
/// none: the server still holds the old files, and a write to it would
/// vanish with them.
pub fn discover(db: &Path) -> Option<Discovery> {
    if !db.exists() {
        return None;
    }
    read_discovery(db)
}

fn read_discovery(db: &Path) -> Option<Discovery> {
    let v: Value = serde_json::from_slice(&fs::read(discovery_path(db)).ok()?).ok()?;
    Some(Discovery {
        pid: u32::try_from(v["pid"].as_u64()?).ok()?,
        port: u16::try_from(v["port"].as_u64()?).ok()?,
        user: v["user"].as_str()?.to_owned(),
        password: v["password"].as_str()?.to_owned(),
    })
}

/// Why an HTTP call did not give an answer.
pub(crate) enum HttpError {
    /// Nothing listens (a stale file): use the process instead.
    Unreachable,
    Graph(GraphError),
}

static CLIENT: LazyLock<reqwest::blocking::Client> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .user_agent(monk_core::brand::user_agent())
        .connect_timeout(Duration::from_millis(500))
        .timeout(Duration::from_secs(600))
        .build()
        .unwrap_or_default()
});

impl Discovery {
    fn url(&self, tail: &str) -> String {
        format!("http://127.0.0.1:{}/db/neo4j/query/v2{tail}", self.port)
    }

    fn post(
        &self,
        method: reqwest::Method,
        tail: &str,
        body: Option<Value>,
    ) -> Result<Value, HttpError> {
        let mut req = CLIENT
            .request(method, self.url(tail))
            .basic_auth(&self.user, Some(&self.password))
            .header("accept", "application/json");
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().map_err(|e| {
            if e.is_connect() {
                HttpError::Unreachable
            } else {
                HttpError::Graph(GraphError::Failed {
                    status: None,
                    stderr: format!("relate serve: {e}"),
                })
            }
        })?;
        let status = resp.status();
        let text = resp.text().unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        // A file left by a server that was killed, whose port another
        // program now holds: the password is refused, or the answer is
        // not the Query API's.
        if status == reqwest::StatusCode::UNAUTHORIZED || (v.is_null() && !status.is_success()) {
            return Err(HttpError::Unreachable);
        }
        if let Some(err) = v["errors"].as_array().and_then(|e| e.first()) {
            return Err(HttpError::Graph(graph_error(status.as_u16(), err)));
        }
        if !status.is_success() {
            return Err(HttpError::Graph(GraphError::Failed {
                status: Some(i32::from(status.as_u16())),
                stderr: format!("relate serve answered {status}: {}", text.trim()),
            }));
        }
        Ok(v)
    }

    /// A statement with the parameters it names: a transaction shares one
    /// map, and sending all of it with every statement multiplies the bytes.
    fn body(statement: &str, params: &Params) -> Value {
        let used: Params = params
            .iter()
            .filter(|(k, _)| names_param(statement, k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        json!({"statement": statement, "parameters": used})
    }

    pub(crate) fn query(&self, cypher: &str, params: &Params) -> Result<Vec<Row>, HttpError> {
        let v = self.post(reqwest::Method::POST, "", Some(Self::body(cypher, params)))?;
        Ok(rows(&v))
    }

    /// All statements in one managed transaction: committed together, or
    /// rolled back.
    pub(crate) fn transaction(
        &self,
        statements: &[&str],
        params: &Params,
    ) -> Result<(), HttpError> {
        let Some((first, rest)) = statements.split_first() else {
            return Ok(());
        };
        let begun = self.post(
            reqwest::Method::POST,
            "/tx",
            Some(Self::body(first, params)),
        )?;
        let Some(id) = begun["transaction"]["id"].as_str().map(str::to_owned) else {
            return Err(HttpError::Graph(GraphError::Failed {
                status: None,
                stderr: "relate serve opened no transaction".into(),
            }));
        };
        let run = || -> Result<(), HttpError> {
            for s in rest {
                self.post(
                    reqwest::Method::POST,
                    &format!("/tx/{id}"),
                    Some(Self::body(s, params)),
                )?;
            }
            // A body (so a JSON content type) even when empty: Relate
            // refuses form-like requests as possible cross-site ones.
            self.post(
                reqwest::Method::POST,
                &format!("/tx/{id}/commit"),
                Some(json!({})),
            )
            .map(drop)
        };
        run().inspect_err(|_| {
            let _ = self.post(
                reqwest::Method::DELETE,
                &format!("/tx/{id}"),
                Some(json!({})),
            );
        })
    }
}

impl Discovery {
    /// All statements in one transaction, then rolled back: each one's rows.
    pub(crate) fn dry_run(
        &self,
        statements: &[&str],
        params: &Params,
    ) -> Result<Vec<Vec<Row>>, HttpError> {
        let Some((first, rest)) = statements.split_first() else {
            return Ok(Vec::new());
        };
        let begun = self.post(
            reqwest::Method::POST,
            "/tx",
            Some(Self::body(first, params)),
        )?;
        let Some(id) = begun["transaction"]["id"].as_str().map(str::to_owned) else {
            return Err(HttpError::Graph(GraphError::Failed {
                status: None,
                stderr: "relate serve opened no transaction".into(),
            }));
        };
        let mut out = vec![rows(&begun)];
        let run = |out: &mut Vec<Vec<Row>>| -> Result<(), HttpError> {
            for s in rest {
                let v = self.post(
                    reqwest::Method::POST,
                    &format!("/tx/{id}"),
                    Some(Self::body(s, params)),
                )?;
                out.push(rows(&v));
            }
            Ok(())
        };
        let ran = run(&mut out);
        // Always rolled back, whether the statements ran or not.
        let rolled = self.post(
            reqwest::Method::DELETE,
            &format!("/tx/{id}"),
            Some(json!({})),
        );
        ran?;
        rolled?;
        Ok(out)
    }
}

/// Whether `statement` mentions `$name` (not as the start of a longer name).
fn names_param(statement: &str, name: &str) -> bool {
    let pat = format!("${name}");
    statement.match_indices(&pat).any(|(i, _)| {
        !statement[i + pat.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// `{"data": {"fields": [...], "values": [[...]]}}` as rows.
fn rows(v: &Value) -> Vec<Row> {
    let fields: Vec<&str> = v["data"]["fields"]
        .as_array()
        .map(|f| f.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    v["data"]["values"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_array)
                .map(|vals| {
                    fields
                        .iter()
                        .zip(vals)
                        .map(|(f, v)| ((*f).to_owned(), v.clone()))
                        .collect::<Map<String, Value>>()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The HTTP API's GQL status as the codes the CLI uses.
fn graph_error(status: u16, err: &Value) -> GraphError {
    let gql = err["code"].as_str().unwrap_or_default();
    let message = err["message"].as_str().unwrap_or_default().to_owned();
    let code = match (status, gql.get(..2)) {
        (403, _) => "auth",
        (408, _) => "timeout",
        (429 | 503, _) => "busy",
        (_, Some("42" | "22")) => "validation_error",
        _ if message.contains("timed out") || message.contains("timeout") => "timeout",
        _ => "query_error",
    };
    GraphError::Query {
        code: code.into(),
        message,
        retryable: matches!(status, 429 | 503),
    }
}

/// A `relate serve` this process started and owns. Dropping it stops the
/// server and removes the discovery file.
pub struct Server {
    child: Child,
    discovery: Discovery,
    db: PathBuf,
}

impl Server {
    /// Serve `db` on a free loopback port with a fresh password, and publish
    /// it. Fails with `conflict` when another process holds the store.
    pub fn start(bin: &Path, db: &Path) -> Result<Server, GraphError> {
        if let Some(parent) = db.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut secret = [0u8; 16];
        getrandom::fill(&mut secret).map_err(|e| std::io::Error::other(e.to_string()))?;
        let password: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        let mut last = None;
        // Another program may take the port between probing and binding.
        for _ in 0..3 {
            let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
            let mut child = spawn(bin, db, port, &password)?;
            let discovery = Discovery {
                pid: child.id(),
                port,
                user: "monk".into(),
                password: password.clone(),
            };
            match wait_ready(&mut child, &discovery) {
                Ok(()) => {
                    write_private(
                        &discovery_path(db),
                        &json!({"pid": discovery.pid, "port": port, "user": "monk",
                                "password": password}),
                    )?;
                    return Ok(Server {
                        child,
                        discovery,
                        db: db.to_path_buf(),
                    });
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    if matches!(&e, GraphError::Query { code, .. } if code == "conflict") {
                        return Err(e);
                    }
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| GraphError::Failed {
            status: None,
            stderr: "relate serve did not start".into(),
        }))
    }

    /// What this server published for clients.
    pub fn discovery(&self) -> &Discovery {
        &self.discovery
    }

    /// Stop the server: SIGTERM where there is one, a kill after two seconds
    /// otherwise.
    pub fn stop(mut self) {
        self.shutdown("TERM");
    }

    fn shutdown(&mut self, signal: &str) {
        // Only our own file: a newer server may have replaced it.
        if read_discovery(&self.db).is_some_and(|d| d == self.discovery) {
            let _ = fs::remove_file(discovery_path(&self.db));
        }
        // Each line on the pipe is a signal for the wrapper to send. SIGTERM
        // lets Relate checkpoint and let go of the store; SIGKILL follows
        // when it takes more than two seconds.
        for signal in [signal, "KILL"] {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            if let Some(stdin) = self.child.stdin.as_mut() {
                let _ = writeln!(stdin, "{signal}").and_then(|()| stdin.flush());
            }
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                if let Ok(Some(_)) = self.child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown("TERM");
    }
}

/// Serve `db` for a long-running process, unless a server already answers
/// for it (another window, `monk watch`). `None` also when it cannot start,
/// say because a one-shot command holds the store: callers then use the
/// process, as before.
pub fn serve_unless_served(bin: &Path, db: &Path) -> Option<Server> {
    if discover(db).is_some_and(|d| d.query("RETURN 1 AS ok", &Params::new()).is_ok()) {
        return None;
    }
    match Server::start(&crate::program(bin), db) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("monk: graph writes go through one-shot `relate` processes ({e})");
            None
        }
    }
}

/// A server for `db` that lives as long as this process (`MONK_RELATE_SERVE`).
pub(crate) fn serve_for_process(bin: &Path, db: &Path) -> Option<Discovery> {
    static SERVERS: LazyLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Server>>> =
        LazyLock::new(Default::default);
    let mut servers = SERVERS.lock().ok()?;
    // A store deleted under its server (a test rebuilding it) gets a new
    // one. The old server is killed: on SIGTERM it would checkpoint into
    // the path the new store is about to take.
    if !db.exists()
        && let Some(mut old) = servers.remove(db)
    {
        old.shutdown("KILL");
    }
    if let Some(s) = servers.get(db) {
        return Some(s.discovery.clone());
    }
    match Server::start(bin, db) {
        Ok(s) => {
            let d = s.discovery.clone();
            servers.insert(db.to_path_buf(), s);
            Some(d)
        }
        Err(e) => {
            eprintln!("MONK_RELATE_SERVE: cannot serve {}: {e}", db.display());
            None
        }
    }
}

/// Start `relate serve`. On Unix it runs under a small `sh` that also reads
/// our stdin pipe: when this process exits, however it exits, the pipe
/// closes and the shell stops the server, so no server outlives its owner.
fn spawn(bin: &Path, db: &Path, port: u16, password: &str) -> Result<Child, GraphError> {
    let not_found = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::NotFound {
            GraphError::NotInstalled(bin.to_path_buf())
        } else {
            GraphError::Io(e)
        }
    };
    let args = [
        "serve".as_ref(),
        "--database".as_ref(),
        db.as_os_str(),
        "--http".as_ref(),
        port.to_string().as_ref(),
    ]
    .map(|a: &std::ffi::OsStr| a.to_os_string());
    let mut cmd = if cfg!(unix) {
        // Fail early, as `Command` would, when the binary is missing.
        Command::new(bin)
            .arg("--version")
            .output()
            .map_err(not_found)?;
        let mut c = Command::new("sh");
        c.arg("-c")
            .arg(
                // A background job's stdin is /dev/null unless redirected:
                // hand the watcher our pipe as fd 3.
                r#"bin=$1; shift
exec 3<&0
"$bin" "$@" </dev/null 3<&- & p=$!
(while read -r s; do kill -"$s" "$p"; done <&3; kill -TERM "$p") >/dev/null 2>&1 &
exec 3<&-
wait "$p""#,
            )
            .arg("monk-relate-serve")
            .arg(bin)
            .args(&args);
        c
    } else {
        let mut c = Command::new(bin);
        c.args(&args);
        c
    };
    monk_core::process::no_console(&mut cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // Not `--auth`: arguments are visible to every user, the
        // environment only to its owner.
        .env("RELATE_AUTH", format!("monk:{password}"))
        .spawn()
        .map_err(not_found)
}

/// Wait until the server answers, or say why it exited.
fn wait_ready(child: &mut Child, d: &Discovery) -> Result<(), GraphError> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait()? {
            // The watcher only lets go of stderr once our stdin closes.
            drop(child.stdin.take());
            let mut err = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut e, &mut err);
            }
            let locked = err.contains("storage locked") || status.code() == Some(5);
            return Err(if locked {
                GraphError::Query {
                    code: "conflict".into(),
                    message: format!("another process holds the store: {}", err.trim()),
                    retryable: false,
                }
            } else {
                GraphError::Failed {
                    status: status.code(),
                    stderr: err.trim().to_owned(),
                }
            });
        }
        if d.query("RETURN 1 AS ok", &Params::new()).is_ok() {
            return Ok(());
        }
        if Instant::now() > until {
            return Err(GraphError::Failed {
                status: None,
                stderr: "relate serve did not answer within 10 s".into(),
            });
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Write `value` so only the user can read it (the password is in it).
fn write_private(path: &Path, value: &Value) -> Result<(), GraphError> {
    let tmp = path.with_extension("json.tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp)?;
    f.write_all(&serde_json::to_vec(value)?)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_sits_beside_the_store() {
        assert_eq!(
            discovery_path(Path::new("/v/.monk/graph")),
            Path::new("/v/.monk/graph.serve.json")
        );
    }

    #[test]
    fn statements_get_the_params_they_name() {
        assert!(names_param("MATCH (n {id: $id}) RETURN n", "id"));
        assert!(!names_param("MATCH (n {id: $ids}) RETURN n", "id"));
        assert!(names_param("UNWIND $ids AS id", "ids"));
        let mut p = Params::new();
        p.insert("a".into(), json!(1));
        p.insert("big".into(), json!([1, 2, 3]));
        assert_eq!(
            Discovery::body("RETURN $a", &p)["parameters"],
            json!({"a": 1})
        );
    }

    #[test]
    fn http_rows_and_errors() {
        let v = json!({"data": {"fields": ["a", "b"], "values": [[1, "x"], [2, null]]}});
        let r = rows(&v);
        assert_eq!(r.len(), 2);
        assert_eq!(r[1]["a"], 2);
        assert_eq!(r[1]["b"], Value::Null);
        let e = graph_error(400, &json!({"code": "42N06", "message": "syntax error"}));
        assert!(matches!(&e, GraphError::Query { code, .. } if code == "validation_error"));
        assert!(graph_error(429, &json!({"code": "x"})).is_retryable());
        assert!(!graph_error(400, &json!({"code": "22G03"})).is_retryable());
    }
}
