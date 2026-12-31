use std::sync::mpsc;

use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    host::{HostError, HostResult, HttpResponse},
    plugin::Input,
};

/// The answer to one request, in the form that the guest reads.
pub(crate) struct Answer {
    pub(crate) result: Value,
    pub(crate) body: Option<Vec<u8>>,
}

impl Answer {
    fn new(result: HostResult<Payload>) -> Self {
        match result {
            Ok((value, body)) => Self {
                result: json!({ "ok": value }),
                body,
            },
            Err(error) => Self {
                result: failure(&error),
                body: None,
            },
        }
    }
}

pub(crate) fn failure(error: &HostError) -> Value {
    json!({ "error": { "code": error.code(), "message": error.to_string() } })
}

/// A JSON value, and the bytes that travel beside it.
pub(crate) type Payload = (Value, Option<Vec<u8>>);

type Convert<T> = Box<dyn FnOnce(HostResult<T>) -> HostResult<Payload> + Send>;

/// Settles one request of a plugin, from any thread. Dropping it fails the request.
pub struct Reply<T> {
    id: u32,
    inbox: mpsc::Sender<Input>,
    convert: Option<Convert<T>>,
}

impl<T> Reply<T> {
    pub(crate) fn new(
        id: u32,
        inbox: mpsc::Sender<Input>,
        convert: impl FnOnce(HostResult<T>) -> HostResult<Payload> + Send + 'static,
    ) -> Self {
        Self {
            id,
            inbox,
            convert: Some(Box::new(convert)),
        }
    }

    pub fn send(mut self, result: HostResult<T>) {
        if let Some(convert) = self.convert.take() {
            self.deliver(Answer::new(convert(result)));
        }
    }

    fn deliver(&self, answer: Answer) {
        let id = self.id;
        if self.inbox.send(Input::Answer { id, answer }).is_err() {
            log::debug!("a plugin stopped before request {id} was answered");
        }
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        if self.convert.take().is_some() {
            let error = HostError::Failed("the application dropped the request".to_owned());
            self.deliver(Answer::new(Err(error)));
        }
    }
}

pub(crate) fn json_value<T: Serialize>(result: HostResult<T>) -> HostResult<Payload> {
    let value =
        serde_json::to_value(result?).map_err(|error| HostError::Failed(error.to_string()))?;
    Ok((value, None))
}

pub(crate) fn text(result: HostResult<Vec<u8>>) -> HostResult<Payload> {
    let bytes = result?;
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned());
    Ok((Value::String(text), None))
}

/// A file that does not exist reads as `null`.
pub(crate) fn optional_text(result: HostResult<Vec<u8>>) -> HostResult<Payload> {
    match result {
        Err(HostError::NotFound(_)) => Ok((Value::Null, None)),
        result => text(result),
    }
}

pub(crate) fn optional_json(result: HostResult<Vec<u8>>) -> HostResult<Payload> {
    let bytes = match result {
        Err(HostError::NotFound(_)) => return Ok((Value::Null, None)),
        result => result?,
    };
    let value = serde_json::from_slice(&bytes)
        .map_err(|error| HostError::Failed(format!("the saved settings are damaged: {error}")))?;
    Ok((value, None))
}

pub(crate) fn binary(result: HostResult<Vec<u8>>) -> HostResult<Payload> {
    Ok((Value::Null, Some(result?)))
}

pub(crate) fn payload(result: HostResult<Payload>) -> HostResult<Payload> {
    result
}

pub(crate) fn http(result: HostResult<HttpResponse>) -> HostResult<Payload> {
    let HttpResponse {
        status,
        headers,
        body,
    } = result?;
    Ok((json!({ "status": status, "headers": headers }), Some(body)))
}
