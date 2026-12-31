//! The sign-in against a server on this computer, with the test in the place of the browser.

#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    rand::SystemRandom,
    rsa::KeySize,
    signature::{KeyPair, RSA_PKCS1_SHA256, RsaKeyPair},
};
use base64ct::{Base64UrlUnpadded, Encoding};
use language_models::{ChatGpt, Credential, CredentialError, SignInError, SignOutError, Who};
use parking_lot::Mutex;
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretError, SecretStore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::{Url, form_urlencoded};

type Fields = HashMap<String, String>;

/// What the server knows of the sign-in that runs.
#[derive(Default)]
struct Known {
    nonce: String,
    challenge: String,
    subject: &'static str,
    scope: &'static str,
    audience: &'static str,
    refresh_token: String,
    renewals: usize,
    revoked: Vec<String>,
}

struct Server {
    address: Url,
    key: RsaKeyPair,
    known: Mutex<Known>,
    is_down: AtomicBool,
    /// How long a renewal takes after the old token ended.
    delay: Mutex<Duration>,
    lifetime: Mutex<u64>,
}

fn base64(bytes: &[u8]) -> String {
    Base64UrlUnpadded::encode_string(bytes)
}

fn fields(text: &str) -> Fields {
    form_urlencoded::parse(text.as_bytes())
        .into_owned()
        .collect()
}

impl Server {
    fn start() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = Arc::new(Self {
            address: address.parse().unwrap(),
            key: RsaKeyPair::generate(KeySize::Rsa2048).unwrap(),
            known: Mutex::new(Known {
                subject: "lia",
                audience: "issued",
                scope: "openid chatgpt.tokens.use.direct",
                ..Known::default()
            }),
            is_down: AtomicBool::new(false),
            delay: Mutex::new(Duration::ZERO),
            lifetime: Mutex::new(3600),
        });
        let shared = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (server, stream) = (shared.clone(), stream.unwrap());
                thread::spawn(move || server.answer(stream));
            }
        });
        server
    }

    fn answer(&self, mut stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut target = String::new();
        reader.read_line(&mut target).unwrap();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim_end().to_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("content-length: ") {
                length = value.parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let sent = fields(std::str::from_utf8(&body).unwrap());
        let (status, reply) = match target.split(' ').nth(1).unwrap() {
            _ if self.is_down.load(Ordering::SeqCst) => (503, json!({})),
            "/.well-known/jwks.json" => (200, self.keys()),
            "/api/accounts/oauth/token" => self.token(&sent),
            "/api/accounts/oauth/revoke" => {
                self.known.lock().revoked.push(sent["token"].clone());
                (200, Value::Null)
            }
            other => panic!("{other}"),
        };
        write!(
            stream,
            "HTTP/1.1 {status} x\r\nConnection: close\r\n\r\n{reply}"
        )
        .unwrap();
    }

    fn keys(&self) -> Value {
        // The DER of a key of 2,048 bits, whose numbers are always at the same places.
        let public = self.key.public_key().as_ref();
        json!({ "keys": [{
            "kid": "k1", "kty": "RSA",
            "n": base64(&public[9..265]),
            "e": base64(&public[267..]),
        }] })
    }

    fn token(&self, sent: &Fields) -> (u16, Value) {
        assert_eq!(sent["client_id"], "issued");
        assert_eq!(sent["resource"], "https://api.openai.com/v1");
        let mut known = self.known.lock();
        let is_renewal = sent["grant_type"] == "refresh_token";
        if is_renewal {
            if sent["refresh_token"] != known.refresh_token {
                return (400, json!({ "error": "invalid_grant" }));
            }
            known.renewals += 1;
        } else {
            let challenge = base64(&Sha256::digest(sent["code_verifier"].as_bytes()));
            assert_eq!(challenge, known.challenge);
            assert_eq!(sent["code"], "the-code");
        }
        let number = known.renewals;
        known.refresh_token = format!("refresh-{number}");
        let reply = json!({
            "access_token": format!("access-{number}"),
            "refresh_token": known.refresh_token,
            "id_token": self.id_token(&known),
            "expires_in": *self.lifetime.lock(),
            "scope": known.scope,
        });
        drop(known);
        if is_renewal {
            thread::sleep(*self.delay.lock());
        }
        (200, reply)
    }

    fn id_token(&self, known: &Known) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let claims = json!({
            "iss": self.address.as_str().trim_end_matches('/'),
            "aud": known.audience, "sub": known.subject, "nonce": known.nonce,
            "exp": now.as_secs() + 600, "email": "lia@example.org",
        });
        let part = |value: Value| base64(value.to_string().as_bytes());
        let signed = format!(
            "{}.{}",
            part(json!({ "alg": "RS256", "kid": "k1" })),
            part(claims)
        );
        let mut signature = vec![0; self.key.public_modulus_len()];
        let random = SystemRandom::new();
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &random,
                signed.as_bytes(),
                &mut signature,
            )
            .unwrap();
        format!("{signed}.{}", base64(&signature))
    }

    fn app(&self, secrets: Arc<dyn SecretStore>) -> Arc<ChatGpt> {
        Arc::new(ChatGpt::at(self.address.clone(), secrets))
    }

    /// Signs in as a browser would, and answers with these fields.
    fn sign_in(&self, app: &Arc<ChatGpt>, who: Who, answer: &str) -> Result<Fields, SignInError> {
        let sign_in = app.sign_in(who).unwrap();
        let page: Url = sign_in.page().parse().unwrap();
        let asked = fields(page.query().unwrap());
        {
            let mut known = self.known.lock();
            known.nonce.clone_from(&asked["nonce"]);
            known.challenge.clone_from(&asked["code_challenge"]);
        }
        let waiting = thread::spawn(move || sign_in.wait(&AtomicBool::new(false)));
        let back: Url = asked["redirect_uri"].parse().unwrap();
        // A browser opens connections that it does not use, and any page can guess the address.
        let _unused = TcpStream::connect(("127.0.0.1", back.port().unwrap())).unwrap();
        assert!(visit(&back, "code=wrong&state=wrong").starts_with("HTTP/1.1 404"));
        let state = &asked["state"];
        let seen = visit(&back, &format!("{answer}&state={state}"));
        assert!(seen.starts_with("HTTP/1.1 200"), "{seen}");
        waiting.join().unwrap().map(|()| asked)
    }
}

