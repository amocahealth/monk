//! SGLang as the agent's model server (docs/adr/0022): Monk starts
//! `python -m sglang.launch_server` from the user's own install, on this
//! machine, watches it load, and stops it, with every process it started.
//! The agent then talks to it like any local server, through SGLang's
//! Anthropic-compatible `/v1/messages`.
//!
//! The server runs under a small `sh` that puts it in a session of its own
//! (`setsid`) and reads a pipe from Monk: a line on it is a signal for the
//! whole process group, and when Monk exits, however it exits, the pipe
//! closes and the group is stopped. Nothing outlives the app.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use monk_core::Config;
use monk_core::net::{url_host, url_port};

/// Log lines kept for the settings page.
pub const LOG_LINES: usize = 300;

/// Why SGLang cannot run here, if it cannot: it is built for Linux with an
/// NVIDIA or AMD GPU.
pub fn unsupported() -> Option<&'static str> {
    (!cfg!(target_os = "linux")).then_some(
        "SGLang runs on Linux with an NVIDIA or AMD GPU. On this system, use LM Studio or Ollama (Local server).",
    )
}

/// The `--tool-call-parser` for a model, from its name. Without one,
/// SGLang returns tool calls as text and the agent cannot use its tools.
pub fn guess_tool_parser(model: &str) -> Option<&'static str> {
    let m = model.trim_end_matches('/').to_ascii_lowercase();
    let name = m.rsplit('/').next().unwrap_or(&m);
    // Most specific first.
    const BY_NAME: &[(&str, &str)] = &[
        ("qwen3-coder", "qwen3_coder"),
        ("qwen", "qwen"),
        ("gpt-oss", "gpt-oss"),
        ("deepseek-v3.2-exp", "deepseekv31"),
        ("deepseek-v3.2", "deepseekv32"),
        ("deepseek-v3.1", "deepseekv31"),
        ("deepseek-v3", "deepseekv3"),
        ("kimi-k2", "kimi_k2"),
        ("glm", "glm"),
        ("llama-4", "pythonic"),
        ("llama-3", "llama3"),
        ("llama3", "llama3"),
        ("mistral", "mistral"),
        ("granite", "granite_toolcall_parser"),
        ("minicpm5", "minicpm5"),
        ("step3", "step3"),
        ("apertus", "apertus2509"),
        ("ernie", "ernie55"),
    ];
    BY_NAME
        .iter()
        .find(|(part, _)| name.contains(part))
        .map(|(_, parser)| *parser)
}

/// How to start the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    /// The Python to run, from `[sglang] python`.
    pub python: PathBuf,
    /// After the program: `-m sglang.launch_server --model-path ...`.
    pub args: Vec<String>,
    /// The base URL the agent will use.
    pub url: String,
    /// Something the user should know (no tool-call parser).
    pub warning: Option<String>,
}

