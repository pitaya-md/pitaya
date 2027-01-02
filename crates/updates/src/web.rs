use language::tr;
use std::{io::Read, sync::Arc, time::Duration};

use thiserror::Error;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

const CONNECT_PATIENCE: Duration = Duration::from_secs(15);
/// How long a server may say nothing. A whole package has no limit, because lines are slow.
const SILENCE: Duration = Duration::from_secs(60);

/// Reads files from the web.
pub trait Web: Send + Sync {
    /// Follows redirects. The server may send the whole file, although it was asked for the rest
    /// after `from` bytes.
    fn get(&self, address: &Url, from: u64) -> Result<Answer, WebError>;
}

pub struct Answer {
    /// The body starts at the byte that was asked for, and not at the first one.
    pub is_rest: bool,
    pub body: Box<dyn Read + Send>,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WebError {
    #[error("{}", tr!("GitHub answers no more questions from this network for now. Try again in \
                       an hour."))]
    TooManyRequests,
    #[error("{}", tr!("{address} answered with the status {status}", address = .0, status = .1))]
    Status(Url, u16),
    #[error("{}", tr!("{address} cannot be reached: {reason}", address = .0, reason = .1))]
    Failed(Url, String),
}

/// Reads over TLS only, wherever a server redirects to.
pub struct HttpWeb(Agent);

impl HttpWeb {
    pub fn new() -> Self {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .user_agent("Pitaya")
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_PATIENCE))
            .timeout_recv_response(Some(SILENCE))
            .timeout_per_read(Some(SILENCE))
            .build();
        Self(config.into())
    }
}

impl Default for HttpWeb {
    fn default() -> Self {
        Self::new()
    }
}

impl Web for HttpWeb {
    fn get(&self, address: &Url, from: u64) -> Result<Answer, WebError> {
        let mut request = self.0.get(address.as_str());
        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }
        let answer = request.call();
        let answer =
            answer.map_err(|error| WebError::Failed(address.clone(), error.to_string()))?;
        let is_rest = match answer.status().as_u16() {
            200 => false,
            206 if from > 0 => true,
            403 | 429 if address.host_str() == Some("api.github.com") => {
                return Err(WebError::TooManyRequests);
            }
            status => return Err(WebError::Status(address.clone(), status)),
        };
        Ok(Answer {
            is_rest,
            body: Box::new(answer.into_body().into_reader()),
        })
    }
}
