//! A sync server in memory, for tests. It fails, repeats and reorders on request.
//!
//! It behaves as `packages/sync-api` and its tests show. Where they leave a question open, the
//! answer is a field of [`Rules`], so that a test can try both.

mod accounts;
mod agent_changes;
mod clock;
mod faults;
mod files;
mod history;
mod rooms;
mod shares;
mod sharing;
mod socket;
mod state;
mod teams;
mod templates;
mod vaults;

pub use accounts::AccountChange;
pub use clock::TestClock;
pub use faults::Faults;
pub use socket::Socket;
pub use state::{Recorded, Rules};
pub use teams::PlanLimits;

use std::{
    io::{self, Cursor, Read},
    sync::Arc,
    time::Duration,
};

use parking_lot::Mutex;
use serde_json::{Value, json};
use sync::{Access, PathRule, UserId, VaultId};
use sync_client::{Clock, Method, Request, Response, Transport, TransportError};
use url::Url;

use state::State;

/// Clones share the server.
#[derive(Clone)]
pub struct TestServer(Arc<Mutex<State>>);

pub(crate) struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn json(value: &Value) -> Self {
        Self::bytes(value.to_string().into_bytes())
    }

    fn bytes(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body,
        }
    }

    fn done() -> Self {
        Self {
            status: 204,
            ..Self::bytes(Vec::new())
        }
    }

    fn error(status: u16, code: &str) -> Self {
        Self {
            status,
            ..Self::json(&json!({ "code": code, "error": code.replace('_', " ") }))
        }
    }

    fn header(mut self, name: &str, value: impl ToString) -> Self {
        self.headers.push((name.to_owned(), value.to_string()));
        self
    }
}

/// A request taken apart.
pub(crate) struct Asked<'a> {
    method: Method,
    segments: Vec<String>,
    query: Vec<(String, String)>,
    request: &'a Request,
}

impl Asked<'_> {
    fn query(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }

    fn body(&self) -> Value {
        self.request
            .body
            .as_deref()
            .and_then(|body| serde_json::from_slice(body).ok())
            .unwrap_or_default()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.request.header(name)
    }
}

