//! The Messages API's server-sent events, read into a [`Message`].
//!
//! Content blocks stay raw JSON, so a turn goes back to the API exactly as
//! it came (thinking blocks and their signatures included).

use std::collections::BTreeMap;
use std::io::BufRead;

use serde_json::{Map, Value, json};

use crate::AgentError;

/// A finished response.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    /// The response's id.
    pub id: String,
    /// The model that answered.
    pub model: String,
    /// The content blocks, raw.
    pub content: Vec<Value>,
    /// Why the model stopped: `end_turn`, `tool_use`, `max_tokens`, `refusal`, ...
    pub stop_reason: Option<String>,
    /// Set on a refusal: `{type, category, explanation, ...}`.
    pub stop_details: Option<Value>,
    /// Token counts, as the API reports them.
    pub usage: Map<String, Value>,
    /// `tool_use` ids whose streamed input was not valid JSON, with the
    /// text received. Their `input` is `{}` in `content`.
    pub invalid_inputs: BTreeMap<String, String>,
}

impl Message {
    /// The text blocks, joined.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .concat()
    }

    /// The `tool_use` blocks.
    pub fn tool_uses(&self) -> impl Iterator<Item = &Value> {
        self.content.iter().filter(|b| b["type"] == "tool_use")
    }
}

/// What a stream shows as it arrives.
pub trait Events {
    /// A piece of answer text arrived.
    fn text(&mut self, _text: &str) {}
    /// A piece of thinking arrived.
    fn thinking(&mut self, _text: &str) {}
    /// A server-side fallback took over (`from` declined).
    fn fallback(&mut self, _from: &str, _to: &str) {}
}

/// No-op [`Events`].
pub struct Quiet;
impl Events for Quiet {}

/// Read one response from `reader`. `emitted` becomes true once anything
/// reached `events`, after which a retry would show text twice.
pub fn read(
    reader: impl BufRead,
    events: &mut dyn Events,
    emitted: &mut bool,
) -> Result<Message, AgentError> {
    let mut msg = Message::default();
    let mut partial: BTreeMap<usize, String> = BTreeMap::new();
    let mut event = String::new();
    let mut data = String::new();
    let mut stopped = false;
    for line in reader.lines() {
        let line = line.map_err(|e| AgentError::Http(e.to_string()))?;
        if line.is_empty() {
            if !data.is_empty() {
                stopped |= handle(&event, &data, &mut msg, &mut partial, events, emitted)?;
            }
            event.clear();
            data.clear();
            if stopped {
                break;
            }
            continue;
        }
        if let Some(v) = line.strip_prefix("event:") {
            event = v.trim().to_owned();
        } else if let Some(v) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(v.strip_prefix(' ').unwrap_or(v));
        }
        // `id:`, `retry:` and `:` comments carry nothing here.
    }
    if !data.is_empty() && !stopped {
        stopped = handle(&event, &data, &mut msg, &mut partial, events, emitted)?;
    }
    if !stopped {
        return Err(AgentError::Http(
            "the stream ended before message_stop".into(),
        ));
    }
    Ok(msg)
}

