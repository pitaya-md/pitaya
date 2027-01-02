use language::tr;
use std::{
    io::{self, Read},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use jiff::fmt::rfc2822;
use parking_lot::Mutex;
use serde::Serialize;
use sync::{
    DeviceId, UserId,
    wire::{Capabilities, ServerError, WireError},
};
use url::form_urlencoded;
use zeroize::Zeroizing;

use crate::{
    Clock, Error, Method, Request, Response, Result, ServerUrl, Transport, TransportError,
    session::{DeletedAccount, Session, Stored, expires_soon, seconds_ahead},
    slot::AccountSlot,
};
use secrets::{Secret, SecretStore};

const TIMEOUT: Duration = Duration::from_secs(30);
const ATTEMPTS: u32 = 3;
const FIRST_WAIT: Duration = Duration::from_millis(500);
/// A longer wait is left to the caller, who can do something else meanwhile.
const LONGEST_WAIT: Duration = Duration::from_secs(3);
pub(crate) const MAX_JSON: u64 = 128 * 1024 * 1024;
const MAX_ERROR: u64 = 64 * 1024;
const BODY_CAPACITY: usize = 4 * 1024;

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    /// How the person recognizes this device in the list of devices.
    pub name: String,
    /// Such as `macos` or `ios`.
    pub kind: String,
}

#[derive(Clone)]
pub struct ClientOptions {
    pub server: ServerUrl,
    pub device: DeviceInfo,
    pub transport: Arc<dyn Transport>,
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
}

/// A connection to one server for one account. Clones share the session.
#[derive(Clone)]
pub struct Client {
    shared: Arc<Shared>,
    /// Set when the client is of use for this person only, whoever is signed in later.
    person: Option<UserId>,
}

struct Shared {
    options: ClientOptions,
    slot: AccountSlot,
    /// Whether an agent uses this client. Its secret stays the same and stands in the place of the
    /// refresh token.
    is_agent: bool,
    stored: Mutex<Option<Stored>>,
    /// Held while the session is renewed or replaced, so that a token is renewed only once.
    renewal: Mutex<()>,
    is_closing: AtomicBool,
    /// Whether the last request got no answer.
    is_offline: AtomicBool,
    /// How many seconds the clock of this computer is ahead of the server. With a wrong clock, every
    /// new token would look like one that has ended.
    ahead: Mutex<f64>,
}

/// A request without what is the same in all requests.
pub(crate) struct Call {
    pub method: Method,
    pub path: String,
    pub headers: Vec<(&'static str, Zeroizing<String>)>,
    pub body: Option<Zeroizing<Vec<u8>>>,
    /// Whether sending it twice has the same effect as sending it once.
    pub is_repeatable: bool,
    pub needs_session: bool,
    /// Whether the server learns which device asks.
    pub names_device: bool,
    pub timeout: Duration,
}

impl Call {
    pub fn new(method: Method, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            headers: Vec::new(),
            body: None,
            is_repeatable: method == Method::Get,
            needs_session: true,
            names_device: true,
            timeout: TIMEOUT,
        }
    }

