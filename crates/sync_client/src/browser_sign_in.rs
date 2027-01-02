use language::tr;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use base64ct::{Base64UrlUnpadded, Encoding};
use secrets::Secret;
use sha2::{Digest, Sha256};
use sync::CryptoError;
use url::form_urlencoded;

use crate::{Account, Client, Error, Result, client::with_query};

const RETURN: &str = "/signed-in";
const LINK_RETURN: &str = "pitaya://sign-in";
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
/// The server forgets a code after two minutes.
const CODE_LIFE: Duration = Duration::from_secs(110);
const TRY_AGAIN: Duration = Duration::from_secs(1);
/// For a whole request. Browsers open connections that they may never use.
const TIME_TO_SPEAK: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
const LONGEST_REQUEST: u64 = 16 * 1024;
const LONGEST_NAME: usize = 64;

/// What the page of the server starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserPage {
    SignIn,
    Register,
}

/// A sign-in on a page of the server, which brings a code back to this computer. The password never
/// gets here, so the account still needs it to open its keys.
pub struct BrowserSignIn {
    client: Client,
    /// Nothing when the page comes back with a link of the app.
    listener: Option<TcpListener>,
    /// The code of that link.
    linked: Mutex<Option<Secret>>,
    redirect: String,
    page: String,
    state: Secret,
    verifier: Secret,
}

fn random() -> Result<Secret> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| CryptoError::Randomness)?;
    Ok(Secret::new(Base64UrlUnpadded::encode_string(&bytes)))
}

impl Client {
    /// The page comes back to an address of this computer, or with a link of the app when no port
    /// is free for that.
    pub fn sign_in_with_browser(&self, page: BrowserPage) -> Result<BrowserSignIn> {
        let listen = || {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            Ok::<_, io::Error>((listener, port))
        };
        match listen() {
            Ok((listener, port)) => {
                let redirect = format!("http://127.0.0.1:{port}{RETURN}");
                self.sign_in_on(page, redirect, Some(listener))
            }
            Err(error) => {
                log::warn!("the browser comes back with a link, because no port opens: {error}");
                self.sign_in_by_link(page)
            }
        }
    }

    /// Whoever opens the links of the app gives the answer to [`BrowserSignIn::take_link`].
    pub fn sign_in_by_link(&self, page: BrowserPage) -> Result<BrowserSignIn> {
        self.sign_in_on(page, LINK_RETURN.to_owned(), None)
    }

    fn sign_in_on(
        &self,
        page: BrowserPage,
        redirect: String,
        listener: Option<TcpListener>,
    ) -> Result<BrowserSignIn> {
        let (state, verifier) = (random()?, random()?);
        let challenge = Sha256::digest(verifier.expose().as_bytes());
        let mode = match page {
            BrowserPage::SignIn => "sign_in",
            BrowserPage::Register => "register",
        };
        let name: String = self.device().name.chars().take(LONGEST_NAME).collect();
        let address = with_query(
            "/sign-in",
            [
                ("redirect_uri", Some(redirect.clone())),
                (
                    "code_challenge",
                    Some(Base64UrlUnpadded::encode_string(&challenge)),
                ),
                ("code_challenge_method", Some("S256".to_owned())),
                ("state", Some(state.expose().to_owned())),
                ("device_name", Some(name)),
                ("mode", Some(mode.to_owned())),
            ],
        );
        Ok(BrowserSignIn {
            page: format!("{}{address}", self.server()),
            client: self.clone(),
            listener,
            linked: Mutex::new(None),
            redirect,
            state,
            verifier,
        })
    }
}

impl BrowserSignIn {
    /// The page to open in the browser of the person. It belongs to this sign-in, so it goes into no
    /// log.
    pub fn page(&self) -> &str {
        &self.page
    }

    /// Blocks until the person is back. Returns nothing once `is_cancelled`.
    pub fn wait(&self, is_cancelled: &AtomicBool) -> Result<Option<Account>> {
        let start = Instant::now();
        while !is_cancelled.load(Ordering::Relaxed) {
            if start.elapsed() > LONGEST_WAIT {
                return Err(Error::SignInExpired);
            }
            if let Some(code) = self.next_code()? {
                return self.redeem_soon(&code, is_cancelled);
            }
        }
        Ok(None)
    }