/// The launch `cfg` asks for: `[agent] provider = "sglang"`, its model
/// and address, and `[sglang]`.
pub fn launch(cfg: &Config) -> Result<Launch, String> {
    let agent = &cfg.agent;
    if !agent.is_sglang() {
        return Err("the agent's model server is not SGLang ([agent] provider)".into());
    }
    let url = agent.endpoint(None)?;
    let model = agent.model.trim();
    if model.is_empty() {
        return Err(
            "Choose a model: a Hugging Face repository such as Qwen/Qwen3-8B, or a folder.".into(),
        );
    }
    if model.starts_with("claude-") {
        return Err(format!(
            "{model} is a Claude model. SGLang loads open models, such as Qwen/Qwen3-8B."
        ));
    }
    let host = match url_host(&url) {
        Some("localhost") | None => "127.0.0.1",
        Some(h) => h,
    };
    let port = url_port(&url).ok_or_else(|| format!("{url} has no port"))?;
    let g = &cfg.sglang;
    let mut args: Vec<String> = [
        "-m",
        "sglang.launch_server",
        "--model-path",
        model,
        "--host",
        host,
        "--port",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(port.to_string());
    let set = g.tool_call_parser.trim();
    let mut warning = None;
    match (!set.is_empty())
        .then_some(set)
        .or(guess_tool_parser(model))
    {
        Some(p) => args.extend(["--tool-call-parser".into(), p.to_owned()]),
        None => {
            warning = Some(format!(
                "No tool-call parser is known for {model}: the agent's tool calls would come back as text. Set one ([sglang] tool_call_parser)."
            ))
        }
    }
    let reasoning = g.reasoning_parser.trim();
    if !reasoning.is_empty() {
        args.extend(["--reasoning-parser".into(), reasoning.to_owned()]);
    }
    if g.mem_fraction > 0.0 {
        args.extend(["--mem-fraction-static".into(), g.mem_fraction.to_string()]);
    }
    if g.context_length > 0 {
        args.extend(["--context-length".into(), g.context_length.to_string()]);
    }
    if g.tp_size > 1 {
        args.extend(["--tp-size".into(), g.tp_size.to_string()]);
    }
    args.extend(g.extra_args.iter().cloned());
    Ok(Launch {
        python: g.python.clone(),
        args,
        url,
        warning,
    })
}

/// What `Check install` found.
#[derive(Debug, Clone, PartialEq)]
pub struct Install {
    /// SGLang's version, or why it cannot be imported.
    pub sglang: Result<String, String>,
    /// The GPUs found, or that none was.
    pub gpu: Result<String, String>,
}

/// Whether `python` can import SGLang, and which GPUs `nvidia-smi` or
/// `rocm-smi` see. Importing SGLang loads PyTorch: this takes seconds.
pub fn check_install(python: &Path) -> Install {
    Install {
        sglang: sglang_version(python),
        gpu: gpus(),
    }
}

fn sglang_version(python: &Path) -> Result<String, String> {
    let shown = python.display();
    let out = monk_core::process::no_console(&mut Command::new(python))
        .args(["-c", "import sglang; print(sglang.__version__)"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("{shown} was not found. Install SGLang (`uv pip install sglang`) and set the Python that has it.")
            } else {
                format!("{shown}: {e}")
            }
        })?;
    if out.status.success() {
        let v = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        return Ok(if v.is_empty() { "installed".into() } else { v });
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let last = err
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    Err(format!(
        "SGLang cannot be imported with {shown} ({}). Install it there: `{shown} -m pip install sglang`, or set the Python of the environment that has it.",
        last.trim()
    ))
}

fn gpus() -> Result<String, String> {
    let run = |prog: &str, args: &[&str]| {
        monk_core::process::no_console(&mut Command::new(prog))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    if let Some(names) = run(
        "nvidia-smi",
        &["--query-gpu=name,memory.total", "--format=csv,noheader"],
    ) {
        return Ok(names.lines().collect::<Vec<_>>().join("; "));
    }
    if let Some(out) = run("rocm-smi", &["--showproductname"]) {
        let cards: Vec<&str> = out
            .lines()
            .filter(|l| l.contains("Card series") || l.contains("Card Series"))
            .map(|l| l.rsplit(':').next().unwrap_or(l).trim())
            .collect();
        return Ok(if cards.is_empty() {
            "an AMD GPU (rocm-smi)".into()
        } else {
            cards.join("; ")
        });
    }
    Err(
        "No NVIDIA or AMD GPU found (neither nvidia-smi nor rocm-smi answered). SGLang needs one."
            .into(),
    )
}

/// Where the server is.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Started; loading the model (downloading it first, the first time).
    Loading {
        /// When it was started.
        since: Instant,
    },
    /// `/v1/models` answers.
    Ready {
        /// When it first answered.
        since: Instant,
    },
    /// It stopped; why, from its last log lines.
    Exited(String),
}

/// A running SGLang server. Dropping it stops it.
pub struct Server {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    url: String,
    state: Arc<Mutex<State>>,
    log: Arc<Mutex<VecDeque<String>>>,
    stopping: Arc<AtomicBool>,
}

impl Server {
    /// Start `launch`, unless something already answers at its address.
    /// Returns at once; [`Server::state`] follows the loading.
    pub fn start(launch: &Launch) -> Result<Server, String> {
        if let Some(why) = unsupported() {
            return Err(why.into());
        }
        if answers(&launch.url) {
            return Err(format!(
                "A server already answers at {}: the agent can use it as it is. To start SGLang here, stop that one first, or give [agent] base_url another port.",
                launch.url
            ));
        }
        Server::spawn(&launch.python, &launch.args, &launch.url)
    }

    fn spawn(program: &Path, args: &[String], url: &str) -> Result<Server, String> {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(
                // The server leads its own process group (`setsid`); a
                // background job's stdin is /dev/null, so the watcher
                // gets our pipe as fd 3. Each line is a signal for the
                // group; the pipe closing stops it. Leftovers in the
                // group die with it when the server exits.
                r#"prog=$1; shift
exec 3<&0
setsid "$prog" "$@" </dev/null 3<&- & p=$!
(while read -r s; do kill -"$s" -"$p"; done <&3; kill -TERM -"$p") >/dev/null 2>&1 &
exec 3<&-
wait "$p"; code=$?
kill -KILL -"$p" 2>/dev/null
exit $code"#,
            )
            .arg("monk-sglang")
            .arg(program)
            .args(args)
            .env("PYTHONUNBUFFERED", "1");
        let mut child = monk_core::process::no_console(&mut cmd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
        let log = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(out) = child.stdout.take() {
            keep_lines(out, log.clone());
        }
        if let Some(err) = child.stderr.take() {
            keep_lines(err, log.clone());
        }
        let stdin = child.stdin.take();
        let server = Server {
            child: Arc::new(Mutex::new(child)),
            stdin,
            url: url.to_owned(),
            state: Arc::new(Mutex::new(State::Loading {
                since: Instant::now(),
            })),
            log,
            stopping: Arc::default(),
        };
        server.watch();
        Ok(server)
    }

    /// Follow the server once a second: loaded when `/v1/models` answers,
    /// over when the process ends.
    fn watch(&self) {
        let (child, state, log, stopping, url) = (
            self.child.clone(),
            self.state.clone(),
            self.log.clone(),
            self.stopping.clone(),
            self.url.clone(),
        );
        thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                let exited = child
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .try_wait()
                    .ok()
                    .flatten();
                if let Some(status) = exited {
                    // Let the readers take the last lines.
                    thread::sleep(Duration::from_millis(200));
                    *state.lock().unwrap_or_else(|e| e.into_inner()) =
                        State::Exited(why_exited(status.code(), &lines(&log)));
                    return;
                }
                let loading = matches!(
                    *state.lock().unwrap_or_else(|e| e.into_inner()),
                    State::Loading { .. }
                );
                if loading && answers(&url) {
                    *state.lock().unwrap_or_else(|e| e.into_inner()) = State::Ready {
                        since: Instant::now(),
                    };
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    }

    /// The base URL the agent uses.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where the server is now.
    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The last [`LOG_LINES`] lines it wrote.
    pub fn logs(&self) -> Vec<String> {
        lines(&self.log)
    }

    /// Stop it: SIGTERM to its process group, SIGKILL if it is still there
    /// after `grace`.
    pub fn stop(mut self, grace: Duration) {
        self.shutdown(grace);
    }

    fn shutdown(&mut self, grace: Duration) {
        self.stopping.store(true, Ordering::Relaxed);
        for (signal, wait) in [("TERM", grace), ("KILL", Duration::from_secs(3))] {
            if self.exited() {
                break;
            }
            if let Some(stdin) = self.stdin.as_mut() {
                let _ = writeln!(stdin, "{signal}").and_then(|()| stdin.flush());
            }
            let until = Instant::now() + wait;
            while Instant::now() < until && !self.exited() {
                thread::sleep(Duration::from_millis(50));
            }
        }
        // Closing the pipe stops the group too, whatever happened above.
        drop(self.stdin.take());
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
        }
        let _ = child.wait();
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Exited("stopped".into());
    }

    fn exited(&self) -> bool {
        matches!(
            self.child
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .try_wait(),
            Ok(Some(_))
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if !matches!(self.state(), State::Exited(ref w) if w == "stopped") {
            self.shutdown(Duration::from_secs(10));
        }
    }
}

fn keep_lines(from: impl Read + Send + 'static, log: Arc<Mutex<VecDeque<String>>>) {
    thread::spawn(move || {
        for line in BufReader::new(from).lines() {
            let Ok(line) = line else { break };
            let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() == LOG_LINES {
                log.pop_front();
            }
            log.push_back(line);
        }
    });
}

fn lines(log: &Mutex<VecDeque<String>>) -> Vec<String> {
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// Why the server ended, in a sentence: the last error it wrote.
fn why_exited(code: Option<i32>, log: &[String]) -> String {
    let last = log
        .iter()
        .rev()
        .map(|l| l.trim())
        .find(|l| {
            !l.is_empty()
                && (l.contains("Error") || l.contains("error") || l.starts_with("No module"))
        })
        .or_else(|| log.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()));
    let code = code.map_or_else(|| "a signal".to_owned(), |c| format!("code {c}"));
    match last {
        Some(l) => format!("SGLang stopped ({code}): {l}"),
        None => format!("SGLang stopped ({code})."),
    }
}

/// What the settings page shows about the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// The base URL.
    pub url: String,
    /// Where the server is.
    pub state: State,
    /// Its last log lines.
    pub logs: Vec<String>,
}

impl crate::App {
    /// Start SGLang as `cfg` asks (unsaved edits included), unless this
    /// window's server still runs. Returns a warning to show, if any.
    pub fn sglang_start(&self, cfg: &Config) -> Result<Option<String>, String> {
        let mut slot = self.sglang.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = slot.as_ref()
            && !matches!(s.state(), State::Exited(_))
        {
            return Err(format!("SGLang already runs at {}.", s.url()));
        }
        let l = launch(cfg)?;
        let server = Server::start(&l)?;
        // The one before, if it ended on its own, goes now.
        *slot = Some(server);
        Ok(l.warning)
    }

    /// Stop this window's SGLang, waiting up to ten seconds for it to
    /// finish before it is killed. Call it off the UI thread.
    pub fn sglang_stop(&self) {
        let server = self.sglang.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(s) = server {
            s.stop(Duration::from_secs(10));
        }
    }

    /// This window's SGLang: where, how it is, its last log lines.
    pub fn sglang_status(&self) -> Option<Status> {
        let slot = self.sglang.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref().map(|s| Status {
            url: s.url().to_owned(),
            state: s.state(),
            logs: s.logs(),
        })
    }
}

/// Whether an HTTP server at `url` answers `GET /v1/models` with 200.
pub fn answers(url: &str) -> bool {
    let (Some(host), Some(port)) = (url_host(url), url_port(url)) else {
        return false;
    };
    let Some(addr) = (host, port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
    else {
        return false;
    };
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    let req =
        format!("GET /v1/models HTTP/1.0\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut first = String::new();
    BufReader::new(s).read_line(&mut first).is_ok()
        && first.split_whitespace().nth(1) == Some("200")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn cfg(model: &str) -> Config {
        let mut c = Config::default();
        c.agent.provider = "sglang".into();
        c.agent.model = model.into();
        c
    }

    #[test]
    fn parsers_from_model_names() {
        for (model, parser) in [
            ("Qwen/Qwen3-8B", Some("qwen")),
            ("Qwen/Qwen3-Coder-30B-A3B-Instruct", Some("qwen3_coder")),
            ("meta-llama/Llama-3.1-8B-Instruct", Some("llama3")),
            (
                "meta-llama/Llama-4-Scout-17B-16E-Instruct",
                Some("pythonic"),
            ),
            ("mistralai/Mistral-7B-Instruct-v0.3", Some("mistral")),
            ("deepseek-ai/DeepSeek-V3-0324", Some("deepseekv3")),
            ("deepseek-ai/DeepSeek-V3.1", Some("deepseekv31")),
            ("deepseek-ai/DeepSeek-V3.2-Exp", Some("deepseekv31")),
            ("deepseek-ai/DeepSeek-V3.2", Some("deepseekv32")),
            ("openai/gpt-oss-20b", Some("gpt-oss")),
            ("moonshotai/Kimi-K2-Instruct", Some("kimi_k2")),
            ("zai-org/GLM-4.6", Some("glm")),
            ("/models/qwen2.5-7b-instruct/", Some("qwen")),
            ("google/gemma-3-12b-it", None),
        ] {
            assert_eq!(guess_tool_parser(model), parser, "{model}");
        }
    }

    #[test]
    fn launch_arguments() {
        let mut c = cfg("Qwen/Qwen3-8B");
        let l = launch(&c).unwrap();
        assert_eq!(l.python, PathBuf::from("python3"));
        assert_eq!(l.url, "http://127.0.0.1:30000");
        assert_eq!(
            l.args.join(" "),
            "-m sglang.launch_server --model-path Qwen/Qwen3-8B --host 127.0.0.1 --port 30000 --tool-call-parser qwen"
        );
        assert!(l.warning.is_none());

        c.agent.base_url = "http://localhost:31000".into();
        c.sglang.tool_call_parser = "qwen3_coder".into();
        c.sglang.reasoning_parser = "qwen3".into();
        c.sglang.mem_fraction = 0.8;
        c.sglang.context_length = 32768;
        c.sglang.tp_size = 2;
        c.sglang.extra_args = vec!["--disable-cuda-graph".into()];
        let l = launch(&c).unwrap();
        assert_eq!(
            l.args[2..].join(" "),
            "--model-path Qwen/Qwen3-8B --host 127.0.0.1 --port 31000 --tool-call-parser qwen3_coder --reasoning-parser qwen3 --mem-fraction-static 0.8 --context-length 32768 --tp-size 2 --disable-cuda-graph"
        );

        let l = launch(&cfg("google/gemma-3-12b-it")).unwrap();
        assert!(!l.args.contains(&"--tool-call-parser".to_owned()));
        assert!(l.warning.unwrap().contains("tool_call_parser"));

        assert!(launch(&cfg("")).unwrap_err().contains("Choose a model"));
        assert!(
            launch(&cfg("claude-opus-5-5"))
                .unwrap_err()
                .contains("Claude model")
        );
        assert!(launch(&Config::default()).is_err(), "not the provider");
    }

    #[test]
    fn a_missing_python_is_explained() {
        let i = sglang_version(Path::new("/nonexistent/python3"));
        assert!(i.unwrap_err().contains("uv pip install sglang"));
    }

    /// A listener to answer requests on, one by one, with [`reply`].
    fn http() -> (String, TcpListener) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        (url, l)
    }

    fn reply(l: &TcpListener, status: u16) {
        let (mut s, _) = l.accept().unwrap();
        let mut buf = [0u8; 512];
        let _ = s.read(&mut buf);
        let _ = write!(
            s,
            "HTTP/1.1 {status} X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
        );
    }

    #[test]
    fn answers_only_with_200() {
        let (url, l) = http();
        let t = thread::spawn(move || {
            reply(&l, 200);
            reply(&l, 503);
        });
        assert!(answers(&url));
        assert!(!answers(&url));
        t.join().unwrap();
        // Nothing listens.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(!answers(&format!("http://127.0.0.1:{port}")));
    }

    /// The pids of `sleep` processes holding `marker` seconds.
    #[cfg(target_os = "linux")]
    fn sleepers(marker: &str) -> usize {
        let out = Command::new("pgrep")
            .args(["-x", "sleep", "-a"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.ends_with(&format!(" {marker}")))
            .count()
    }

    /// A stand-in server: logs a line, forks a worker (as SGLang does),
    /// and runs until stopped.
    #[cfg(target_os = "linux")]
    fn fake(dir: &Path, marker: &str, exit_at_once: bool) -> PathBuf {
        let p = dir.join("fake-python");
        let body = if exit_at_once {
            "echo 'Loading weights'\necho 'RuntimeError: CUDA out of memory' >&2\nexit 3\n"
                .to_owned()
        } else {
            format!("echo \"args: $*\"\nsleep {marker} &\nsleep {marker}\n")
        };
        std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        let mut perm = std::fs::metadata(&p).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
        std::fs::set_permissions(&p, perm).unwrap();
        p
    }

    #[cfg(target_os = "linux")]
    fn wait_for(what: impl Fn() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if what() {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stopping_ends_the_server_and_its_workers() {
        let dir = tempfile::tempdir().unwrap();
        let marker = "3141";
        let prog = fake(dir.path(), marker, false);
        let s = Server::spawn(
            &prog,
            &["-m".into(), "sglang.launch_server".into()],
            "http://127.0.0.1:9",
        )
        .unwrap();
        assert!(wait_for(|| sleepers(marker) == 2), "server and worker run");
        assert!(matches!(s.state(), State::Loading { .. }));
        assert!(wait_for(|| s
            .logs()
            .iter()
            .any(|l| l == "args: -m sglang.launch_server")));
        s.stop(Duration::from_secs(5));
        assert!(wait_for(|| sleepers(marker) == 0), "nothing is left");

        // Dropped without a stop, the same.
        let s = Server::spawn(&prog, &[], "http://127.0.0.1:9").unwrap();
        assert!(wait_for(|| sleepers(marker) == 2));
        drop(s);
        assert!(wait_for(|| sleepers(marker) == 0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_server_that_fails_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let prog = fake(dir.path(), "0", true);
        let s = Server::spawn(&prog, &[], "http://127.0.0.1:9").unwrap();
        assert!(wait_for(|| matches!(s.state(), State::Exited(_))));
        let State::Exited(why) = s.state() else {
            unreachable!()
        };
        assert!(
            why.contains("code 3") && why.contains("CUDA out of memory"),
            "{why}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn it_is_ready_when_the_models_answer_and_refuses_a_taken_port() {
        let dir = tempfile::tempdir().unwrap();
        let marker = "2718";
        let prog = fake(dir.path(), marker, false);
        let (url, l) = http();
        let s = Server::spawn(&prog, &[], &url).unwrap();
        let t = thread::spawn(move || {
            // The watcher's probe, then `start`'s.
            reply(&l, 200);
            reply(&l, 200);
        });
        assert!(wait_for(|| matches!(s.state(), State::Ready { .. })));
        let launch = Launch {
            python: prog.clone(),
            args: vec![],
            url: url.clone(),
            warning: None,
        };
        let e = Server::start(&launch).err().unwrap();
        assert!(e.contains("already answers"), "{e}");
        t.join().unwrap();
        s.stop(Duration::from_secs(5));
        assert!(wait_for(|| sleepers(marker) == 0));
    }
}