fn visit(page: &Url, query: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", page.port().unwrap())).unwrap();
    write!(
        stream,
        "GET {}?{query} HTTP/1.1\r\nHost: x\r\n\r\n",
        page.path()
    )
    .unwrap();
    let mut seen = String::new();
    stream.read_to_string(&mut seen).unwrap();
    seen
}

const NEW: &str = "code=the-code&client_id=issued";

fn token(app: &ChatGpt) -> Result<String, CredentialError> {
    app.token().map(|token| token.expose().to_owned())
}

#[test]
fn an_account_is_there_after_a_restart_and_gone_after_the_sign_out() {
    let server = Server::start();
    let secrets = Arc::new(MemorySecrets::default());
    let app = server.app(secrets.clone());
    assert_eq!(token(&app), Err(CredentialError::SignedOut));
    let first = server.sign_in(&app, Who::Same, NEW).unwrap();
    assert_eq!(first["client_id"], "dynamic_agent_client");
    assert_eq!(token(&app).unwrap(), "access-0");
    let entry = String::from_utf8(secrets.get("chatgpt").unwrap().unwrap().to_vec()).unwrap();
    assert!(!entry.contains("access-0"), "{entry}");

    let restarted = server.app(secrets.clone());
    let account = restarted.account().unwrap().unwrap();
    assert_eq!(account.email.as_deref(), Some("lia@example.org"));
    assert!(!account.ends_with_the_app);
    assert_eq!(token(&restarted).unwrap(), "access-1");

    restarted.sign_out().unwrap();
    assert_eq!(server.known.lock().revoked, ["refresh-1"]);
    assert_eq!(token(&restarted), Err(CredentialError::SignedOut));
    let entry = String::from_utf8(secrets.get("chatgpt").unwrap().unwrap().to_vec()).unwrap();
    assert!(
        !entry.contains("refresh") && !entry.contains("lia@"),
        "{entry}"
    );

    let again = server
        .sign_in(&server.app(secrets), Who::Same, "code=the-code")
        .unwrap();
    assert_eq!(again["client_id"], "issued");
    assert_eq!(again["ext_agent_host_id"], first["ext_agent_host_id"]);
}

