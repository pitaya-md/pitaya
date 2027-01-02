use language::tr;
use std::{sync::Arc, time::Duration};

use ureq::{
    Agent,
    http::{self, Uri},
    tls::{RootCerts, TlsConfig},
};

use crate::{Method, Request, Response, Transport, TransportError};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// A server that refuses a request with a longer body closes the connection before it read all of
/// it. Then the answer is lost, unless the body waits until the server wants it.
const LONGEST_UNASKED_BODY: usize = 256 * 1024;

/// HTTP/1.1 over TLS. It trusts the certificates that the operating system trusts, so a self-hosted
/// server can use a certificate that its owner installed.
pub struct HttpTransport(Agent);

impl HttpTransport {
    pub fn new(user_agent: &str) -> Self {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .user_agent(user_agent)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .build();
        Self(config.into())
    }
}

impl Transport for HttpTransport {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        let method = match request.method {
            Method::Get => http::Method::GET,
            Method::Post => http::Method::POST,
            Method::Put => http::Method::PUT,
            Method::Patch => http::Method::PATCH,
            Method::Delete => http::Method::DELETE,
        };
        let uri: Uri = request
            .url
            .parse()
            .map_err(|_| TransportError::Failed(tr!("the address is not valid").into()))?;
        let asks_first = request
            .body
            .as_ref()
            .is_some_and(|body| body.len() > LONGEST_UNASKED_BODY);
        let mut answer = self.exchange(&request, &method, &uri, asks_first)?;
        if asks_first && answer.status() == http::StatusCode::EXPECTATION_FAILED {
            answer = self.exchange(&request, &method, &uri, false)?;
        }
        Ok(Response {
            status: answer.status().as_u16(),
            headers: answer
                .headers()
                .iter()
                .filter_map(|(name, value)| {
                    Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
                })
                .collect(),
            body: Box::new(answer.into_body().into_reader()),
        })
    }
}

impl HttpTransport {
    /// A server that ignores the question gets the body after the second that `ureq` waits.
    fn exchange(
        &self,
        request: &Request,
        method: &http::Method,
        uri: &Uri,
        asks_first: bool,
    ) -> Result<http::Response<ureq::Body>, TransportError> {
        let mut builder = http::Request::builder()
            .method(method.clone())
            .uri(uri.clone());
        for (name, value) in &request.headers {
            builder = builder.header(*name, value.as_str());
        }
        if asks_first {
            builder = builder.header("Expect", "100-continue");
        }
        match &request.body {
            Some(body) => builder
                .body(body.as_slice())
                .map_err(|_| invalid_header())
                .and_then(|ready| self.run(ready, request.timeout)),
            None => builder
                .body(())
                .map_err(|_| invalid_header())
                .and_then(|ready| self.run(ready, request.timeout)),
        }
    }

    fn run<B: ureq::AsSendBody>(
        &self,
        request: http::Request<B>,
        timeout: Duration,
    ) -> Result<http::Response<ureq::Body>, TransportError> {
        let request = self
            .0
            .configure_request(request)
            .timeout_global(Some(timeout))
            .build();
        self.0
            .run(request)
            .map_err(|error| match refused_certificate(&error) {
                Some(reason) => TransportError::Untrusted(reason),
                None => TransportError::Failed(error.to_string()),
            })
    }
}

/// Why the certificate of the server was refused, if that is what went wrong.
fn refused_certificate(error: &ureq::Error) -> Option<String> {
    let error: &rustls::Error = match error {
        ureq::Error::Rustls(error) => error,
        ureq::Error::Io(error) => error.get_ref()?.downcast_ref()?,
        _ => return None,
    };
    matches!(error, rustls::Error::InvalidCertificate(_)).then(|| error.to_string())
}

fn invalid_header() -> TransportError {
    TransportError::Failed(tr!("a header is not valid").into())
}
