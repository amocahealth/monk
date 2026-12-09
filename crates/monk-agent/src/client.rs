//! `POST /v1/messages`, streamed, with retries.

use std::io::BufReader;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::sse::{self, Events, Message};
use crate::{AgentError, Credentials};

pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";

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
        req = match &self.creds {
            Credentials::ApiKey(k) => req.header("x-api-key", k),
            Credentials::Bearer(t) => req.bearer_auth(t),
        };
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
            let text = resp.text().unwrap_or_default();
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let e = &v["error"];
            let err = AgentError::Api {
                status: status.as_u16(),
                kind: e["type"].as_str().unwrap_or("error").to_owned(),
                message: e["message"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| text.chars().take(200).collect()),
            };
            return (Err(err), retry_after);
        }
        (sse::read(BufReader::new(resp), events, emitted), None)
    }
}

fn jitter(base: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    base.mul_f64(f64::from(nanos % 1000) / 1000.0)
}
