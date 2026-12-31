//! JSON-RPC 2.0, as far as the protocol uses it.

use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) struct Request {
    pub id: Value,
    pub method: String,
    pub params: Value,
}

pub(crate) enum Incoming {
    Request(Request),
    /// A notification, or an answer to something that was never asked. Nobody waits for a reply.
    Other,
}

#[derive(Debug)]
pub(crate) struct Failure {
    code: i32,
    message: String,
    data: Option<Value>,
}

#[derive(Deserialize)]
struct Envelope {
    jsonrpc: String,
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

pub(crate) fn read(line: &str) -> Result<Incoming, Failure> {
    let message: Value = serde_json::from_str(line)
        .map_err(|error| Failure::new(-32700, format!("not JSON: {error}")))?;
    let envelope: Envelope = serde_json::from_value(message)
        .map_err(|error| Failure::new(-32600, format!("not a request: {error}")))?;
    if envelope.jsonrpc != "2.0" {
        return Err(Failure::new(-32600, "not JSON-RPC 2.0"));
    }
    match (envelope.id, envelope.method) {
        (Some(id), Some(method)) if id.is_string() || id.is_number() => {
            Ok(Incoming::Request(Request {
                id,
                method,
                params: envelope.params,
            }))
        }
        (Some(_), Some(_)) => Err(Failure::new(-32600, "an id is a string or a number")),
        _ => Ok(Incoming::Other),
    }
}

pub(crate) fn response(id: Value, result: Result<Value, Failure>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(failure) => {
            let mut error = json!({ "code": failure.code, "message": failure.message });
            if let Some(data) = failure.data {
                error["data"] = data;
            }
            json!({ "jsonrpc": "2.0", "id": id, "error": error })
        }
    }
}

impl Failure {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(-32602, message)
    }

    pub fn unknown_method(method: &str) -> Self {
        Self::new(-32601, format!("there is no method {method:?}"))
    }

    pub fn unsupported_version(requested: &Value, supported: &str) -> Self {
        Self {
            data: Some(json!({ "supported": [supported], "requested": requested })),
            ..Self::new(-32022, "Unsupported protocol version")
        }
    }
}
