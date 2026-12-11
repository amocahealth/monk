//! Neo4j's HTTP Query API v2 (`POST /db/<db>/query/v2`), plain JSON.

use std::time::Duration;

use serde_json::{Value, json};

use crate::{MemoryError, Neo4jEnv};

/// Column names and rows of values, as Neo4j returns them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rows {
    /// Column names, in order.
    pub fields: Vec<String>,
    /// One row per result, a value per column.
    pub values: Vec<Vec<Value>>,
}

/// A client for one database's Query API, with basic auth.
pub struct QueryApi {
    url: String,
    username: String,
    password: String,
    client: reqwest::blocking::Client,
}

impl QueryApi {
    /// A client for `env`'s database. Each request gives up after `timeout`.
    pub fn new(env: &Neo4jEnv, timeout: Duration) -> Result<QueryApi, MemoryError> {
        let url = format!("{}/db/{}/query/v2", env.query_api_origin()?, env.database);
        let client = reqwest::blocking::Client::builder()
            .user_agent(monk_core::brand::user_agent())
            .timeout(timeout)
            .build()
            .map_err(|e| MemoryError::Http {
                url: url.clone(),
                message: e.to_string(),
            })?;
        Ok(QueryApi {
            url,
            username: env.username.clone(),
            password: env.password.clone(),
            client,
        })
    }

    /// Run one statement. `read` asks for a read session: the server
    /// refuses any write in it.
    pub fn run(
        &self,
        statement: &str,
        parameters: &Value,
        read: bool,
    ) -> Result<Rows, MemoryError> {
        let mut body = json!({ "statement": statement, "parameters": parameters });
        if read {
            body["accessMode"] = json!("Read");
        }
        let http = |e: reqwest::Error| MemoryError::Http {
            url: self.url.clone(),
            message: e.to_string(),
        };
        let resp = self
            .client
            .post(&self.url)
            .basic_auth(&self.username, Some(&self.password))
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .map_err(http)?;
        let status = resp.status();
        let text = resp.text().map_err(http)?;
        let v: Value = serde_json::from_str(&text).map_err(|_| MemoryError::Http {
            url: self.url.clone(),
            message: format!(
                "HTTP {status}: {}",
                text.chars().take(200).collect::<String>()
            ),
        })?;
        if let Some(err) = v
            .get("errors")
            .and_then(Value::as_array)
            .and_then(|e| e.first())
        {
            let s = |k: &str| {
                err.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            return Err(MemoryError::Neo4j {
                code: s("code"),
                message: s("message"),
            });
        }
        let data = v.get("data").cloned().unwrap_or_default();
        let fields = data
            .get("fields")
            .and_then(Value::as_array)
            .map(|f| {
                f.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let values = data
            .get("values")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .map(|r| r.as_array().cloned().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        Ok(Rows { fields, values })
    }

    /// `RETURN 1`, read-only.
    pub fn health(&self) -> Result<(), MemoryError> {
        self.run("RETURN 1 AS ok", &json!({}), true).map(|_| ())
    }
}
