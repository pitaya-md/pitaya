use language::tr;
use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

use parking_lot::Mutex;
use secrets::{Secret, SecretError, SecretStore};
use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    Credential, CredentialError, SignIn, SignInError, Who,
    id_token::Keys,
    web::{Reply, Web},
};

/// The client of an account that signs in for the first time. OpenAI answers with one of its own.
pub(crate) const NEW_CLIENT: &str = "dynamic_agent_client";
/// The permission to use the plan of the person.
pub(crate) const PLAN: &str = "chatgpt.tokens.use.direct";
pub(crate) const RESOURCE: &str = "https://api.openai.com/v1";
const ISSUER: &str = "https://auth.openai.com";
const ENTRY: &str = "chatgpt";
const LONGEST_SILENCE: Duration = Duration::from_secs(30);
const LONGEST_REPLY: u64 = 256 * 1024;
/// A token this close to its end is renewed before it is used.
const RENEW_BEFORE: Duration = Duration::from_secs(60);
const REVOKE_AGAIN_AFTER: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];

/// The ChatGPT account of the person, whose plan pays for what they ask. Every method blocks, but for
/// [`close`](Self::close) only on the keychain when it says nothing else.
///
/// The keychain has the token that renews the others, and nothing else that opens the account. The
/// rest is only in memory: it lasts an hour, and Windows keeps no longer entries.
pub struct ChatGpt {
    web: Web,
    issuer: Url,
    secrets: Arc<dyn SecretStore>,
    state: Mutex<Option<State>>,
    /// Held while the tokens are renewed or replaced, because each renewal ends the token before.
    renewal: Mutex<()>,
    is_closing: AtomicBool,
    /// Whether the last request got no answer.
    is_offline: AtomicBool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub email: Option<String>,
    /// The keychain did not take the account, so it ends with the app.
    pub ends_with_the_app: bool,
}

/// What is left of an account after a sign-out. The app stopped using it in every case.
#[derive(Debug, thiserror::Error)]
pub enum SignOutError {
    /// It would be there again at the next start.
    #[error(
        "{}",
        tr!("the account is still in the keychain of this computer: {error}", error = .0)
    )]
    StillKept(SecretError),
    #[error(
        "{}", tr!("the account is gone from this computer, but OpenAI did not confirm it. You \
                   can disconnect Pitaya in the settings of ChatGPT"))]
    NotRevoked,
}

#[derive(Clone)]
struct State {
    stored: Stored,
    is_kept: bool,
    access: Option<Access>,
}

/// The entry in the keychain.
#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    /// Names this computer for OpenAI, and says nothing about it.
    host: String,
    /// Stays after the person signed out, as OpenAI asks, so that Pitaya is not many times in the
    /// settings of ChatGPT. It opens nothing.
    registration: Option<Registration>,
    session: Option<Session>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Registration {
    pub client: String,
    pub subject: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    refresh_token: Secret,
    email: Option<String>,
}

#[derive(Clone)]
struct Access {
    token: Secret,
    ends: SystemTime,
}

#[derive(Deserialize)]
pub(crate) struct Tokens {
    access_token: Secret,
    refresh_token: Option<Secret>,
    pub id_token: Option<Secret>,
    expires_in: u64,
    #[serde(default)]
    pub scope: String,
}

#[derive(Debug)]
pub(crate) enum TokenError {
    Unreachable(String),
    /// The word for it that OpenAI uses.
    Refused(String),
}

impl Stored {
    fn new() -> Self {
        Self {
            host: Uuid::new_v4().urn().to_string(),
            registration: None,
            session: None,
        }
    }
}

impl Access {
    fn of(tokens: &Tokens) -> Self {
        Self {
            token: tokens.access_token.clone(),
            ends: SystemTime::now() + Duration::from_secs(tokens.expires_in),
        }
    }

    fn is_good(&self) -> bool {
        SystemTime::now() + RENEW_BEFORE < self.ends
    }
}

