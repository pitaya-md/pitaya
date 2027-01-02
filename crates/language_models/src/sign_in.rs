use language::tr;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use base64ct::{Base64UrlUnpadded, Encoding};
use secrets::Secret;
use sha2::{Digest, Sha256};
use url::{Url, form_urlencoded};

use crate::{
    ChatGpt,
    chat_gpt::{NEW_CLIENT, PLAN, RESOURCE, Registration, TokenError, Tokens},
    id_token::Expected,
};

const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// The name under which the person finds Pitaya in the settings of ChatGPT.
const NAME: &str = "Pitaya";
const RETURN: &str = "/auth/callback";
const LONGEST_WAIT: Duration = Duration::from_secs(600);
/// Browsers open connections that they may never use.
const TIME_TO_SPEAK: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
const LONGEST_REQUEST: u64 = 16 * 1024;

/// Which account the person wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// The one of this computer before, if there was any.
    Same,
    Another,
}

#[derive(Debug, thiserror::Error)]
pub enum SignInError {
    #[error("{}", tr!("the sign-in was stopped"))]
    Cancelled,
    #[error("{}", tr!("nobody signed in for a while, so Pitaya stopped waiting"))]
    TooSlow,
    #[error("{}", tr!("ChatGPT did not get your permission"))]
    Declined,
    #[error("{}", tr!("Pitaya needs the permission to use your ChatGPT plan"))]
    NoPlan,
    #[error("{}", tr!("this is another account than before. Try again to use it"))]
    OtherAccount,
    #[error("{}", tr!("OpenAI cannot be reached: {reason}", reason = .0))]
    Unreachable(String),
    /// The word for it that OpenAI uses.
    #[error("{}", tr!("OpenAI did not accept the sign-in: {reason}", reason = .0))]
    Refused(String),
    #[error("{}", tr!("Pitaya cannot wait for the answer of the browser: {error}", error = .0))]
    Io(#[from] io::Error),
}

/// A sign-in that waits for the person in their browser. The password never gets here.
pub struct SignIn {
    account: Arc<ChatGpt>,
    host: String,
    listener: TcpListener,
    redirect: String,
    page: Url,
    /// Nothing for the first time of an account.
    registration: Option<Registration>,
    state: Secret,
    nonce: Secret,
    verifier: Secret,
}

fn random() -> io::Result<Secret> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("no random numbers"))?;
    Ok(Secret::new(Base64UrlUnpadded::encode_string(&bytes)))
}

