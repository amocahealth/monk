//! `POST /v1/messages`, streamed, with retries; `GET /v1/models` for the
//! model picker. The same requests go to the Claude API or to a local
//! server with an Anthropic-compatible API (docs/adr/0021).

use std::io::BufReader;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use monk_core::AgentConfig;

use crate::credentials::Source;
use crate::sse::{self, Events, Message};
use crate::{AgentError, Credentials};

/// The `anthropic-version` header sent with every request.
pub const API_VERSION: &str = "2026-10-21";
/// The Claude API.
pub const DEFAULT_BASE_URL: &str = monk_core::config::ANTHROPIC_API;

/// A model the server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    /// The id to put in a request's `model`.
    pub id: String,
    /// `Claude Opus 5.5`; local servers often have none.
    pub display_name: Option<String>,
}

/// A client for `cfg`'s provider: its base URL (see
/// [`AgentConfig::endpoint`]) and its credentials, with where they came from.
pub fn connect(cfg: &AgentConfig) -> Result<(Client, Source), AgentError> {
    let env = std::env::var("ANTHROPIC_BASE_URL").ok();
    let url = cfg
        .endpoint(env.as_deref())
        .map_err(AgentError::Credentials)?;
    let (creds, source) = Credentials::for_agent(cfg)?;
    Ok((Client::new(creds, Some(url))?, source))
}

/// A Messages API client with credentials, retries and backoff.
pub struct Client {
    http: reqwest::blocking::Client,
    base: String,
    creds: Credentials,
    max_retries: u32,
    backoff: Duration,
}

impl Client {
    /// `base_url`: `None` uses `ANTHROPIC_BASE_URL`, else the Claude API.
    pub fn new(creds: Credentials, base_url: Option<String>) -> Result<Client, AgentError> {
        let base = base_url
            .or_else(|| {
                std::env::var("ANTHROPIC_BASE_URL")
                    .ok()
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        let http = reqwest::blocking::Client::builder()
            .user_agent(monk_core::brand::user_agent())
            // A streamed answer can run for many minutes: no overall timeout.
            .timeout(None)
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| AgentError::Http(e.to_string()))?;
        Ok(Client {
            http,
            base: base.trim_end_matches('/').to_owned(),
            creds,
            max_retries: 4,
            backoff: Duration::from_millis(500),
        })
    }

    /// Retries after `backoff`, doubling, `max_retries` times (tests use 0).
    pub fn with_retries(mut self, max_retries: u32, backoff: Duration) -> Client {
        self.max_retries = max_retries;
        self.backoff = backoff;
        self
    }

    /// Send `body` (with `"stream": true`) and read the response. Rate
    /// limits, overload, server errors and dropped connections are retried
    /// unless text already reached `events`; `retry-after` is honoured.
    pub fn stream(
        &self,
        body: &Value,
        betas: &[&str],
        events: &mut dyn Events,
    ) -> Result<Message, AgentError> {
        let url = format!("{}/v1/messages", self.base);
        let mut attempt = 0;
        loop {
            let mut emitted = false;
            let (result, retry_after) = self.once(&url, body, betas, events, &mut emitted);
            match result {
                Err(e) if e.is_retryable() && !emitted && attempt < self.max_retries => {
                    let wait = retry_after
                        .unwrap_or_else(|| self.backoff * 2u32.pow(attempt) + jitter(self.backoff));
                    std::thread::sleep(wait.min(Duration::from_secs(60)));
                    attempt += 1;
                }
                r => return r,
            }
        }
    }

    fn once(
        &self,
        url: &str,
        body: &Value,
        betas: &[&str],
        events: &mut dyn Events,
        emitted: &mut bool,
    ) -> (Result<Message, AgentError>, Option<Duration>) {
        let mut req = self
            .http
            .post(url)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .header("accept", "text/event-stream");
        if !betas.is_empty() {
            req = req.header("anthropic-beta", betas.join(","));
        }
        req = self.auth(req);
        let resp = match req.json(body).send() {
            Ok(r) => r,
            Err(e) => return (Err(AgentError::Http(e.to_string())), None),
        };
        let status = resp.status();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(Duration::from_secs_f64);
        if !status.is_success() {
            return (Err(api_error(status.as_u16(), resp)), retry_after);
        }
        (sse::read(BufReader::new(resp), events, emitted), None)
    }

    /// The server's base URL.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn auth(&self, req: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
        match &self.creds {
            Credentials::ApiKey(k) => req.header("x-api-key", k),
            Credentials::Bearer(t) => req.bearer_auth(t),
            Credentials::None => req,
        }
    }

    /// The models the server offers (`GET /v1/models`), every page. The
    /// Claude API and local servers (LM Studio, Ollama) both list them as
    /// `data[].id`. Gives up after 10 seconds a page.
    pub fn models(&self) -> Result<Vec<ModelInfo>, AgentError> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        // A server that keeps saying `has_more` stops here.
        for _ in 0..20 {
            let mut req = self
                .http
                .get(format!("{}/v1/models", self.base))
                .query(&[("limit", "1000")])
                .header("anthropic-version", API_VERSION)
                .timeout(Duration::from_secs(10));
            if let Some(a) = &after {
                req = req.query(&[("after_id", a.as_str())]);
            }
            let resp = self
                .auth(req)
                .send()
                .map_err(|e| AgentError::Http(e.to_string()))?;
            let status = resp.status();
            if !status.is_success() {
                return Err(api_error(status.as_u16(), resp));
            }
            let page: Value = resp.json().map_err(|e| AgentError::Stream(e.to_string()))?;
            let data = page["data"]
                .as_array()
                .ok_or_else(|| AgentError::Stream("the model list has no `data` array".into()))?;
            out.extend(data.iter().filter_map(|m| {
                Some(ModelInfo {
                    id: m["id"].as_str()?.to_owned(),
                    display_name: m["display_name"]
                        .as_str()
                        .filter(|d| !d.is_empty())
                        .map(str::to_owned),
                })
            }));
            match (page["has_more"].as_bool(), page["last_id"].as_str()) {
                (Some(true), Some(last)) => after = Some(last.to_owned()),
                _ => break,
            }
        }
        Ok(out)
    }
}

fn api_error(status: u16, resp: reqwest::blocking::Response) -> AgentError {
    let text = resp.text().unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let e = &v["error"];
    AgentError::Api {
        status,
        kind: e["type"].as_str().unwrap_or("error").to_owned(),
        message: e["message"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| text.chars().take(200).collect()),
    }
}

fn jitter(base: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    base.mul_f64(f64::from(nanos % 1000) / 1000.0)
}
