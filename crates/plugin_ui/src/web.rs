//! The web requests of plugins. They carry no cookies and no accounts of the app, and the bridge
//! has checked that the plugin may use the network.

use std::{
    collections::{BTreeMap, VecDeque},
    io::Read,
    sync::{Arc, LazyLock},
    thread,
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use plugin_host::{HostError, HostResult, HttpRequest, HttpResponse, Reply};
use ureq::{
    Agent, Body,
    http::{self, HeaderMap, Method, StatusCode, header},
    tls::{RootCerts, TlsConfig},
};
use url::Url;

const CONNECT_PATIENCE: Duration = Duration::from_secs(15);
/// For one request with all its redirects and its answer.
const PATIENCE: Duration = Duration::from_secs(120);
const MAX_ANSWER: u64 = 64 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
const MAX_THREADS: usize = 8;

/// What the connection decides, and not the plugin.
const OWN_HEADERS: [&str; 6] = [
    "accept-encoding",
    "connection",
    "content-length",
    "host",
    "te",
    "transfer-encoding",
];
/// What only the server that the plugin named may see.
const CREDENTIALS: [&str; 3] = ["authorization", "cookie", "proxy-authorization"];

#[derive(Clone, Default)]
pub(crate) struct Web(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    waiting: VecDeque<(HttpRequest, Reply<HttpResponse>)>,
    threads: usize,
}

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .user_agent("Pitaya")
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .max_redirects(0)
        .timeout_connect(Some(CONNECT_PATIENCE))
        .build()
        .into()
});

impl Web {
    /// Answers from a thread of its own, because a slow server must not hold up anything else.
    pub(crate) fn send(&self, request: HttpRequest, reply: Reply<HttpResponse>) {
        let mut queue = self.0.lock();
        queue.waiting.push_back((request, reply));
        if queue.threads == MAX_THREADS {
            return;
        }
        let web = self.clone();
        let thread = thread::Builder::new().name("plugin web requests".to_owned());
        match thread.spawn(move || web.work()) {
            Ok(_) => queue.threads += 1,
            Err(error) => {
                if let Some((_, reply)) = queue.waiting.pop_back() {
                    reply.send(Err(failed(error)));
                }
            }
        }
    }

    fn work(&self) {
        loop {
            let mut queue = self.0.lock();
            let Some((request, reply)) = queue.waiting.pop_front() else {
                queue.threads -= 1;
                return;
            };
            drop(queue);
            reply.send(fetch(request));
        }
    }
}

fn failed(error: impl ToString) -> HostError {
    HostError::Failed(error.to_string())
}

fn web_address(address: &str, from: Option<&Url>) -> HostResult<Url> {
    let url = match from {
        Some(from) => from.join(address),
        None => Url::parse(address),
    };
    let url = url.map_err(|error| HostError::Invalid(format!("\"{address}\": {error}")))?;
    if matches!(url.scheme(), "http" | "https") {
        Ok(url)
    } else {
        Err(HostError::Invalid(format!(
            "\"{url}\" is not a web address"
        )))
    }
}

fn fetch(request: HttpRequest) -> HostResult<HttpResponse> {
    let deadline = Instant::now() + PATIENCE;
    let mut url = web_address(&request.url, None)?;
    let mut method = Method::from_bytes(request.method.to_ascii_uppercase().as_bytes())
        .map_err(|error| HostError::Invalid(error.to_string()))?;
    let mut headers = request.headers;
    headers.retain(|name, _| !is_one_of(name, &OWN_HEADERS));
    let mut body = request.body;
    for _ in 0..=MAX_REDIRECTS {
        let answer = send(&url, &method, &headers, body.as_deref(), deadline)?;
        let Some(target) = redirect(answer.status(), answer.headers()) else {
            return read(answer);
        };
        let target = web_address(target, Some(&url))?;
        if target.origin() != url.origin() {
            headers.retain(|name, _| !is_one_of(name, &CREDENTIALS));
        }
        let becomes_get = match answer.status() {
            StatusCode::SEE_OTHER => method != Method::HEAD,
            StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND => method == Method::POST,
            _ => false,
        };
        if becomes_get {
            method = Method::GET;
            body = None;
            headers.retain(|name, _| !name.to_ascii_lowercase().starts_with("content-"));
        }
        url = target;
    }
    Err(failed("the server redirected too many times"))
}

fn is_one_of(name: &str, names: &[&str]) -> bool {
    names.iter().any(|other| name.eq_ignore_ascii_case(other))
}

fn redirect(status: StatusCode, headers: &HeaderMap) -> Option<&str> {
    let is_redirect = matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308);
    let target = headers.get(header::LOCATION).filter(|_| is_redirect)?;
    target.to_str().ok()
}

fn send(
    url: &Url,
    method: &Method,
    headers: &BTreeMap<String, String>,
    body: Option<&[u8]>,
    deadline: Instant,
) -> HostResult<http::Response<Body>> {
    let mut builder = http::Request::builder().method(method).uri(url.as_str());
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    let left = deadline.saturating_duration_since(Instant::now());
    let invalid = |error: http::Error| HostError::Invalid(error.to_string());
    let answer = match body {
        Some(body) => {
            let request = builder.body(body).map_err(invalid)?;
            let request = AGENT.configure_request(request);
            AGENT.run(request.timeout_global(Some(left)).build())
        }
        None => {
            let request = builder.body(()).map_err(invalid)?;
            let request = AGENT.configure_request(request);
            AGENT.run(request.timeout_global(Some(left)).build())
        }
    };
    answer.map_err(failed)
}

fn read(answer: http::Response<Body>) -> HostResult<HttpResponse> {
    let mut headers = BTreeMap::new();
    for (name, value) in answer.headers() {
        let value = String::from_utf8_lossy(value.as_bytes());
        headers
            .entry(name.as_str().to_owned())
            .and_modify(|all: &mut String| {
                all.push_str(", ");
                all.push_str(&value);
            })
            .or_insert_with(|| value.into_owned());
    }
    let status = answer.status().as_u16();
    let mut body = Vec::new();
    let mut reader = answer.into_body().into_reader().take(MAX_ANSWER + 1);
    reader.read_to_end(&mut body).map_err(failed)?;
    if body.len() as u64 > MAX_ANSWER {
        return Err(failed("the answer is too large"));
    }
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}