impl SignIn {
    pub(crate) fn begin(
        account: Arc<ChatGpt>,
        host: String,
        registration: Option<Registration>,
    ) -> Result<Self, SignInError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let redirect = format!("http://127.0.0.1:{port}{RETURN}");
        let (state, nonce, verifier) = (random()?, random()?, random()?);
        let challenge = Sha256::digest(verifier.expose().as_bytes());
        let mut page = account.authorization_page();
        page.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", SCOPES)
            .append_pair("resource", RESOURCE)
            .append_pair("ext_agent_host_id", &host)
            .append_pair("state", state.expose())
            .append_pair("nonce", nonce.expose())
            .append_pair("code_challenge_method", "S256")
            .append_pair(
                "code_challenge",
                &Base64UrlUnpadded::encode_string(&challenge),
            );
        match &registration {
            Some(known) => page
                .query_pairs_mut()
                .append_pair("client_id", &known.client),
            None => page
                .query_pairs_mut()
                .append_pair("client_id", NEW_CLIENT)
                .append_pair("agent_name_hint", NAME),
        };
        Ok(Self {
            account,
            host,
            listener,
            redirect,
            page,
            registration,
            state,
            nonce,
            verifier,
        })
    }

    /// The page to open in the browser of the person. It belongs to this sign-in, so it goes into no
    /// log.
    pub fn page(&self) -> &str {
        self.page.as_str()
    }

    /// Whether this computer never had an account, or the person wants another one.
    pub fn is_first(&self) -> bool {
        self.registration.is_none()
    }

    /// Blocks until the person is back, or until `is_cancelled`.
    pub fn wait(self, is_cancelled: &AtomicBool) -> Result<(), SignInError> {
        let answer = self.answer(is_cancelled)?;
        let known = self.registration.as_ref();
        let client = match (known, answer.client) {
            (Some(known), Some(client)) if known.client != client => {
                return Err(SignInError::Refused("client_id".to_owned()));
            }
            (Some(known), _) => known.client.clone(),
            (None, Some(client)) if client != NEW_CLIENT => client,
            (None, _) => return Err(SignInError::Refused("no client_id".to_owned())),
        };
        let fields = [
            ("grant_type", "authorization_code"),
            ("client_id", client.as_str()),
            ("code", answer.code.expose()),
            ("code_verifier", self.verifier.expose()),
            ("redirect_uri", &self.redirect),
            ("resource", RESOURCE),
        ];
        let tokens = self.account.tokens(&fields).map_err(|error| match error {
            TokenError::Unreachable(reason) => SignInError::Unreachable(reason),
            TokenError::Refused(code) => SignInError::Refused(code),
        })?;
        let checked = self.check(&client, &tokens);
        let (registration, email) = checked.inspect_err(|error| {
            self.account.give_back(&client, &tokens);
            if matches!(error, SignInError::OtherAccount) {
                self.account.forget_registration();
            }
        })?;
        self.account.accept(self.host, registration, email, tokens)
    }

    fn check(
        &self,
        client: &str,
        tokens: &Tokens,
    ) -> Result<(Registration, Option<String>), SignInError> {
        let expected = Expected {
            issuer: self.account.issuer(),
            client,
            nonce: self.nonce.expose(),
        };
        let token = tokens.id_token.as_ref().map_or("", Secret::expose);
        let identity = self
            .account
            .keys()?
            .check(token, &expected, SystemTime::now())
            .ok_or_else(|| SignInError::Refused("id_token".to_owned()))?;
        let known = self.registration.as_ref();
        if known.is_some_and(|known| known.subject != identity.subject) {
            return Err(SignInError::OtherAccount);
        }
        if !tokens.scope.split(' ').any(|scope| scope == PLAN) {
            return Err(SignInError::NoPlan);
        }
        let registration = Registration {
            client: client.to_owned(),
            subject: identity.subject,
        };
        Ok((registration, identity.email))
    }

    fn answer(&self, is_cancelled: &AtomicBool) -> Result<Answer, SignInError> {
        let start = Instant::now();
        loop {
            if is_cancelled.load(Ordering::Relaxed) {
                return Err(SignInError::Cancelled);
            }
            if start.elapsed() > LONGEST_WAIT {
                return Err(SignInError::TooSlow);
            }
            match self.listener.accept() {
                Ok((browser, _)) => {
                    // A connection that breaks is not the answer.
                    if let Ok(Some(answer)) = self.read(browser) {
                        return answer;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(LOOK_AGAIN);
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Nothing when this is not the answer to this sign-in, whoever sent it.
    fn read(&self, mut browser: TcpStream) -> io::Result<Option<Result<Answer, SignInError>>> {
        browser.set_nonblocking(false)?;
        browser.set_read_timeout(Some(TIME_TO_SPEAK))?;
        browser.set_write_timeout(Some(TIME_TO_SPEAK))?;
        let mut request = BufReader::new(browser.try_clone()?.take(LONGEST_REQUEST));
        let mut line = String::new();
        request.read_line(&mut line)?;
        // A browser shows no answer that comes before it said everything.
        let mut header = String::new();
        while request
            .read_line(&mut header)
            .is_ok_and(|length| length > 0)
            && !header.trim_end().is_empty()
        {
            header.clear();
        }
        let query = line
            .strip_prefix("GET ")
            .and_then(|line| line.split(' ').next())
            .and_then(|target| target.strip_prefix(RETURN)?.strip_prefix('?'));
        let answer = query.and_then(|query| self.understand(query));
        let (status, text) = match &answer {
            Some(Ok(_)) => (
                "200 OK",
                tr!("You can close this page and go back to Pitaya."),
            ),
            Some(Err(_)) => (
                "200 OK",
                tr!("Pitaya was not connected. Go back to it to try again."),
            ),
            None => ("404 Not Found", tr!("There is nothing here.")),
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>Pitaya</title>\
             <body style=\"font:16px system-ui;margin:20vh auto;max-width:30em;text-align:center\">{text}"
        );
        let shown = write!(
            browser,
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        // The answer counts even if the person closed the page before they saw this one.
        if let Err(error) = shown {
            log::warn!("the browser did not take the last page of the sign-in: {error}");
        }
        Ok(answer)
    }

    fn understand(&self, query: &str) -> Option<Result<Answer, SignInError>> {
        let field = |name: &str| {
            let mut pairs = form_urlencoded::parse(query.as_bytes());
            let pair = pairs.find(|(key, _)| key == name);
            pair.map(|(_, value)| value.into_owned())
        };
        if field("state")? != self.state.expose() {
            return None;
        }
        // An answer of another server that was mixed in.
        if field("iss").is_some_and(|issuer| issuer != self.account.issuer()) {
            return Some(Err(SignInError::Refused("iss".to_owned())));
        }
        Some(match (field("error").as_deref(), field("code")) {
            (Some("access_denied"), _) => Err(SignInError::Declined),
            (Some(error), _) => Err(SignInError::Refused(error.to_owned())),
            (None, None) => Err(SignInError::Refused("no code".to_owned())),
            (None, Some(code)) => Ok(Answer {
                code: Secret::new(code),
                client: field("client_id"),
            }),
        })
    }
}

struct Answer {
    code: Secret,
    client: Option<String>,
}
