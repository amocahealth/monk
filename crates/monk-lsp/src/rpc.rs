//! JSON-RPC 2.0 messages framed as the Language Server Protocol frames
//! them: a `Content-Length` header, a blank line, then that many bytes of
//! JSON.

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Error;

/// The largest message read: anything bigger is a broken stream.
pub const MAX_MESSAGE: usize = 256 * 1024 * 1024;

/// A request's id: a number or a string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    /// A number (Monk's own requests use these).
    Num(i64),
    /// A string.
    Str(String),
}

/// A request: it expects a response with the same id.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// Its id.
    pub id: Id,
    /// The method.
    pub method: String,
    /// Its parameters (`null` when there are none).
    pub params: Value,
}

/// A notification: no response.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    /// The method.
    pub method: String,
    /// Its parameters (`null` when there are none).
    pub params: Value,
}

/// An error a response carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseError {
    /// The code (`-32601`: no such method, `-32800`: cancelled, ...).
    pub code: i64,
    /// What went wrong.
    pub message: String,
    /// More about it, if the sender gave more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// No such method.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// The request was cancelled.
pub const REQUEST_CANCELLED: i64 = -32800;
/// The content changed while the server worked on the request.
pub const CONTENT_MODIFIED: i64 = -32801;

/// A response to a request.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    /// The request's id (`None` when the request could not be read).
    pub id: Option<Id>,
    /// The result, or the error.
    pub result: Result<Value, ResponseError>,
}

/// Any message.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A request.
    Request(Request),
    /// A response.
    Response(Response),
    /// A notification.
    Notification(Notification),
}

impl Message {
    /// The message as JSON, with `"jsonrpc": "2.0"`.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("jsonrpc".into(), "2.0".into());
        match self {
            Message::Request(r) => {
                m.insert("id".into(), id_value(&r.id));
                m.insert("method".into(), r.method.clone().into());
                if !r.params.is_null() {
                    m.insert("params".into(), r.params.clone());
                }
            }
            Message::Notification(n) => {
                m.insert("method".into(), n.method.clone().into());
                if !n.params.is_null() {
                    m.insert("params".into(), n.params.clone());
                }
            }
            Message::Response(r) => {
                m.insert("id".into(), r.id.as_ref().map_or(Value::Null, id_value));
                match &r.result {
                    Ok(v) => m.insert("result".into(), v.clone()),
                    Err(e) => m.insert(
                        "error".into(),
                        serde_json::to_value(e).unwrap_or(Value::Null),
                    ),
                };
            }
        }
        Value::Object(m)
    }

    /// Read a message from JSON.
    pub fn from_value(v: Value) -> Result<Message, Error> {
        let Value::Object(mut m) = v else {
            return Err(Error::Protocol("a message that is not an object".into()));
        };
        let id = match m.remove("id") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                serde_json::from_value::<Id>(v)
                    .map_err(|e| Error::Protocol(format!("a bad id: {e}")))?,
            ),
        };
        let params = m.remove("params").unwrap_or(Value::Null);
        match (m.remove("method"), id) {
            (Some(Value::String(method)), Some(id)) => {
                Ok(Message::Request(Request { id, method, params }))
            }
            (Some(Value::String(method)), None) => {
                Ok(Message::Notification(Notification { method, params }))
            }
            (Some(_), _) => Err(Error::Protocol("a method that is not a string".into())),
            (None, id) => {
                let result = match m.remove("error") {
                    Some(e) if !e.is_null() => Err(serde_json::from_value(e)
                        .map_err(|e| Error::Protocol(format!("a bad error: {e}")))?),
                    _ => Ok(m.remove("result").unwrap_or(Value::Null)),
                };
                Ok(Message::Response(Response { id, result }))
            }
        }
    }
}

fn id_value(id: &Id) -> Value {
    match id {
        Id::Num(n) => (*n).into(),
        Id::Str(s) => s.clone().into(),
    }
}

/// Write `msg`, framed, and flush.
pub fn write(w: &mut dyn Write, msg: &Message) -> io::Result<()> {
    let body = serde_json::to_vec(&msg.to_value())?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

/// Read the next message. `Ok(None)`: the stream ended between messages.
pub fn read(r: &mut dyn BufRead) -> Result<Option<Message>, Error> {
    let mut len: Option<usize> = None;
    let mut line = String::new();
    let mut first = true;
    loop {
        line.clear();
        let n = r.read_line(&mut line).map_err(Error::Io)?;
        if n == 0 {
            return if first {
                Ok(None)
            } else {
                Err(Error::Protocol("the stream ended inside a header".into()))
            };
        }
        first = false;
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(Error::Protocol(format!("a bad header line: {line:?}")));
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            let n = value
                .trim()
                .parse::<usize>()
                .map_err(|_| Error::Protocol(format!("a bad Content-Length: {value:?}")))?;
            len = Some(n);
        }
    }
    let len = len.ok_or_else(|| Error::Protocol("a message without Content-Length".into()))?;
    if len > MAX_MESSAGE {
        return Err(Error::Protocol(format!("a message of {len} bytes")));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).map_err(Error::Io)?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|e| Error::Protocol(format!("a message that is not JSON: {e}")))?;
    Message::from_value(v).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(msg: Message) -> Message {
        let mut buf = Vec::new();
        write(&mut buf, &msg).unwrap();
        let mut r = &buf[..];
        read(&mut r).unwrap().unwrap()
    }

    #[test]
    fn messages_round_trip_through_frames() {
        let req = Message::Request(Request {
            id: Id::Num(7),
            method: "textDocument/hover".into(),
            params: serde_json::json!({"a": "é"}),
        });
        assert_eq!(round(req.clone()), req);
        let note = Message::Notification(Notification {
            method: "exit".into(),
            params: Value::Null,
        });
        assert_eq!(round(note.clone()), note);
        let ok = Message::Response(Response {
            id: Some(Id::Str("x".into())),
            result: Ok(Value::Null),
        });
        assert_eq!(round(ok.clone()), ok, "a null result is a result");
        let err = Message::Response(Response {
            id: Some(Id::Num(1)),
            result: Err(ResponseError {
                code: METHOD_NOT_FOUND,
                message: "no".into(),
                data: None,
            }),
        });
        assert_eq!(round(err.clone()), err);
    }

    #[test]
    fn frames_are_read_by_their_length() {
        let body = r#"{"jsonrpc":"2.0","method":"a"}"#;
        let two = format!(
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}content-length: {}\r\n\r\n{body}",
            body.len(),
            body.len()
        );
        let mut r = two.as_bytes();
        assert!(matches!(read(&mut r), Ok(Some(Message::Notification(_)))));
        assert!(matches!(read(&mut r), Ok(Some(Message::Notification(_)))));
        assert!(
            matches!(read(&mut r), Ok(None)),
            "the end, between messages"
        );
        let mut bad = "Content-Length: 10\r\n\r\n{}".as_bytes();
        assert!(read(&mut bad).is_err(), "a short body");
        let mut none = "X: 1\r\n\r\n{}".as_bytes();
        assert!(read(&mut none).is_err());
    }
}