impl TestServer {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self(Arc::new(Mutex::new(State::new(clock))))
    }

    /// Another server with the same content.
    pub fn fork(&self, clock: Arc<dyn Clock>) -> Self {
        let mut state = self.0.lock().clone();
        state.clock = clock;
        Self(Arc::new(Mutex::new(state)))
    }

    /// Puts back the content of an earlier fork, as when a backup is restored.
    pub fn go_back_to(&self, earlier: &Self) {
        let mut state = earlier.0.lock().clone();
        let mut current = self.0.lock();
        state.clock = current.clock.clone();
        *current = state;
    }

    pub fn set_faults(&self, faults: Faults) {
        self.0.lock().faults = faults;
    }

    /// An agent uses its access to a vault.
    pub fn use_agent_access(&self, id: &str, at: &str) {
        self.set_of_agent(id, "last_used_at", at);
    }

    pub fn set_agent_mode(&self, id: &str, mode: &str) {
        self.set_of_agent(id, "mode", mode);
    }

    fn set_of_agent(&self, id: &str, field: &str, value: &str) {
        let mut state = self.0.lock();
        let mut agents = state
            .vaults
            .values_mut()
            .flat_map(|vault| &mut vault.agents);
        if let Some(access) = agents.find(|access| access["id"] == *id) {
            access[field] = value.into();
        }
    }

    pub fn set_rules(&self, rules: Rules) {
        self.0.lock().rules = rules;
    }

    /// While a device is offline, none of its requests arrives.
    pub fn set_offline(&self, device: &str, is_offline: bool) {
        let offline = &mut self.0.lock().offline;
        offline.retain(|known| known != device);
        if is_offline {
            offline.push(device.to_owned());
        }
    }

    /// Creates an account from before end-to-end encryption.
    pub fn add_plain_account(&self, email: &str, password: &str) -> UserId {
        self.0.lock().add_plain_account(email, password)
    }

    /// Takes the key derivation away, as on a server from before it.
    pub fn forget_prelogin(&self) {
        self.0.lock().rules.has_prelogin = false;
    }

    /// Does what a person does on the page of a browser sign-in. Returns the address that the
    /// browser goes to next, or nothing when the page refuses.
    pub fn browse(&self, page: &str, email: &str, password: &str) -> Option<String> {
        self.0
            .lock()
            .browse(&Url::parse(page).ok()?, email, password)
    }

    pub fn set_plan(&self, email: &str, is_paid: bool) {
        self.0.lock().set_plan(email, is_paid);
    }

    /// Deletes an account as its page in the browser does.
    pub fn delete_account(&self, email: &str) {
        self.0.lock().delete_account(email);
    }

    /// Changes an account as its page in the browser does.
    pub fn change_account(&self, email: &str, change: AccountChange) {
        self.0.lock().change_account(email, change);
    }

    /// Ends every access token now, as time would.
    pub fn expire_access_tokens(&self) {
        self.0.lock().expire_access_tokens();
    }

    pub fn revoke_sessions(&self) {
        self.0.lock().revoke_sessions();
    }

    pub fn set_access(&self, vault: &VaultId, email: &str, access: Access) {
        self.0.lock().set_access(vault, email, access);
    }

    pub fn set_role(&self, vault: &VaultId, email: &str, role: &str) {
        self.0.lock().set_role(vault, email, role);
    }

    /// Lets the server name another access than the one that it goes by.
    pub fn set_listed_access(&self, vault: &VaultId, email: &str, access: Access) {
        self.0.lock().set_listed_access(vault, email, access);
    }

    /// Creates an invitation and returns its id and its link token.
    pub fn invite(
        &self,
        vault: &VaultId,
        email: &str,
        role: &str,
        wrapped_key: &str,
    ) -> (String, String) {
        self.0.lock().invite(vault, email, role, wrapped_key)
    }

    /// The rules of a vault, as the server keeps them.
    pub fn path_rules(&self, vault: &VaultId) -> Vec<PathRule> {
        self.0.lock().path_rules(vault)
    }

    /// Gives an account another key, which closes its vaults until someone shares their keys again.
    pub fn replace_public_key(&self, email: &str, key: &str) {
        self.0.lock().replace_public_key(email, key);
    }

    /// Forgets the older half of the change feed.
    pub fn drop_old_events(&self, vault: &VaultId) {
        self.0.lock().drop_old_events(vault);
    }

    /// Removes every event and does not tell, as while a cleanup runs.
    pub fn lose_events(&self, vault: &VaultId) {
        self.0.lock().lose_events(vault);
    }

    /// Loses the text of a file, but still lists it.
    pub fn lose_content(&self, vault: &VaultId, path: &str) {
        self.0.lock().lose_content(vault, path);
    }

    /// Removes the old versions and the deleted files of every vault, as their owners can.
    pub fn clean_all_history(&self) {
        self.0.lock().clean_all_history();
    }

    /// The current files of a vault, still encrypted.
    pub fn files(&self, vault: &VaultId) -> Vec<(String, Vec<u8>)> {
        self.0.lock().live_files(vault)
    }

    /// The page that everyone gets who has the address of a public link, still encrypted.
    pub fn page(&self, url: &str) -> Option<Vec<u8>> {
        self.0.lock().page(url)
    }

    /// Gives a public link another key, such as one of a later version of the app.
    pub fn set_share_key(&self, id: &str, wrapped_key: &str) {
        self.0.lock().set_share_key(id, wrapped_key);
    }

    /// Puts a template in the marketplace, or behind a link when it is not `listed`.
    pub fn publish_template(&self, slug: &str, fields: &Value, content: &[u8], listed: bool) {
        self.0
            .lock()
            .publish_template(slug, fields, content, listed);
    }

    /// Puts a content of the server in the place of a shared template, not encrypted.
    pub fn replace_template(&self, id: &str, content: &[u8]) {
        self.0.lock().replace_template(id, content);
    }

    /// Every version of every file that the server ever got, still encrypted.
    pub fn all_versions(&self, vault: &VaultId) -> Vec<(String, Vec<u8>)> {
        self.0.lock().all_versions(vault)
    }

    /// The requests so far, without the ones lost on the way.
    pub fn requests(&self) -> Vec<Recorded> {
        self.0.lock().requests.clone()
    }

    pub fn forget_requests(&self) {
        self.0.lock().requests.clear();
    }

    /// Whether the text appears in anything the server ever received or stores.
    pub fn has_seen(&self, text: &str) -> bool {
        self.0.lock().has_seen(text.as_bytes())
    }

    fn answer(&self, request: &Request) -> Result<Response, TransportError> {
        let mut state = self.0.lock();
        let device = request.header("X-Device-ID").unwrap_or_default().to_owned();
        if state.offline.contains(&device) {
            return Err(TransportError::Failed(
                "the network is unreachable".to_owned(),
            ));
        }
        let url =
            Url::parse(&request.url).map_err(|error| TransportError::Failed(error.to_string()))?;
        let decoded = |segment: &str| {
            url::form_urlencoded::parse(segment.replace('+', "%2B").as_bytes())
                .next()
                .map(|(text, _)| text.into_owned())
                .unwrap_or_default()
        };
        let asked = Asked {
            method: request.method,
            segments: url
                .path_segments()
                .map(|segments| segments.map(decoded).collect())
                .unwrap_or_default(),
            query: url.query_pairs().into_owned().collect(),
            request,
        };

        let is_change = request.method != Method::Get;
        if state.faults.happens(|faults| faults.refuse) {
            return Err(TransportError::Failed(
                "the connection was refused".to_owned(),
            ));
        }
        if state.faults.happens(|faults| faults.busy) {
            return Ok(Answer::error(503, "server_busy")
                .header("Retry-After", 2)
                .into_response(None));
        }
        state.record(request);
        if state.faults.happens(|faults| faults.clean) {
            state.clean_all_history();
        }
        let mut answer = state.route(&asked);
        if is_change && state.faults.happens(|faults| faults.repeat) {
            answer = state.route(&asked);
        }
        if state.faults.happens(|faults| faults.lose) {
            return Err(TransportError::Failed(
                "the connection was closed".to_owned(),
            ));
        }
        let cut = (state.faults.happens(|faults| faults.cut) && !answer.body.is_empty())
            .then(|| state.faults.below(answer.body.len()));
        Ok(answer.into_response(cut))
    }
}

impl Transport for TestServer {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        self.answer(&request)
    }
}

impl Answer {
    fn into_response(mut self, cut: Option<usize>) -> Response {
        let body: Box<dyn Read + Send> = match cut {
            None => Box::new(Cursor::new(self.body)),
            Some(len) => {
                self.body.truncate(len);
                Box::new(Cursor::new(self.body).chain(ClosedConnection))
            }
        };
        Response {
            status: self.status,
            headers: self.headers,
            body,
        }
    }
}

struct ClosedConnection;

impl Read for ClosedConnection {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::ConnectionReset.into())
    }
}

/// How long an access token is accepted.
pub(crate) const TOKEN_LIFE: Duration = Duration::from_secs(15 * 60);
