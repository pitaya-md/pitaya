use std::{collections::VecDeque, io::Cursor, sync::Arc};

use parking_lot::Mutex;
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Secret};
use serde::Deserialize;
use serde_json::{Map, Value};
use sync::{
    AccountKeys, IdentityKey, PublicKey, RecoveryKey, RecoveryWrappedIdentityKey,
    WrappedIdentityKey,
};
use sync_client::{Client, Method, Request, Response, Transport, TransportError};
use sync_test_server::TestClock;

use crate::setup::{client, password};

#[derive(Deserialize)]
struct Fixture {
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    action: String,
    input: Input,
    output: Output,
    exchanges: VecDeque<Exchange>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Input {
    email: String,
    password: String,
    display_name: String,
    new_password: String,
    token: String,
    recovery_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    user_id: Option<String>,
    public_key: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Exchange {
    method: String,
    target: String,
    authorization: Option<String>,
    body: Option<Map<String, Value>>,
    status: u16,
    answer: Value,
}

/// Fields that hold a new key or nonce, or follow from one.
const RANDOM: [&str; 5] = [
    "device_id",
    "kdf_salt",
    "public_key",
    "encrypted_private_key",
    "recovery_wrapped_private_key",
];

#[derive(Clone, Default)]
struct Script {
    expected: Arc<Mutex<VecDeque<Exchange>>>,
    sent: Arc<Mutex<Vec<Map<String, Value>>>>,
}

impl Transport for Script {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        let expected = self
            .expected
            .lock()
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected {request:?}"));
        let method = match request.method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        };
        assert_eq!(method, expected.method);
        assert_eq!(
            request.url,
            format!("https://sync.invalid{}", expected.target)
        );
        let is_open = expected.target.starts_with("/auth/v1/")
            || expected.target.starts_with("/account/v1/password/");
        let authorization = expected.authorization.as_deref().filter(|_| !is_open);
        assert_eq!(request.header("Authorization"), authorization);
        let sent: Option<Map<String, Value>> = request
            .body
            .as_ref()
            .map(|body| serde_json::from_slice(body).unwrap());
        let keys = |body: &Option<Map<String, Value>>| {
            let mut keys: Vec<_> = body.iter().flatten().map(|(key, _)| key.clone()).collect();
            keys.sort_unstable();
            keys
        };
        assert_eq!(keys(&sent), keys(&expected.body), "{}", expected.target);
        let new_password = self
            .sent
            .lock()
            .iter()
            .find(|sent| sent.contains_key("kdf_salt"))
            .map(|sent| sent["password"].clone());
        for (key, value) in expected.body.iter().flatten() {
            let sent = sent.as_ref().unwrap();
            let follows_from_salt = matches!(key.as_str(), "password" | "new_password")
                && sent.contains_key("kdf_salt");
            if follows_from_salt || RANDOM.contains(&key.as_str()) {
                continue;
            }
            let value = new_password
                .as_ref()
                .filter(|_| key == "password")
                .unwrap_or(value);
            assert_eq!(sent[key], *value, "{key}");
        }
        self.sent.lock().extend(sent);
        let body = match expected.status {
            204 => Vec::new(),
            _ => expected.answer.to_string().into_bytes(),
        };
        Ok(Response {
            status: expected.status,
            headers: Vec::new(),
            body: Box::new(Cursor::new(body)),
        })
    }
}

/// Opens the new keys of a request the way another device would, and returns the identity.
fn open(sent: &Map<String, Value>, password: &str, recovery: Option<&RecoveryKey>) -> IdentityKey {
    let text = |key: &str| sent.get(key).and_then(Value::as_str);
    let keys = AccountKeys::derive(password, &text("kdf_salt").unwrap().parse().unwrap()).unwrap();
    let auth = text("new_password").or(text("password")).unwrap();
    assert_eq!(auth, *keys.auth.to_base64url());
    let wrapped: WrappedIdentityKey = text("encrypted_private_key").unwrap().parse().unwrap();
    let identity = keys.wrap.unwrap(&wrapped).unwrap();
    if let Some(public_key) = text("public_key") {
        assert_eq!(*identity.public_key(), public_key.parse().unwrap());
    }
    if let Some(recovery) = recovery {
        let wrapped: RecoveryWrappedIdentityKey = text("recovery_wrapped_private_key")
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(recovery.unwrap(&wrapped).unwrap(), identity);
    }
    identity
}

fn run(step: &Step, client: &Client, script: &Script) {
    let input = &step.input;
    let known: Option<PublicKey> = step
        .output
        .public_key
        .as_ref()
        .map(|key| key.parse().unwrap());
    let last_sent = || script.sent.lock().last().cloned().unwrap();
    match step.action.as_str() {
        "register" => {
            let signed_in = client
                .register(
                    &input.email,
                    &password(&input.password),
                    &input.display_name,
                )
                .unwrap();
            assert_eq!(
                Some(signed_in.account.user_id.as_str()),
                step.output.user_id.as_deref()
            );
            let sent = script.sent.lock()[1].clone();
            open(&sent, &input.password, signed_in.recovery_key.as_ref());
        }
        "signIn" => {
            let signed_in = client
                .sign_in(&input.email, &password(&input.password))
                .unwrap();
            assert_eq!(
                Some(signed_in.account.user_id.as_str()),
                step.output.user_id.as_deref()
            );
            assert!(signed_in.account.has_keys());
            assert_eq!(signed_in.recovery_key.is_some(), known.is_none());
            if known.is_none() {
                open(
                    &last_sent(),
                    &input.password,
                    signed_in.recovery_key.as_ref(),
                );
            }
        }
        "changePassword" => {
            client
                .change_password(&password(&input.password), &password(&input.new_password))
                .unwrap();
            let identity = open(&last_sent(), &input.new_password, None);
            assert_eq!(Some(*identity.public_key()), known);
        }
        "resetPassword" => {
            let recovery = RecoveryKey::parse(&input.recovery_key).unwrap();
            client
                .reset_password(
                    &Secret::new(input.token.clone()),
                    &password(&input.new_password),
                    Some(&recovery),
                )
                .unwrap();
            let identity = open(&last_sent(), &input.new_password, Some(&recovery));
            assert_eq!(Some(*identity.public_key()), known);
        }
        action => panic!("unknown action {action}"),
    }
}

#[test]
fn talks_about_accounts_like_typescript() {
    let fixture: Fixture = serde_json::from_str(include_str!(
        "../../../../fixtures/sync/typescript/account.json"
    ))
    .unwrap();
    let script = Script::default();
    let client = client(
        Arc::new(script.clone()),
        Arc::new(MemorySecrets::default()),
        Arc::new(TestClock::default()),
    );
    assert_eq!(fixture.steps.len(), 6);
    for step in &fixture.steps {
        *script.expected.lock() = step.exchanges.clone();
        script.sent.lock().clear();
        run(step, &client, &script);
        assert!(script.expected.lock().is_empty(), "{}", step.action);
    }
}