    pub fn json(mut self, body: &impl Serialize) -> Self {
        let mut bytes = Zeroizing::new(Vec::with_capacity(BODY_CAPACITY));
        if let Err(error) = serde_json::to_writer(&mut *bytes, body) {
            unreachable!("request bodies have string keys: {error}");
        }
        self.body = Some(bytes);
        self.header("Content-Type", "application/json")
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, Zeroizing::new(value.into())));
        self
    }

    pub fn repeatable(mut self) -> Self {
        self.is_repeatable = true;
        self
    }

    pub fn without_session(mut self) -> Self {
        self.needs_session = false;
        self
    }

    /// For what everyone may read. It works without the keychain, and the server does not learn who
    /// asks.
    pub fn anonymous(mut self) -> Self {
        self.needs_session = false;
        self.names_device = false;
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl Client {
    pub fn new(options: ClientOptions) -> Self {
        Self::with_slot(options, AccountSlot::First)
    }

    pub fn with_slot(options: ClientOptions, slot: AccountSlot) -> Self {
        Self::build(options, slot, false)
    }

    pub(crate) fn for_agent(options: ClientOptions) -> Self {
        Self::build(options, AccountSlot::New, true)
    }

    fn build(options: ClientOptions, slot: AccountSlot, is_agent: bool) -> Self {
        Self {
            shared: Arc::new(Shared {
                options,
                slot,
                is_agent,
                stored: Mutex::new(None),
                renewal: Mutex::new(()),
                is_closing: AtomicBool::new(false),
                is_offline: AtomicBool::new(false),
                ahead: Mutex::new(0.),
            }),
            person: None,
        }
    }

    /// The same client, but signed out for whoever is not this person.
    pub fn only_for(&self, person: UserId) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            person: Some(person),
        }
    }

    pub fn slot(&self) -> &AccountSlot {
        &self.shared.slot
    }

    pub(crate) fn options(&self) -> &ClientOptions {
        &self.shared.options
    }

    /// Reads the keychain again, after another client put a session into this slot.
    pub fn read_again(&self) {
        self.exclusively(|| *self.shared.stored.lock() = None);
    }

    pub(crate) fn is_for(&self, session: &Session) -> bool {
        let mut person = self.person.iter();
        person.all(|person| *person == session.user_id)
    }

    pub fn server(&self) -> &ServerUrl {
        &self.shared.options.server
    }

    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.shared.options.clock
    }

    pub fn device_id(&self) -> Result<DeviceId> {
        self.with_stored(|stored| stored.device_id.clone())
    }

    pub fn capabilities(&self) -> Result<Capabilities> {
        let call = Call::new(Method::Get, "/meta/v1/capabilities").without_session();
        match Capabilities::parse(&self.read(call)?) {
            Err(WireError::ServerTooOld) => Err(Error::ServerTooOld),
            Err(WireError::AppTooOld) => Err(Error::AppTooOld),
            parsed => Ok(parsed?),
        }
    }

    pub(crate) fn device(&self) -> &DeviceInfo {
        &self.shared.options.device
    }

    pub(crate) fn with_stored<T>(&self, read: impl FnOnce(&Stored) -> T) -> Result<T> {
        let mut stored = self.shared.stored.lock();
        if let Some(stored) = &*stored {
            return Ok(read(stored));
        }
        let loaded = match self.slot().entry(self.server()) {
            Some(entry) => Stored::load(&*self.shared.options.secrets, &entry)?,
            None => Stored::new(),
        };
        Ok(read(stored.insert(loaded)))
    }

    /// The change counts even when the keychain refuses it, because a renewed token replaces one
    /// that the server no longer accepts.
    pub(crate) fn update_stored(&self, update: impl FnOnce(&mut Stored)) -> Result<()> {
        let mut changed = self.with_stored(Stored::clone)?;
        update(&mut changed);
        let mut stored = self.shared.stored.lock();
        let saved = match self.slot().entry(self.server()) {
            Some(entry) => changed.save(&*self.shared.options.secrets, &entry),
            None => Ok(()),
        };
        *stored = Some(changed);
        saved
    }

    /// Runs `change` while no other thread renews or replaces the session.
    pub(crate) fn exclusively<T>(&self, change: impl FnOnce() -> T) -> T {
        let _turn = self.shared.renewal.lock();
        change()
    }

    /// Keeps the session for the next start. The server forgets a token as soon as it renews it, so
    /// this waits for a renewal that runs, and no other starts. Without a connection it does not
    /// wait.
    pub fn close(&self, longest_wait: Duration) {
        self.shared.is_closing.store(true, Ordering::SeqCst);
        if self.shared.is_offline.load(Ordering::SeqCst) {
            return;
        }
        if self.shared.renewal.try_lock_for(longest_wait).is_none() {
            log::warn!("the app closes before the server renewed the session");
        }
    }

    pub(crate) fn session(&self) -> Result<Session> {
        self.with_stored(|stored| stored.session.clone())?
            .filter(|session| self.is_for(session))
            .ok_or(Error::SignedOut)
    }

    /// For a request that something else sends in the name of the account.
    pub fn access_token(&self) -> Result<Secret> {
        let session = self.session()?;
        let ahead = *self.shared.ahead.lock();
        if !expires_soon(&session.access_token, self.clock().now(), ahead) {
            return Ok(session.access_token);
        }
        match self.renew(&session.access_token) {
            Err(error) if error.is_temporary() => Ok(session.access_token),
            renewed => renewed,
        }
    }

    /// Replaces `stale` with a new access token. Threads that ask at the same time share one
    /// renewal.
    pub fn renew(&self, stale: &Secret) -> Result<Secret> {
        self.exclusively(|| {
            let session = self.session()?;
            if session.access_token != *stale {
                return Ok(session.access_token);
            }
            if self.shared.is_closing.load(Ordering::SeqCst) {
                return Err(Error::Closing);
            }
            let answer = match self.shared.is_agent {
                true => self.exchange_agent_secret(&session.refresh_token),
                false => self.exchange_refresh_token(&session.refresh_token),
            };
            let answer = match answer {
                Err(error @ (Error::SignedOut | Error::AccountDeleted | Error::NoAccess(_))) => {
                    self.update_stored(|stored| {
                        let Some(Session { user_id, email, .. }) = stored.session.take() else {
                            return;
                        };
                        match error {
                            Error::AccountDeleted => {
                                stored.deleted_account = Some(DeletedAccount { user_id, email });
                            }
                            _ if error.code() == Some("device_revoked") => {
                                stored.removed_from = Some(email);
                            }
                            _ => {}
                        }
                    })?;
                    return Err(Error::SignedOut);
                }
                answer => answer?,
            };
            let tokens = Tokens::parse(&answer)?;
            let access_token = tokens.access_token.clone();
            *self.shared.ahead.lock() = seconds_ahead(&access_token, self.clock().now());
            let saved = self.update_stored(|stored| {
                if let Some(session) = &mut stored.session {
                    session.access_token = tokens.access_token;
                    if let Some(refresh_token) = tokens.refresh_token {
                        session.refresh_token = refresh_token;
                    }
                }
            });
            if let Err(error) = saved {
                log::warn!("the renewed session ends with this process: {error}");
            }
            Ok(access_token)
        })
    }

    fn exchange_refresh_token(&self, refresh_token: &Secret) -> Result<Zeroizing<Vec<u8>>> {
        #[derive(Serialize)]
        struct Body<'a> {
            refresh_token: &'a Secret,
        }
        self.read(
            Call::new(Method::Post, "/auth/v1/token/refresh")
                .without_session()
                .json(&Body { refresh_token }),
        )
    }

    pub(crate) fn exchange_agent_secret(&self, auth: &Secret) -> Result<Zeroizing<Vec<u8>>> {
        #[derive(Serialize)]
        struct Body<'a> {
            id: &'a str,
            auth: &'a Secret,
        }
        let id = self.device_id()?;
        self.read(
            Call::new(Method::Post, "/auth/v1/agent-token")
                .without_session()
                .repeatable()
                .json(&Body {
                    id: id.as_str(),
                    auth,
                }),
        )
    }

    /// Sends a request and returns the answer when its status is a success. The body may still end
    /// early.
    pub(crate) fn send(&self, call: &Call) -> Result<Response> {
        let mut wait = FIRST_WAIT;
        for attempt in 1.. {
            let error = match self.send_once(call) {
                Err(error) if error.is_temporary() => error,
                other => return other,
            };
            let asked = match error {
                Error::Busy { retry_after } => retry_after,
                _ => wait,
            };
            let can_repeat = call.is_repeatable || matches!(error, Error::Busy { .. });
            if !can_repeat || attempt == ATTEMPTS || asked > LONGEST_WAIT {
                return Err(error);
            }
            self.clock().sleep(asked);
            wait *= 2;
        }
        unreachable!("the last attempt returns")
    }

    fn send_once(&self, call: &Call) -> Result<Response> {
        if !call.needs_session {
            return self.exchange(call, None);
        }
        let token = self.access_token()?;
        match self.exchange(call, Some(&token)) {
            Err(Error::SignedOut) => {
                let renewed = self.renew(&token)?;
                self.exchange(call, Some(&renewed))
            }
            answer => answer,
        }
    }

    fn exchange(&self, call: &Call, token: Option<&Secret>) -> Result<Response> {
        let mut headers = call.headers.clone();
        if call.names_device {
            let id = Zeroizing::new(self.device_id()?.as_str().to_owned());
            headers.push(("X-Device-ID", id));
        }
        if let Some(token) = token {
            let value = Zeroizing::new(["Bearer ", token.expose()].concat());
            headers.push(("Authorization", value));
        }
        let answer = self.shared.options.transport.send(Request {
            method: call.method,
            url: format!("{}{}", self.server(), call.path),
            headers,
            body: call.body.clone(),
            timeout: call.timeout,
        });
        self.shared
            .is_offline
            .store(answer.is_err(), Ordering::SeqCst);
        let response = answer?;
        if (200..300).contains(&response.status) {
            return match response.is_web_page() {
                true => Err(Error::NotFromServer {
                    status: response.status,
                }),
                false => Ok(response),
            };
        }
        let retry_after = response
            .header("Retry-After")
            .and_then(|value| parse_retry_after(value, self.clock().now()));
        let status = response.status;
        let body = read_up_to(response.body, MAX_ERROR).unwrap_or_default();
        Err(Error::from_status(
            ServerError::parse(status, &body),
            retry_after,
        ))
    }

    /// Sends a request and reads the whole answer. A repeatable request is sent again when the
    /// answer ends early.
    pub(crate) fn read(&self, call: Call) -> Result<Zeroizing<Vec<u8>>> {
        self.read_within(MAX_JSON, call)
    }

    /// The same for an answer that has no reason to be longer than `max`.
    pub(crate) fn read_within(&self, max: u64, call: Call) -> Result<Zeroizing<Vec<u8>>> {
        let mut attempt = 1;
        loop {
            let response = self.send(&call)?;
            match read_up_to(Box::new(response.body.take(max + 1)), max + 1) {
                Ok(body) if body.len() as u64 > max => return Err(Error::AnswerTooLong),
                Err(_) if call.is_repeatable && attempt < ATTEMPTS => attempt += 1,
                body => return Ok(Zeroizing::new(body?)),
            }
        }
    }

    pub(crate) fn run(&self, call: Call) -> Result<()> {
        self.send(&call).map(drop)
    }
}

