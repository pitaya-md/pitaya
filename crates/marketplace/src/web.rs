use language::tr;
use std::{io::Read, sync::Arc, time::Duration};

use thiserror::Error;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

const CONNECT_PATIENCE: Duration = Duration::from_secs(15);
/// For one file, with all its redirects.
const PATIENCE: Duration = Duration::from_secs(120);

/// Reads files from the web.
pub trait Web: Send + Sync {
    /// Follows redirects. More than `limit` bytes are an error.
    fn get(&self, address: &Url, limit: u64) -> Result<Vec<u8>, WebError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WebError {
    #[error("{}", tr!("{address} was not found", address = .0))]
    NotFound(Url),
    #[error("{}", tr!("GitHub answers no more questions from this network for now. Try again in \
                       an hour."))]
    TooManyRequests,
    #[error("{}", tr!("{address} answered with the status {status}", address = .0, status = .1))]
    Status(Url, u16),
    #[error("{}", tr!("{address} is too large", address = .0))]
    TooLarge(Url),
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
            .timeout_global(Some(PATIENCE))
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
    fn get(&self, address: &Url, limit: u64) -> Result<Vec<u8>, WebError> {
        let failed = |error: String| WebError::Failed(address.clone(), error);
        let answer = self.0.get(address.as_str()).call();
        let answer = answer.map_err(|error| failed(error.to_string()))?;
        match answer.status().as_u16() {
            200 => {}
            404 => return Err(WebError::NotFound(address.clone())),
            429 => return Err(WebError::TooManyRequests),
            status => return Err(WebError::Status(address.clone(), status)),
        }
        let mut bytes = Vec::new();
        let mut body = answer.into_body().into_reader().take(limit + 1);
        body.read_to_end(&mut bytes)
            .map_err(|error| failed(error.to_string()))?;
        if bytes.len() as u64 > limit {
            return Err(WebError::TooLarge(address.clone()));
        }
        Ok(bytes)
    }
}