impl ChatGpt {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        // The address is a constant.
        #[expect(clippy::expect_used, reason = "a constant address")]
        let issuer = Url::parse(ISSUER).expect("a valid address");
        Self::at(issuer, secrets)
    }

    /// Another server that speaks the same, for tests.
    pub fn at(issuer: Url, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            web: Web::new(issuer.as_str().trim_end_matches('/'), LONGEST_SILENCE),
            issuer,
            secrets,
            state: Mutex::new(None),
            renewal: Mutex::new(()),
            is_closing: AtomicBool::new(false),
            is_offline: AtomicBool::new(false),
        }
    }

    /// Who is signed in, as far as this computer knows. Asks nobody but the keychain.
    pub fn account(&self) -> Result<Option<Account>, SecretError> {
        let state = self.state()?;
        Ok(state.stored.session.map(|session| Account {
            email: session.email,
            ends_with_the_app: !state.is_kept,
        }))
    }

    /// Begins to wait for the person, whose browser has to open [`SignIn::page`]. For another account,
    /// [`sign_out`](Self::sign_out) comes first, or OpenAI keeps the one before connected.
    pub fn sign_in(self: &Arc<Self>, who: Who) -> Result<SignIn, SignInError> {
        // A renewal that runs would lose its token to the state read here.
        let renewal = self.renewal.lock();
        let stored = match self.state() {
            Ok(state) => {
                let stored = state.stored.clone();
                if stored.registration.is_none() {
                    // The host has to be the same if the person signs in and the app ends before it
                    // hears of it.
                    self.keep(state).ok();
                }
                stored
            }
            // An account may be there, so nothing is written before another one takes its place.
            Err(error) => {
                log::error!("the ChatGPT account cannot be read: {error}");
                Stored::new()
            }
        };
        drop(renewal);
        let registration = stored.registration.filter(|_| who == Who::Same);
        SignIn::begin(self.clone(), stored.host, registration)
    }

    /// The account is gone from this computer whatever OpenAI says.
    pub fn sign_out(&self) -> Result<(), SignOutError> {
        let _renewal = self.renewal.lock();
        let mut state = self.state().map_err(SignOutError::StillKept)?;
        let session = state.stored.session.take();
        state.access = None;
        let client = state.stored.registration.clone();
        let kept = self.keep(state);
        let (Some(session), Some(client)) = (session, client) else {
            return kept.map_err(SignOutError::StillKept);
        };
        let revoked = self.revoke(&client.client, &session.refresh_token);
        kept.map_err(SignOutError::StillKept)?;
        revoked
    }

    /// Keeps the account for the next start. OpenAI forgets a token as soon as it renews it, so this
    /// waits for a renewal that runs, and no other starts. Without a connection it does not wait.
    pub fn close(&self, longest_wait: Duration) {
        self.is_closing.store(true, Ordering::SeqCst);
        if self.is_offline.load(Ordering::SeqCst) {
            return;
        }
        if self.renewal.try_lock_for(longest_wait).is_none() {
            log::warn!("the app closes before OpenAI renewed the ChatGPT account");
        }
    }

    pub(crate) fn issuer(&self) -> &str {
        self.issuer.as_str().trim_end_matches('/')
    }

    pub(crate) fn authorization_page(&self) -> Url {
        let mut page = self.issuer.clone();
        page.set_path("/api/accounts/authorize");
        page
    }

    pub(crate) fn keys(&self) -> Result<Keys, SignInError> {
        let reply = self.web.get_public("/.well-known/jwks.json");
        let reply = reply.map_err(|error| SignInError::Unreachable(error.to_string()))?;
        serde_json::from_slice(&read(reply).1)
            .map_err(|_| SignInError::Refused("jwks_uri".to_owned()))
    }

    pub(crate) fn tokens(&self, fields: &[(&str, &str)]) -> Result<Tokens, TokenError> {
        let reply = self.web.post_form("/api/accounts/oauth/token", fields);
        self.is_offline.store(reply.is_err(), Ordering::SeqCst);
        let reply = reply.map_err(|error| TokenError::Unreachable(error.to_string()))?;
        let (status, text) = read(reply);
        if status == 200 {
            return serde_json::from_slice(&text)
                .map_err(|_| TokenError::Unreachable(tr!("its answer is not complete").into()));
        }
        match refusal(&text) {
            Some(code) if (400..500).contains(&status) && status != 429 => {
                Err(TokenError::Refused(code))
            }
            _ => Err(TokenError::Unreachable(tr!(
                "it answered with the status {status}"
            ))),
        }
    }

    /// A person signed in, with a token that was checked.
    pub(crate) fn accept(
        &self,
        host: String,
        registration: Registration,
        email: Option<String>,
        tokens: Tokens,
    ) -> Result<(), SignInError> {
        let _renewal = self.renewal.lock();
        let access = Access::of(&tokens);
        let refresh_token = tokens
            .refresh_token
            .ok_or_else(|| SignInError::Refused("no refresh_token".to_owned()))?;
        let kept = self.keep(State {
            stored: Stored {
                host,
                registration: Some(registration),
                session: Some(Session {
                    refresh_token,
                    email,
                }),
            },
            is_kept: false,
            access: Some(access),
        });
        if let Err(error) = kept {
            log::error!("an old ChatGPT account may still be in the keychain: {error}");
        }
        Ok(())
    }

    /// The next sign-in is one for a new account.
    pub(crate) fn forget_registration(&self) {
        let _renewal = self.renewal.lock();
        if let Ok(mut state) = self.state()
            && state.stored.session.is_none()
        {
            state.stored.registration = None;
            self.keep(state).ok();
        }
    }

    /// Tokens of a sign-in that did not count.
    pub(crate) fn give_back(&self, client: &str, tokens: &Tokens) {
        if let Some(token) = &tokens.refresh_token
            && self.revoke(client, token).is_err()
        {
            log::warn!("OpenAI did not confirm the end of a sign-in that did not count");
        }
    }

    fn state(&self) -> Result<State, SecretError> {
        let mut state = self.state.lock();
        if let Some(state) = &*state {
            return Ok(state.clone());
        }
        let entry = self.secrets.get(ENTRY)?;
        let stored = entry.and_then(|entry| serde_json::from_slice(&entry).ok());
        let loaded = State {
            stored: stored.unwrap_or_else(Stored::new),
            is_kept: true,
            access: None,
        };
        Ok(state.insert(loaded).clone())
    }

    /// In the keychain, or only in memory when it refuses. Fails when the keychain still has what was
    /// there before.
    fn keep(&self, mut state: State) -> Result<(), SecretError> {
        let mut current = self.state.lock();
        let kept = serde_json::to_vec(&state.stored)
            .map_err(|error| SecretError(error.to_string()))
            .and_then(|entry| self.secrets.set(ENTRY, &Zeroizing::new(entry)));
        state.is_kept = kept.is_ok();
        *current = Some(state);
        kept.or_else(|error| {
            log::error!("the ChatGPT account cannot be kept: {error}");
            // What is there holds a token that no longer works, or one of a person who signed out.
            self.secrets.delete(ENTRY)
        })
    }

    fn revoke(&self, client: &str, token: &Secret) -> Result<(), SignOutError> {
        let fields = [
            ("token", token.expose()),
            ("token_type_hint", "refresh_token"),
            ("client_id", client),
        ];
        let revoke = || {
            let reply = self.web.post_form("/api/accounts/oauth/revoke", &fields);
            reply.is_ok_and(|reply| reply.status == 200)
        };
        let is_revoked = revoke()
            || REVOKE_AGAIN_AFTER.into_iter().any(|wait| {
                thread::sleep(wait);
                revoke()
            });
        is_revoked.then_some(()).ok_or(SignOutError::NotRevoked)
    }

    /// The token to use, renewed if it ended or if it is the one that was `refused`.
    fn access(&self, refused: Option<&Secret>) -> Result<Secret, CredentialError> {
        let good = |state: &State| {
            let access = state.access.as_ref();
            let access = access.filter(|access| access.is_good() && Some(&access.token) != refused);
            access.map(|access| access.token.clone())
        };
        let state = || {
            self.state().map_err(|error| {
                log::error!("the ChatGPT account cannot be read: {error}");
                CredentialError::Unreadable
            })
        };
        if let Some(token) = good(&state()?) {
            return Ok(token);
        }
        let _renewal = self.renewal.lock();
        // Another thread may have renewed it in the meantime.
        let mut state = state()?;
        if let Some(token) = good(&state) {
            return Ok(token);
        }
        let (Some(session), Some(registration)) =
            (&mut state.stored.session, &state.stored.registration)
        else {
            return Err(CredentialError::SignedOut);
        };
        if self.is_closing.load(Ordering::SeqCst) {
            return Err(CredentialError::Unreachable);
        }
        let tokens = self.tokens(&[
            ("grant_type", "refresh_token"),
            ("client_id", &registration.client),
            ("refresh_token", session.refresh_token.expose()),
            ("resource", RESOURCE),
        ]);
        match tokens {
            Ok(tokens) => {
                let access = Access::of(&tokens);
                if let Some(next) = tokens.refresh_token {
                    session.refresh_token = next;
                }
                let token = access.token.clone();
                state.access = Some(access);
                self.keep(state).ok();
                Ok(token)
            }
            Err(TokenError::Refused(code)) if ends_the_session(&code) => {
                state.stored.session = None;
                state.access = None;
                self.keep(state).ok();
                Err(CredentialError::SignedOut)
            }
            Err(TokenError::Refused(code)) => {
                log::error!("OpenAI did not renew the ChatGPT account: {code}");
                Err(CredentialError::Unreachable)
            }
            Err(TokenError::Unreachable(_)) => Err(CredentialError::Unreachable),
        }
    }
}

