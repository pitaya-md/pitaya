use language::tr;
use std::{fmt, io::Read, time::Duration};

use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// The body and the headers can hold keys and tokens, so debug output leaves them out.
#[derive(Clone)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(&'static str, Zeroizing<String>)>,
    pub body: Option<Zeroizing<Vec<u8>>>,
    /// The time from sending the request until the last byte of the answer.
    pub timeout: Duration,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Request")
            .field("method", &self.method)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .filter(|value| !value.is_empty())
    }

    /// The server sends pages only to browsers, so this is the sign-in page of a network or the
    /// notice of a proxy.
    pub(crate) fn is_web_page(&self) -> bool {
        self.header("Content-Type").is_some_and(|value| {
            let kind = value.split(';').next().unwrap_or_default();
            kind.trim().eq_ignore_ascii_case("text/html")
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TransportError {
    /// The request may or may not have reached the server.
    #[error("{0}")]
    Failed(String),
    /// Nothing was sent, because the server did not prove who it is.
    #[error("{}", tr!("the certificate of the server is not trusted: {reason}", reason = .0))]
    Untrusted(String),
}

/// Sends one request and returns every answer of the server, whatever its status. It neither
/// follows redirects nor repeats a request.
pub trait Transport: Send + Sync {
    fn send(&self, request: Request) -> Result<Response, TransportError>;
}
