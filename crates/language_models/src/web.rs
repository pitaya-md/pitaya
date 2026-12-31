use std::{io::Read, sync::Arc, time::Duration};

use secrets::Secret;
use serde_json::Value;
use ureq::{
    Agent, Body, RequestBuilder,
    http::Response,
    tls::{RootCerts, TlsConfig},
};

const TIME_TO_CONNECT: Duration = Duration::from_secs(15);

/// Speaks to one server, over TLS unless the address is of a test.
pub(crate) struct Web {
    agent: Agent,
    address: String,
    /// Goes with each request that has a token.
    version: Option<(&'static str, &'static str)>,
}

pub(crate) struct Reply {
    pub status: u16,
    pub body: Box<dyn Read + Send>,
}

impl Web {
    pub fn new(address: &str, longest_silence: Duration) -> Self {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(!address.starts_with("http://127.0.0.1:"))
            .user_agent("Pitaya")
            .http_status_as_error(false)
            // The token would go to wherever the answer leads.
            .max_redirects(0)
            .timeout_connect(Some(TIME_TO_CONNECT))
            .timeout_per_read(Some(longest_silence))
            .build();
        Self {
            agent: config.into(),
            address: address.to_owned(),
            version: None,
        }
    }

    pub fn version(mut self, header: &'static str, version: &'static str) -> Self {
        self.version = Some((header, version));
        self
    }

    fn with_token<Kind>(
        &self,
        request: RequestBuilder<Kind>,
        token: &Secret,
    ) -> RequestBuilder<Kind> {
        let request = request.header("Authorization", format!("Bearer {}", token.expose()));
        match self.version {
            Some((header, version)) => request.header(header, version),
            None => request,
        }
    }

    pub fn get(&self, path: &str, token: &Secret) -> Result<Reply, ureq::Error> {
        let request = self.agent.get(format!("{}{path}", self.address));
        self.with_token(request, token).call().map(reply)
    }

    pub fn get_public(&self, path: &str) -> Result<Reply, ureq::Error> {
        self.agent
            .get(format!("{}{path}", self.address))
            .call()
            .map(reply)
    }

    pub fn post_form(&self, path: &str, fields: &[(&str, &str)]) -> Result<Reply, ureq::Error> {
        self.agent
            .post(format!("{}{path}", self.address))
            .send_form(fields.iter().copied())
            .map(reply)
    }

    pub fn post(&self, path: &str, token: &Secret, body: &Value) -> Result<Reply, ureq::Error> {
        let request = self.agent.post(format!("{}{path}", self.address));
        self.with_token(request, token)
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream")
            .send(body.to_string())
            .map(reply)
    }
}

fn reply(response: Response<Body>) -> Reply {
    Reply {
        status: response.status().as_u16(),
        body: Box::new(response.into_body().into_reader()),
    }
}
