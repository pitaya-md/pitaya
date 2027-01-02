use std::{
    io::Cursor,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Secret, SecretStore};
use sync::RecoveryKey;
use sync_client::{Error, Request, Response, Transport, TransportError};
use sync_test_server::{AccountChange, Faults, TestClock, TestServer};

use crate::setup::{EMAIL, PASSWORD, Setup, client, new_vault, password};

#[test]
fn an_account_opens_its_vaults_on_every_device() {
    let setup = Setup::new();
    let (first, signed_in) = setup.registered();
    assert!(signed_in.recovery_key.is_some());
    let (vault, key) = new_vault(&first);

    let second = setup.device();
    assert_eq!(second.account().unwrap(), None);
    let signed_in = second.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    assert!(signed_in.recovery_key.is_none());
    assert_eq!(signed_in.account.email, EMAIL);
    assert_eq!(signed_in.account.display_name.as_deref(), Some("Ada"));
    let sync_client::VaultKeyAccess::Open(opened) = second.vault_key(&vault).unwrap() else {
        panic!("the vault is closed");
    };
    assert_eq!(opened, key);
    assert_eq!(second.devices().unwrap().len(), 2);
    assert!(!setup.server.has_seen(PASSWORD));
}

#[test]
fn a_session_survives_a_restart_and_ends_with_the_sign_out() {
    let setup = Setup::new();
    let secrets = Arc::new(MemorySecrets::default());
    let device = setup.device_with(secrets.clone());
    device.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
    let id = device.device_id().unwrap();

    // Under another name, everyone would be signed out by the next version.
    assert!(secrets.get("https://sync.invalid").unwrap().is_some());
    let restarted = setup.device_with(secrets.clone());
    assert!(restarted.account().unwrap().unwrap().has_keys());
    restarted.vaults().unwrap();
    setup.server.set_offline(id.as_str(), true);
    assert!(matches!(restarted.sign_out(false), Err(Error::Offline(_))));
    setup.server.set_offline(id.as_str(), false);

    let restarted = setup.device_with(secrets);
    assert_eq!(restarted.account().unwrap(), None);
    assert!(matches!(restarted.vaults(), Err(Error::SignedOut)));
    assert_eq!(restarted.device_id().unwrap(), id);
}

#[test]
fn an_account_without_keys_gets_them_when_it_signs_in() {
    let setup = Setup::new();
    setup.server.add_plain_account(EMAIL, PASSWORD);
    let first = setup.device();
    let signed_in = first.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    assert!(signed_in.account.has_keys());
    assert!(signed_in.recovery_key.is_some());
    new_vault(&first);

    setup.server.forget_requests();
    let second = setup.device();
    let signed_in = second.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    assert!(signed_in.recovery_key.is_none());
    assert!(!setup.server.has_seen(PASSWORD));
}

#[test]
fn the_password_changes_without_losing_the_keys() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    let (vault, _) = new_vault(&device);
    let wrong = device.change_password(&password("not the password"), &password("a new password"));
    assert!(matches!(wrong, Err(Error::WrongPassword)));
    let changed = device.change_password(&password(PASSWORD), &password("a new password"));
    assert!(changed.unwrap().is_none());

    let other = setup.device();
    other.sign_in(EMAIL, &password("a new password")).unwrap();
    assert!(matches!(
        other.vault_key(&vault).unwrap(),
        sync_client::VaultKeyAccess::Open(_)
    ));
}

#[test]
fn a_reset_keeps_the_keys_only_with_the_recovery_key() {
    let setup = Setup::new();
    let (device, signed_in) = setup.registered();
    let (vault, _) = new_vault(&device);
    let recovery = signed_in.recovery_key.unwrap();
    let token = Secret::new(EMAIL.to_owned());

    let other = RecoveryKey::generate().unwrap();
    let refused = device.reset_password(&token, &password("a new password"), Some(&other));
    assert!(matches!(refused, Err(Error::WrongRecoveryKey)));
    device
        .reset_password(&token, &password("a new password"), Some(&recovery))
        .unwrap();
    assert!(matches!(device.vaults(), Err(Error::SignedOut)));
    device.sign_in(EMAIL, &password("a new password")).unwrap();
    assert!(matches!(
        device.vault_key(&vault).unwrap(),
        sync_client::VaultKeyAccess::Open(_)
    ));

    device
        .reset_password(&token, &password("a third password"), None)
        .unwrap();
    device
        .sign_in(EMAIL, &password("a third password"))
        .unwrap();
    assert!(matches!(
        device.vault_key(&vault).unwrap(),
        sync_client::VaultKeyAccess::Unset
    ));
}

#[test]
fn many_threads_renew_a_token_only_once() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    setup.server.expire_access_tokens();
    setup.server.forget_requests();
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| device.vaults().unwrap());
        }
    });
    let renewals = setup
        .server
        .requests()
        .iter()
        .filter(|request| request.target == "/auth/v1/token/refresh")
        .count();
    assert_eq!(renewals, 1);
}

/// Holds the answer to a renewal back, after the server renewed the session.
struct SlowRenewal {
    server: TestServer,
    renewed: mpsc::SyncSender<()>,
    answer: Mutex<mpsc::Receiver<()>>,
}

impl Transport for SlowRenewal {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        let is_renewal = request.url.ends_with("/auth/v1/token/refresh");
        let answer = self.server.send(request);
        if is_renewal {
            self.renewed.send(()).unwrap();
            self.answer.lock().unwrap().recv().unwrap();
        }
        answer
    }
}

