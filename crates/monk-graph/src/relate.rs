//! A thin client over the `relate` CLI.
//!
//! Relate ships no Rust crate yet, so Monk drives the single binary: one
//! process per call, parameters passed as JSON files (`--fetch-params`), rows
//! read back as JSON Lines. Every value crosses as a typed parameter, never
//! interpolated into Cypher. When a long-lived `relate serve` holds the store
//! (the app, `monk watch`), writable handles talk to it over HTTP instead
//! (`serve.rs`, docs/adr/0014); the API is the same either way.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Map, Value};

use crate::GraphError;
use crate::serve::{Discovery, HttpError};

/// One result row: column name to value.
pub type Row = Map<String, Value>;
/// Named query parameters.
pub type Params = Map<String, Value>;

/// A handle on a Relate store: runs statements with the `relate` program,
/// or through a running `relate serve` when one holds the store.
#[derive(Debug, Clone)]
pub struct Relate {
    bin: PathBuf,
    db: PathBuf,
    timeout: Option<String>,
    read_only: bool,
}

impl Relate {
    /// `bin` is `[graph] relate_bin`; a bare name not on `PATH` runs the
    /// copy a Monk package bundles ([`crate::program`]).
    pub fn new(bin: impl Into<PathBuf>, db: impl Into<PathBuf>) -> Self {
        Relate {
            bin: crate::program(&bin.into()),
            db: db.into(),
            timeout: None,
            read_only: false,
        }
    }

    /// Open the store read-only (a snapshot taken at open). Writes fail with
    /// a `validation_error`, and the store can be read while another process
    /// writes it. Use this for anything an agent or a user types.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Bound every statement, e.g. `"30s"`. Exceeding it fails with
    /// [`GraphError::Query`] (`code: "timeout"`).
    pub fn with_timeout(mut self, timeout: impl Into<String>) -> Self {
        self.timeout = Some(timeout.into());
        self
    }

    /// The store's folder.
    pub fn db_path(&self) -> &Path {
        &self.db
    }

    /// The `relate` program this handle runs.
    pub fn bin(&self) -> &Path {
        &self.bin
    }