    /// Looks once, and rests when nobody came.
    fn next_code(&self) -> Result<Option<Secret>> {
        let Some(listener) = &self.listener else {
            let mut linked = self.linked.lock().unwrap_or_else(PoisonError::into_inner);
            let code = linked.take();
            drop(linked);
            if code.is_none() {
                thread::sleep(LOOK_AGAIN);
            }
            return Ok(code);
        };
        match listener.accept() {
            // A connection that breaks is not the answer.
            Ok((browser, _)) => Ok(self.read(browser).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(LOOK_AGAIN);
                Ok(None)
            }
            Err(error) => Err(Error::Browser(error)),
        }
    }

    /// Takes what a link of the app says, and returns whether it is the answer to this sign-in. Any
    /// website can open such a link, but only the page of this sign-in knows the state.
    pub fn take_link(&self, state: &str, code: &str) -> bool {
        if self.listener.is_some() || !self.is_own(state) {
            return false;
        }
        let mut linked = self.linked.lock().unwrap_or_else(PoisonError::into_inner);
        *linked = Some(Secret::new(code.to_owned()));
        true
    }

    fn is_own(&self, state: &str) -> bool {
        Secret::new(state.to_owned()) == self.state
    }

    /// Goes on with the code that the page shows, for a browser that cannot reach this computer.
    /// After a wrong one, the right one still counts.
    pub fn finish_with(&self, code: &str) -> Result<Account> {
        self.redeem(&Secret::new(code.trim().to_owned()))
    }

    /// Tries again while the server cannot be reached, because the page already sent the person back.
    fn redeem_soon(&self, code: &Secret, is_cancelled: &AtomicBool) -> Result<Option<Account>> {
        let start = Instant::now();
        loop {
            match self.redeem(code) {
                Err(error) if error.is_temporary() && start.elapsed() < CODE_LIFE => {
                    log::info!("the sign-in waits for the server: {error}");
                }
                account => return account.map(Some),
            }
            let failed = Instant::now();
            while failed.elapsed() < TRY_AGAIN {
                if is_cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                thread::sleep(LOOK_AGAIN);
            }
        }
    }

    fn redeem(&self, code: &Secret) -> Result<Account> {
        self.client.redeem(code, &self.verifier, &self.redirect)
    }

    /// Nothing when this is not the answer to this sign-in, whoever sent it.
    fn read(&self, mut browser: TcpStream) -> io::Result<Option<Secret>> {
        browser.set_nonblocking(false)?;
        browser.set_write_timeout(Some(TIME_TO_SPEAK))?;
        let mut request = BufReader::new(Hurried::new(&browser)?.take(LONGEST_REQUEST));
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
        let code = query.and_then(|query| self.code_in(query));
        let (status, text) = match code {
            Some(_) => (
                "200 OK",
                tr!("You can close this page and go back to Pitaya."),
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
        Ok(code)
    }

    fn code_in(&self, query: &str) -> Option<Secret> {
        let field = |name: &str| {
            let mut pairs = form_urlencoded::parse(query.as_bytes());
            let pair = pairs.find(|(key, _)| key == name);
            pair.map(|(_, value)| value.into_owned())
        };
        if !self.is_own(&field("state")?) {
            return None;
        }
        field("code").map(Secret::new)
    }
}

/// What a browser says until it has spoken for [`TIME_TO_SPEAK`], however slowly.
struct Hurried {
    browser: TcpStream,
    until: Instant,
}

impl Hurried {
    fn new(browser: &TcpStream) -> io::Result<Self> {
        Ok(Self {
            browser: browser.try_clone()?,
            until: Instant::now() + TIME_TO_SPEAK,
        })
    }
}

impl Read for Hurried {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.browser.set_read_timeout(Some(left))?;
        self.browser.read(buffer)
    }
}