#[test]
fn a_token_is_renewed_once_and_is_not_lost() {
    let server = Server::start();
    let secrets = Arc::new(MemorySecrets::default());
    let app = server.app(secrets.clone());
    server.sign_in(&app, Who::Same, NEW).unwrap();
    let refused = app.token().unwrap();
    *server.delay.lock() = Duration::from_millis(300);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(app.renew(&refused).unwrap().expose(), "access-1"));
        }
    });
    assert_eq!(server.known.lock().renewals, 1);

    let restarted = server.app(secrets.clone());
    let renews = thread::spawn({
        let app = restarted.clone();
        move || token(&app)
    });
    while server.known.lock().renewals == 1 {
        thread::yield_now();
    }
    restarted.close(Duration::from_secs(5));
    assert_eq!(token(&server.app(secrets.clone())).unwrap(), "access-3");
    renews.join().unwrap().unwrap();

    let offline = server.app(secrets.clone());
    server.is_down.store(true, Ordering::SeqCst);
    assert_eq!(token(&offline), Err(CredentialError::Unreachable));
    server.is_down.store(false, Ordering::SeqCst);
    assert_eq!(token(&offline).unwrap(), "access-4");

    server.known.lock().refresh_token = "ended".to_owned();
    let ended = server.app(secrets);
    assert_eq!(token(&ended), Err(CredentialError::SignedOut));
    assert_eq!(ended.account().unwrap(), None);
}

#[test]
fn an_answer_that_is_not_right_signs_nobody_in() {
    let server = Server::start();
    let secrets = Arc::new(MemorySecrets::default());
    let app = server.app(secrets);
    let fails = |answer: &str| server.sign_in(&app, Who::Same, answer).unwrap_err();
    assert!(matches!(
        fails("error=access_denied"),
        SignInError::Declined
    ));
    assert!(matches!(fails("code=the-code"), SignInError::Refused(_)));
    let mixed = format!("{NEW}&iss=https://other.invalid");
    assert!(matches!(fails(&mixed), SignInError::Refused(_)));
    server.known.lock().scope = "openid email";
    assert!(matches!(fails(NEW), SignInError::NoPlan));
    assert_eq!(server.known.lock().revoked, ["refresh-0"]);
    server.known.lock().scope = "openid chatgpt.tokens.use.direct";
    server.known.lock().audience = "other";
    assert!(matches!(fails(NEW), SignInError::Refused(_)));
    assert_eq!(server.known.lock().revoked.len(), 2);
    server.known.lock().audience = "issued";
    assert_eq!(app.account().unwrap(), None);

    server.sign_in(&app, Who::Same, NEW).unwrap();
    app.sign_out().unwrap();
    server.known.lock().subject = "ana";
    assert!(matches!(fails(NEW), SignInError::OtherAccount));
    server.sign_in(&app, Who::Same, NEW).unwrap();

    let waits = app.sign_in(Who::Same).unwrap();
    assert!(matches!(
        waits.wait(&AtomicBool::new(true)),
        Err(SignInError::Cancelled)
    ));
}

/// A keychain that a person can lock.
#[derive(Default)]
struct Keychain {
    entries: MemorySecrets,
    is_locked: AtomicBool,
}

impl Keychain {
    fn lock(&self, is_locked: bool) {
        self.is_locked.store(is_locked, Ordering::SeqCst);
    }

    fn open(&self) -> Result<&MemorySecrets, SecretError> {
        let is_locked = self.is_locked.load(Ordering::SeqCst);
        (!is_locked)
            .then_some(&self.entries)
            .ok_or_else(|| SecretError("locked".to_owned()))
    }
}

impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, SecretError> {
        self.open()?.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        self.open()?.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        self.open()?.delete(name)
    }
}

#[test]
fn without_a_keychain_the_account_ends_with_the_app() {
    let server = Server::start();
    let keychain = Arc::new(Keychain::default());
    keychain.lock(true);
    let app = server.app(keychain);
    server.sign_in(&app, Who::Same, NEW).unwrap();
    assert!(app.account().unwrap().unwrap().ends_with_the_app);
    assert_eq!(token(&app).unwrap(), "access-0");
    assert!(matches!(app.sign_out(), Err(SignOutError::StillKept(_))));
    assert_eq!(server.known.lock().revoked, ["refresh-0"]);
    assert_eq!(app.account().unwrap(), None);
}

#[test]
fn a_keychain_that_was_locked_for_a_moment_loses_no_account() {
    let server = Server::start();
    let keychain = Arc::new(Keychain::default());
    let first = server.app(keychain.clone());
    server.sign_in(&first, Who::Same, NEW).unwrap();

    let app = server.app(keychain.clone());
    keychain.lock(true);
    assert_eq!(token(&app), Err(CredentialError::Unreadable));
    assert!(matches!(app.sign_out(), Err(SignOutError::StillKept(_))));
    let waits = app.sign_in(Who::Same).unwrap();
    keychain.lock(false);
    waits.wait(&AtomicBool::new(true)).unwrap_err();
    assert_eq!(token(&app).unwrap(), "access-1");

    server.is_down.store(true, Ordering::SeqCst);
    assert!(matches!(app.sign_out(), Err(SignOutError::NotRevoked)));
    assert_eq!(server.app(keychain).account().unwrap(), None);
}