    /// `relate --version`, e.g. `Relate v1.5.0`.
    pub fn version(&self) -> Result<String, GraphError> {
        let out = monk_core::process::no_console(&mut Command::new(&self.bin))
            .arg("--version")
            .output()
            .map_err(|e| self.spawn_error(e))?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned())
    }

    /// Run one statement and return its rows.
    pub fn query(&self, cypher: &str, params: &Params) -> Result<Vec<Row>, GraphError> {
        if let Some(d) = self.served() {
            match d.query(cypher, params) {
                Ok(rows) => return Ok(rows),
                Err(HttpError::Graph(e)) => return Err(e),
                Err(HttpError::Unreachable) => {} // a stale file: run it here
            }
        }
        self.run(Some(cypher), None, params)
    }

    /// Run statements in one transaction: all of them commit, or none.
    pub fn transaction(&self, statements: &[&str], params: &Params) -> Result<(), GraphError> {
        if let Some(d) = self.served() {
            match d.transaction(statements, params) {
                Ok(()) => return Ok(()),
                Err(HttpError::Graph(e)) => return Err(e),
                Err(HttpError::Unreachable) => {}
            }
        }
        let mut script = String::from(".begin\n");
        for s in statements {
            // The script reader takes one statement per `;`; keep each on
            // one line so no statement is ever split. This also collapses
            // runs of spaces inside string literals: pass values as params.
            script.push_str(&s.split_whitespace().collect::<Vec<_>>().join(" "));
            script.push_str(";\n");
        }
        script.push_str(".commit\n");
        self.run(None, Some(&script), params).map(drop)
    }

    /// Run statements in one transaction and roll it back, whatever they
    /// did: each statement's rows, in order. Nothing is ever committed, so
    /// a write can be tried to see what it would change (the VFS
    /// write-back, docs/vfs.md). Statements are collapsed to one line each,
    /// as in [`Relate::transaction`]; one that holds a `;` or starts with
    /// `.` is refused, since the script reader would split it or read it as
    /// a command.
    pub fn dry_run(
        &self,
        statements: &[&str],
        params: &Params,
    ) -> Result<Vec<Vec<Row>>, GraphError> {
        for s in statements {
            let t = s.trim();
            if t.trim_end_matches(';').contains(';') || t.starts_with('.') {
                return Err(GraphError::Query {
                    code: "validation_error".into(),
                    message: "one statement only: no `;` inside it (pass text as $params), and no `.` commands".into(),
                    retryable: false,
                });
            }
        }
        if let Some(d) = self.served() {
            match d.dry_run(statements, params) {
                Ok(rows) => return Ok(rows),
                Err(HttpError::Graph(e)) => return Err(e),
                Err(HttpError::Unreachable) => {}
            }
        }
        let mut script = String::from(".begin\n");
        for s in statements {
            let one = s.trim().trim_end_matches(';');
            script.push_str(&one.split_whitespace().collect::<Vec<_>>().join(" "));
            script.push_str(";\n");
        }
        // No `.commit`: Relate rolls the open transaction back on exit.
        let out = self.output(None, Some(&script), params, "envelope")?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut results = Vec::new();
        for line in stdout.lines().filter(|l| l.starts_with('{')) {
            let mut v: Map<String, Value> = serde_json::from_str(line)?;
            if let Some(err) = v.remove("error") {
                return Err(GraphError::from_envelope(err));
            }
            let rows = match v.remove("rows") {
                Some(Value::Array(rows)) => rows
                    .into_iter()
                    .filter_map(|r| match r {
                        Value::Object(m) => Some(m),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            results.push(rows);
        }
        if results.len() != statements.len() {
            return Err(GraphError::Failed {
                status: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            });
        }
        Ok(results)
    }

    /// Run authored statements in one transaction through the `relate`
    /// program, exactly as written: unlike [`Relate::transaction`] it keeps
    /// line breaks and spaces, so string literals in a pack's Cypher files
    /// stay intact. Each statement is one entry, without its `;`. Never
    /// sent to a server: use it only on a store no server holds, such as a
    /// pack being built (`pack.rs`).
    pub fn script(&self, statements: &[String], params: &Params) -> Result<(), GraphError> {
        let mut script = String::from(".begin\n");
        for s in statements {
            script.push_str(s.trim());
            script.push_str(";\n");
        }
        script.push_str(".commit\n");
        self.run(None, Some(&script), params).map(drop)
    }

    /// The server holding this store, when one runs (docs/adr/0014). A
    /// read-only handle never uses it: Relate enforces read-only access
    /// only in its own process.
    fn served(&self) -> Option<Discovery> {
        if self.read_only {
            return None;
        }
        crate::serve::discover(&self.db).or_else(|| {
            // Development switch: run every writable handle through a
            // server, e.g. `MONK_RELATE_SERVE=1 cargo test -p monk-graph`.
            std::env::var_os("MONK_RELATE_SERVE")
                .filter(|v| !v.is_empty() && v != "0")
                .and_then(|_| crate::serve::serve_for_process(&self.bin, &self.db))
        })
    }

    fn run(
        &self,
        cypher: Option<&str>,
        stdin: Option<&str>,
        params: &Params,
    ) -> Result<Vec<Row>, GraphError> {
        let out = self.output(cypher, stdin, params, "jsonl")?;
        let stdout = String::from_utf8_lossy(&out.stdout);

        let mut rows = Vec::new();
        for line in stdout.lines().filter(|l| l.starts_with('{')) {
            let mut row: Row = serde_json::from_str(line)?;
            if row.len() == 1
                && let Some(err) = row.remove("error")
            {
                return Err(GraphError::from_envelope(err));
            }
            rows.push(row);
        }
        if !out.status.success() {
            return Err(GraphError::Failed {
                status: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            });
        }
        Ok(rows)
    }

    /// Run `relate query` and wait for it: a statement, or a script on
    /// stdin, printed in `mode`.
    fn output(
        &self,
        cypher: Option<&str>,
        stdin: Option<&str>,
        params: &Params,
        mode: &str,
    ) -> Result<std::process::Output, GraphError> {
        let param_dir = tempfile::tempdir()?;
        let mut cmd = Command::new(&self.bin);
        monk_core::process::no_console(&mut cmd);
        cmd.arg("query");
        if let Some(c) = cypher {
            cmd.arg(c);
        }
        cmd.arg("--database").arg(&self.db).args([
            "--mode",
            mode,
            "--no-agent-mode",
            "--max-rows",
            "0",
        ]);
        if let Some(t) = &self.timeout {
            cmd.args(["--timeout", t]);
        }
        if self.read_only {
            cmd.arg("--read-only");
        }
        for (name, value) in params {
            let file = param_dir.path().join(format!("{name}.json"));
            std::fs::write(&file, serde_json::to_vec(value)?)?;
            cmd.arg("--fetch-params")
                .arg(format!("{name}={}", file.display()));
        }
        cmd.stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| self.spawn_error(e))?;
        if let Some(script) = stdin {
            child
                .stdin
                .take()
                .expect("stdin is piped")
                .write_all(script.as_bytes())?;
        }
        // The param files must outlive the process.
        let out = child.wait_with_output()?;
        drop(param_dir);
        Ok(out)
    }

    fn spawn_error(&self, e: std::io::Error) -> GraphError {
        if e.kind() == std::io::ErrorKind::NotFound {
            GraphError::NotInstalled(self.bin.clone())
        } else {
            GraphError::Io(e)
        }
    }
}

/// Copy the store `src` (a directory or a `.rl` bundle) into `dest`, which
/// must not exist yet: `relate clone`. The suffix `.rl` makes `dest` a
/// single-file bundle. The source is only read.
pub fn clone_store(bin: &Path, src: &Path, dest: &Path) -> Result<(), GraphError> {
    let program = crate::program(bin);
    let out = monk_core::process::no_console(&mut Command::new(&program))
        .arg("clone")
        .arg(src)
        .arg(dest)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                GraphError::NotInstalled(program.clone())
            } else {
                GraphError::Io(e)
            }
        })?;
    if !out.status.success() {
        return Err(GraphError::Failed {
            status: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        });
    }
    Ok(())
}

/// Build a [`Params`] map: `params! { "id" => id, "rows" => rows }`.
#[macro_export]
macro_rules! params {
    () => { $crate::Params::new() };
    ($($k:expr => $v:expr),+ $(,)?) => {{
        let mut p = $crate::Params::new();
        $( p.insert($k.to_string(), ::serde_json::json!($v)); )+
        p
    }};
}