impl Credential for ChatGpt {
    fn token(&self) -> Result<Secret, CredentialError> {
        self.access(None)
    }

    fn renew(&self, refused: &Secret) -> Result<Secret, CredentialError> {
        self.access(Some(refused))
    }
}

fn ends_the_session(code: &str) -> bool {
    [
        "invalid_grant",
        "invalid_refresh_token",
        "refresh_token_expired",
        "refresh_token_invalidated",
        "refresh_token_reused",
        "token_expired",
    ]
    .contains(&code)
}

fn read(reply: Reply) -> (u16, Zeroizing<Vec<u8>>) {
    let mut text = Zeroizing::new(Vec::new());
    // What is cut is not JSON, which the callers see.
    if reply
        .body
        .take(LONGEST_REPLY)
        .read_to_end(&mut text)
        .is_err()
    {
        text.clear();
    }
    (reply.status, text)
}

/// Only the code: a message could repeat what was sent.
fn refusal(text: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Error {
        Code(String),
        Object { code: String },
    }
    #[derive(Deserialize)]
    struct Body {
        error: Error,
    }
    let body: Body = serde_json::from_slice(text).ok()?;
    let (Error::Code(code) | Error::Object { code }) = body.error;
    let is_code = code.len() < 64
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    is_code.then_some(code)
}