pub(crate) struct Tokens {
    pub access_token: Secret,
    pub refresh_token: Option<Secret>,
}

impl Tokens {
    pub fn parse(json: &[u8]) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct Raw {
            access_token: Secret,
            #[serde(default)]
            refresh_token: Option<Secret>,
        }
        let raw: Raw = parse_json(json)?;
        Ok(Self {
            access_token: raw.access_token,
            refresh_token: raw.refresh_token.filter(|token| !token.expose().is_empty()),
        })
    }
}

pub(crate) fn parse_json<T: serde::de::DeserializeOwned>(json: &[u8]) -> Result<T> {
    serde_json::from_slice(json).map_err(|error| Error::Unexpected(error.into()))
}

/// Reads a body to its end. A body that is cut short or too long is an error.
pub(crate) fn read_up_to(body: Box<dyn Read + Send>, max: u64) -> Result<Vec<u8>, TransportError> {
    let mut bytes = Vec::new();
    let failed = |error: io::Error| TransportError::Failed(error.to_string());
    let read = body.take(max + 1).read_to_end(&mut bytes).map_err(failed)?;
    if read as u64 > max {
        return Err(TransportError::Failed(tr!("the answer is too long").into()));
    }
    Ok(bytes)
}

fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    if let Ok(seconds) = value.trim().parse() {
        return Some(Duration::from_secs(seconds));
    }
    let date = rfc2822::parse(value).ok()?;
    let until = SystemTime::from(date.timestamp());
    Some(until.duration_since(now).unwrap_or_default())
}

/// One segment of a path, as `encodeURIComponent` writes it.
pub(crate) fn segment(text: &str) -> String {
    const KEPT: &[u8] = b"-_.!~*'()";
    let mut encoded = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || KEPT.contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub(crate) fn with_query<'a>(
    path: &str,
    parameters: impl IntoIterator<Item = (&'a str, Option<String>)>,
) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    for (name, value) in parameters {
        if let Some(value) = value {
            query.append_pair(name, &value);
        }
    }
    let query = query.finish();
    if query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{query}")
    }
}
