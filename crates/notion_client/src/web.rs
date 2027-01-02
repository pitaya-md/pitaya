use std::{fmt, io::Read, sync::Arc, time::Duration};

use language::tr;
use secrets::Secret;
use ureq::{
    Agent,
    http::{self, header},
    tls::{RootCerts, TlsConfig},
};
use url::Url;

const API: &str = "https://api.notion.com/v1/";
const VERSION: &str = "2026-12-01";
const CONNECT_PATIENCE: Duration = Duration::from_secs(15);
/// Notion gives up on a request after 60 seconds.
const API_PATIENCE: Duration = Duration::from_secs(90);
const FILE_PATIENCE: Duration = Duration::from_secs(30 * 60);

/// Something to ask for. Only one to the API of Notion can have the key, because nothing else makes a
/// request with one.
pub struct Request {
    url: Url,
    body: Option<String>,
    key: Option<Secret>,
}

impl Request {
    /// `path` comes after `/v1/`. Nothing when it leads out of the API.
    pub(crate) fn api(path: &str, body: Option<String>, key: &Secret) -> Option<Self> {
        let url = Url::parse(&format!("{API}{path}")).ok()?;
        url.as_str().starts_with(API).then(|| Self {
            url,
            body,
            key: Some(key.clone()),
        })
    }

    /// A file at any address, without the key.
    pub(crate) fn file(url: Url) -> Self {
        Self {
            url,
            body: None,
            key: None,
        }
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    /// The JSON to send. Without one it is a `GET`.
    pub fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }

    pub fn key(&self) -> Option<&Secret> {
        self.key.as_ref()
    }
}

/// The address of a file opens it for an hour, so debug output has only the host.
impl fmt::Debug for Request {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Request")
            .field("host", &self.url.host_str())
            .finish_non_exhaustive()
    }
}

pub struct Answer {
    pub status: u16,
    /// The seconds of `Retry-After`.
    pub retry_after: Option<u64>,
    pub location: Option<String>,
    pub body: Box<dyn Read + Send>,
}

/// Sends one request and returns every answer, whatever its status. It neither follows redirects nor
/// repeats a request, and its errors do not have the address.
pub trait Web: Send + Sync {
    fn send(&self, request: &Request) -> Result<Answer, String>;
}

/// The web, over TLS only.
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
            .max_redirects(0)
            .timeout_connect(Some(CONNECT_PATIENCE))
            .build();
        Self(config.into())
    }

    fn run(
        &self,
        request: http::Request<impl ureq::AsSendBody>,
        patience: Duration,
    ) -> Result<http::Response<ureq::Body>, String> {
        let request = self.0.configure_request(request);
        let request = request.timeout_global(Some(patience)).build();
        self.0.run(request).map_err(|error| match error {
            // The others name the address.
            ureq::Error::BadUri(_) | ureq::Error::RequireHttpsOnly(_) => {
                tr!("the address is not valid").to_string()
            }
            error => error.to_string(),
        })
    }
}

impl Default for HttpWeb {
    fn default() -> Self {
        Self::new()
    }
}

impl Web for HttpWeb {
    fn send(&self, request: &Request) -> Result<Answer, String> {
        let mut builder = http::Request::builder().uri(request.url.as_str());
        let mut patience = FILE_PATIENCE;
        if let Some(key) = &request.key {
            let bearer = format!("Bearer {}", key.expose());
            let mut bearer = http::HeaderValue::from_str(&bearer)
                .map_err(|_| tr!("the key has characters that no key has").to_string())?;
            bearer.set_sensitive(true);
            builder = builder
                .header(header::AUTHORIZATION, bearer)
                .header("Notion-Version", VERSION);
            patience = API_PATIENCE;
        }
        let invalid = |_| tr!("the request is not valid").to_string();
        let answer = match &request.body {
            Some(body) => {
                let builder = builder.method(http::Method::POST);
                let builder = builder.header(header::CONTENT_TYPE, "application/json");
                self.run(builder.body(body.as_str()).map_err(invalid)?, patience)?
            }
            None => self.run(builder.body(()).map_err(invalid)?, patience)?,
        };
        let text = |name| answer.headers().get(name)?.to_str().ok();
        Ok(Answer {
            status: answer.status().as_u16(),
            retry_after: text(header::RETRY_AFTER).and_then(|seconds| seconds.trim().parse().ok()),
            location: text(header::LOCATION).map(str::to_owned),
            body: Box::new(answer.into_body().into_reader()),
        })
    }
}