fn handle(
    event: &str,
    data: &str,
    msg: &mut Message,
    partial: &mut BTreeMap<usize, String>,
    events: &mut dyn Events,
    emitted: &mut bool,
) -> Result<bool, AgentError> {
    let v: Value = serde_json::from_str(data).map_err(|e| {
        AgentError::Stream(format!("{event} event is not JSON ({e}): {}", clip(data)))
    })?;
    let kind = v["type"].as_str().unwrap_or(event);
    let index = v["index"].as_u64().map(|i| i as usize);
    let block = |msg: &mut Message, i: Option<usize>| -> Result<usize, AgentError> {
        let i = i.ok_or_else(|| AgentError::Stream(format!("{kind} without an index")))?;
        if i >= msg.content.len() {
            return Err(AgentError::Stream(format!("{kind} for unknown block {i}")));
        }
        Ok(i)
    };
    match kind {
        "message_start" => {
            let m = &v["message"];
            msg.id = m["id"].as_str().unwrap_or_default().to_owned();
            msg.model = m["model"].as_str().unwrap_or_default().to_owned();
            if let Some(u) = m["usage"].as_object() {
                msg.usage = u.clone();
            }
        }
        "content_block_start" => {
            let i = index
                .ok_or_else(|| AgentError::Stream("content_block_start without an index".into()))?;
            let b = v["content_block"].clone();
            if b["type"] == "fallback" {
                *emitted = true;
                events.fallback(
                    b["from"]["model"].as_str().unwrap_or("?"),
                    b["to"]["model"].as_str().unwrap_or("?"),
                );
            }
            if msg.content.len() <= i {
                msg.content.resize(i + 1, Value::Null);
            }
            msg.content[i] = b;
        }
        "content_block_delta" => {
            let i = block(msg, index)?;
            let d = &v["delta"];
            let b = &mut msg.content[i];
            let mut add = |field: &str, s: &str| {
                let cur = b[field].as_str().unwrap_or_default().to_owned();
                b[field] = Value::String(cur + s);
            };
            match d["type"].as_str().unwrap_or_default() {
                "text_delta" => {
                    let t = d["text"].as_str().unwrap_or_default();
                    add("text", t);
                    *emitted = true;
                    events.text(t);
                }
                "thinking_delta" => {
                    let t = d["thinking"].as_str().unwrap_or_default();
                    add("thinking", t);
                    *emitted = true;
                    events.thinking(t);
                }
                "signature_delta" => {
                    b["signature"] = d["signature"].clone();
                }
                "input_json_delta" => {
                    partial
                        .entry(i)
                        .or_default()
                        .push_str(d["partial_json"].as_str().unwrap_or_default());
                }
                "citations_delta" => {
                    if !b["citations"].is_array() {
                        b["citations"] = json!([]);
                    }
                    if let Some(a) = b["citations"].as_array_mut() {
                        a.push(d["citation"].clone());
                    }
                }
                _ => {}
            }
        }
        "content_block_stop" => {
            let i = block(msg, index)?;
            if let Some(raw) = partial.remove(&i) {
                let b = &mut msg.content[i];
                if raw.trim().is_empty() {
                    b["input"] = json!({});
                } else {
                    match serde_json::from_str::<Value>(&raw) {
                        Ok(input) if input.is_object() => b["input"] = input,
                        _ => {
                            b["input"] = json!({});
                            let id = b["id"].as_str().unwrap_or_default().to_owned();
                            msg.invalid_inputs.insert(id, raw);
                        }
                    }
                }
            }
        }
        "message_delta" => {
            let d = &v["delta"];
            if let Some(r) = d["stop_reason"].as_str() {
                msg.stop_reason = Some(r.to_owned());
            }
            if !d["stop_details"].is_null() {
                msg.stop_details = Some(d["stop_details"].clone());
            }
            if let Some(u) = v["usage"].as_object() {
                for (k, x) in u {
                    msg.usage.insert(k.clone(), x.clone());
                }
            }
        }
        "message_stop" => return Ok(true),
        "error" => {
            let e = &v["error"];
            return Err(AgentError::Api {
                status: 200,
                kind: e["type"].as_str().unwrap_or("error").to_owned(),
                message: e["message"].as_str().unwrap_or_default().to_owned(),
            });
        }
        _ => {} // ping, and event types added later
    }
    Ok(false)
}

fn clip(s: &str) -> String {
    s.chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Seen(String);
    impl Events for Seen {
        fn text(&mut self, t: &str) {
            self.0.push_str(t);
        }
    }

    fn sse(events: &[Value]) -> String {
        events
            .iter()
            .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
            .collect()
    }

    #[test]
    fn reads_thinking_text_and_tool_input() {
        let body = sse(&[
            json!({"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":10}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"ping"}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hel"}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"lo"}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t1","name":"read_note","input":{}}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"note\": \"Du"}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"ne\"}"}}),
            json!({"type":"content_block_stop","index":2}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":5}}),
            json!({"type":"message_stop"}),
        ]);
        let mut seen = Seen(String::new());
        let mut emitted = false;
        let m = read(body.as_bytes(), &mut seen, &mut emitted).unwrap();
        assert!(emitted);
        assert_eq!(seen.0, "Hello");
        assert_eq!(m.text(), "Hello");
        assert_eq!(
            m.content[0],
            json!({"type":"thinking","thinking":"hmm","signature":"sig"})
        );
        assert_eq!(m.content[2]["input"], json!({"note": "Dune"}));
        assert_eq!(m.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(m.usage["input_tokens"], 10);
        assert_eq!(m.usage["output_tokens"], 5);
    }

    #[test]
    fn bad_input_json_and_broken_streams() {
        let body = sse(&[
            json!({"type":"message_start","message":{"id":"m","model":"x"}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"x","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"a\": \"b"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"}}),
            json!({"type":"message_stop"}),
        ]);
        let m = read(body.as_bytes(), &mut Quiet, &mut false).unwrap();
        assert_eq!(m.invalid_inputs["t1"], "{\"a\": \"b");
        assert_eq!(m.content[0]["input"], json!({}));
        let bad = "event: message_start\ndata: {not json\n\n";
        assert!(matches!(
            read(bad.as_bytes(), &mut Quiet, &mut false),
            Err(AgentError::Stream(_))
        ));
        let cut = "event: ping\ndata: {\"type\":\"ping\"}\n\n";
        assert!(
            read(cut.as_bytes(), &mut Quiet, &mut false)
                .unwrap_err()
                .is_retryable()
        );
        let err = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"busy\"}}\n\n";
        let e = read(err.as_bytes(), &mut Quiet, &mut false).unwrap_err();
        assert!(e.is_retryable(), "{e}");
    }
}