#[test]
fn closing_during_a_renewal_keeps_the_session() {
    let setup = Setup::new();
    let secrets = Arc::new(MemorySecrets::default());
    let (renewed, renewal) = mpsc::sync_channel(1);
    let (send_answer, answer) = mpsc::channel();
    let transport = SlowRenewal {
        server: setup.server.clone(),
        renewed,
        answer: Mutex::new(answer),
    };
    let device = client(Arc::new(transport), secrets.clone(), setup.clock.clone());
    device.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
    setup.server.expire_access_tokens();

    thread::scope(|scope| {
        scope.spawn(|| device.vaults());
        renewal.recv().unwrap();
        let closing = scope.spawn(|| device.close(Duration::from_secs(60)));
        thread::sleep(Duration::from_millis(50));
        assert!(!closing.is_finished());
        send_answer.send(()).unwrap();
        closing.join().unwrap();
        // The process ends here, so only what the keychain has counts.
        setup.clock.advance(Duration::from_secs(60 * 60));
        setup.device_with(secrets.clone()).vaults().unwrap();
    });

    setup.server.expire_access_tokens();
    assert!(matches!(device.vaults(), Err(Error::Closing)));
}

#[test]
fn a_revoked_session_signs_out_and_an_unreachable_server_does_not() {
    let setup = Setup::new();
    let (device, _) = setup.registered();
    setup.server.expire_access_tokens();
    setup.server.set_faults(Faults {
        refuse: 1000,
        ..Faults::default()
    });
    assert!(matches!(device.vaults(), Err(Error::Offline(_))));
    assert!(device.account().unwrap().is_some());

    setup.server.set_faults(Faults::default());
    setup.server.revoke_sessions();
    assert!(matches!(device.vaults(), Err(Error::SignedOut)));
    assert_eq!(device.account().unwrap(), None);
}

#[test]
fn what_changes_on_the_page_reaches_every_device() {
    let setup = Setup::new();
    let secrets = Arc::new(MemorySecrets::default());
    let (first, _) = setup.registered();
    let second = setup.device_with(secrets.clone());
    second.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    let page = first.account_page().unwrap();
    assert!(page.starts_with(&format!("{}/account#code=", first.server())));

    let next = "ada@new.example.org";
    let picture = b"\xff\xd8\xff a photo".to_vec();
    let change = AccountChange {
        email: Some(next.to_owned()),
        name: Some("Ada Lovelace".to_owned()),
        photo: Some(picture.clone()),
    };
    setup.server.change_account(EMAIL, change);
    for device in [&first, &second] {
        let profile = device.profile().unwrap();
        assert_eq!(device.photo(&profile.photo.unwrap()).unwrap(), picture);
        assert_eq!(device.account().unwrap().unwrap().email, next);
    }
    let restarted = setup.device_with(secrets).account().unwrap().unwrap();
    assert_eq!(restarted.display_name.as_deref(), Some("Ada Lovelace"));
    assert!(restarted.has_keys());

    setup.server.revoke_sessions();
    assert!(matches!(first.account_page(), Err(Error::SignedOut)));
    assert_eq!(first.account().unwrap(), None);
    let page = first.forgotten_password_page().unwrap();
    assert_eq!(page, format!("{}/account#forgot", first.server()));
}

/// Something between the app and the server that answers by itself.
struct Gate {
    server: TestServer,
    status: AtomicU16,
}

impl Transport for Gate {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        match self.status.load(Ordering::SeqCst) {
            0 => self.server.send(request),
            status => Ok(Response {
                status,
                headers: vec![(
                    "content-type".to_owned(),
                    "text/html; charset=utf-8".to_owned(),
                )],
                body: Box::new(Cursor::new(match status {
                    404 => r#"{"error":"no such route","code":"route_not_found"}"#,
                    _ => "<html>Sign in to this network</html>",
                })),
            }),
        }
    }
}

#[test]
fn an_answer_that_is_not_from_the_server_keeps_the_session() {
    let setup = Setup::new();
    let gate = Arc::new(Gate {
        server: setup.server.clone(),
        status: AtomicU16::new(0),
    });
    let secrets = Arc::new(MemorySecrets::default());
    let device = client(gate.clone(), secrets, setup.clock.clone());
    device.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
    setup.server.expire_access_tokens();
    for status in [200, 401, 403, 404] {
        gate.status.store(status, Ordering::SeqCst);
        assert!(matches!(
            device.vaults(),
            Err(Error::NotFromServer { status: answered }) if answered == status
        ));
        assert!(matches!(
            device.capabilities(),
            Err(Error::NotFromServer { .. })
        ));
    }
    gate.status.store(0, Ordering::SeqCst);
    device.vaults().unwrap();
}

#[test]
fn a_computer_with_a_wrong_clock_renews_its_session_only_when_it_ends() {
    let setup = Setup::new();
    let clock = Arc::new(TestClock::default());
    clock.advance(Duration::from_secs(3 * 60 * 60));
    let secrets = Arc::new(MemorySecrets::default());
    let device = client(Arc::new(setup.server.clone()), secrets, clock.clone());
    device.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
    let renewals = || {
        let requests = setup.server.requests();
        let renewals = requests
            .iter()
            .filter(|request| request.target.contains("/token/refresh"));
        renewals.count()
    };
    for _ in 0..5 {
        device.vaults().unwrap();
    }
    assert_eq!(renewals(), 1);
    for clock in [&setup.clock, &clock] {
        clock.advance(Duration::from_secs(60 * 60));
    }
    device.vaults().unwrap();
    assert_eq!(renewals(), 2);
}
