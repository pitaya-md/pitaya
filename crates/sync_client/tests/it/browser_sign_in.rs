use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::atomic::AtomicBool,
    thread,
    time::Duration,
};

use pretty_assertions::assert_eq;
use sync::RecoveryKey;
use sync_client::{BrowserPage, Client, Error};
use sync_test_server::Rules;

use crate::setup::{EMAIL, PASSWORD, Setup, new_files, new_vault, password};

static RUNNING: AtomicBool = AtomicBool::new(false);

fn leading_in() -> Setup {
    let setup = Setup::new();
    setup.server.set_rules(Rules {
        leads_in: true,
        ..Rules::default()
    });
    setup
}

/// Opens an address of this computer, as the browser does.
fn visit(address: &str) -> String {
    let (host, path) = address
        .strip_prefix("http://")
        .and_then(|address| address.split_once('/'))
        .unwrap();
    let mut browser = TcpStream::connect(host).unwrap();
    write!(browser, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    answer
}

fn enter(setup: &Setup, device: &Client, page: BrowserPage) {
    let sign_in = device.sign_in_with_browser(page).unwrap();
    let next = setup.server.browse(sign_in.page(), EMAIL, PASSWORD);
    let next = next.unwrap();
    thread::scope(|scope| {
        let waiting = scope.spawn(|| sign_in.wait(&RUNNING));
        let foreign = next.replace("state=", "state=x");
        assert!(visit(&foreign).starts_with("HTTP/1.1 404"));
        assert!(visit(&next).starts_with("HTTP/1.1 200"));
        let account = waiting.join().unwrap().unwrap().unwrap();
        assert_eq!(account.email, EMAIL);
        assert!(!account.has_keys());
    });
}

#[test]
fn an_account_from_the_browser_gets_its_keys_in_the_app() {
    let setup = leading_in();
    let first = setup.device();
    assert!(first.capabilities().unwrap().is_unclaimed);
    enter(&setup, &first, BrowserPage::Register);
    assert!(!first.capabilities().unwrap().is_unclaimed);

    let wrong = first.unlock_keys(&password("not the password"));
    assert!(matches!(wrong, Err(Error::WrongPassword)));
    let recovery = first.unlock_keys(&password(PASSWORD)).unwrap().unwrap();
    let (vault, key) = new_vault(&first);

    let written_down = password(&recovery.to_printable().to_lowercase());
    for typed in [password(PASSWORD), written_down] {
        let device = setup.device();
        enter(&setup, &device, BrowserPage::SignIn);
        let other = RecoveryKey::generate().unwrap().to_printable();
        let wrong = device.unlock_keys_with(&password(&other));
        assert!(matches!(wrong, Err(Error::WrongPassword)));
        assert!(device.unlock_keys_with(&typed).unwrap().is_none());
        let sync_client::VaultKeyAccess::Open(opened) = device.vault_key(&vault).unwrap() else {
            panic!("the vault is closed");
        };
        assert_eq!(opened, key);
    }
    assert!(!setup.server.has_seen(PASSWORD));

    let device = setup.device();
    enter(&setup, &device, BrowserPage::SignIn);
    setup.server.add_plain_account(EMAIL, PASSWORD);
    let typed = recovery.to_printable();
    let wrong = device.unlock_keys_with(&password(&typed));
    assert!(matches!(wrong, Err(Error::WrongPassword)));
    assert!(!setup.server.has_seen(&typed));
}

#[test]
fn two_devices_make_the_first_keys_only_once() {
    let setup = leading_in();
    let (first, second) = (setup.device(), setup.device());
    enter(&setup, &first, BrowserPage::Register);
    enter(&setup, &second, BrowserPage::SignIn);
    let made: Vec<bool> = thread::scope(|scope| {
        let both = [&first, &second]
            .map(|device| scope.spawn(|| device.unlock_keys(&password(PASSWORD)).unwrap()));
        both.map(|made| made.join().unwrap().is_some()).to_vec()
    });
    assert_eq!(made.iter().filter(|made| **made).count(), 1);
    let key = |device: &Client| device.account().unwrap().unwrap().key;
    assert_eq!(key(&first), key(&second));
}

#[test]
fn a_code_counts_once_and_a_wrong_one_does_not_spend_it() {
    let setup = leading_in();
    setup.registered();
    let other = setup.device();
    other
        .register("eve@example.org", &password(PASSWORD), "Eve")
        .unwrap();

    // This device belongs to another account, so it becomes a new one with the same code.
    let known = other.device_id().unwrap();
    let sign_in = other.sign_in_with_browser(BrowserPage::SignIn).unwrap();
    let next = setup
        .server
        .browse(sign_in.page(), EMAIL, PASSWORD)
        .unwrap();
    let code = next.split(['=', '&']).nth(1).unwrap();
    assert!(matches!(
        sign_in.finish_with("another"),
        Err(Error::SignInExpired)
    ));
    assert_eq!(sign_in.finish_with(code).unwrap().email, EMAIL);
    assert_ne!(other.device_id().unwrap(), known);
    assert!(matches!(
        sign_in.finish_with(code),
        Err(Error::SignInExpired)
    ));

    let stopped = AtomicBool::new(true);
    assert_eq!(sign_in.wait(&stopped).unwrap(), None);
}

#[test]
fn a_link_of_the_app_counts_only_for_the_sign_in_that_waits() {
    let setup = leading_in();
    setup.registered();
    let device = setup.device();
    let sign_in = device.sign_in_by_link(BrowserPage::SignIn).unwrap();
    let next = setup
        .server
        .browse(sign_in.page(), EMAIL, PASSWORD)
        .unwrap();
    let answer = next.strip_prefix("pitaya://sign-in?code=").unwrap();
    let (code, state) = answer.split_once("&state=").unwrap();
    assert!(!sign_in.take_link("a state of another page", "stolen"));
    let on_a_port = device.sign_in_with_browser(BrowserPage::SignIn).unwrap();
    assert!(!on_a_port.take_link(state, code));

    assert!(sign_in.take_link(state, code));
    let account = sign_in.wait(&RUNNING).unwrap().unwrap();
    assert_eq!(account.email, EMAIL);
}

#[test]
fn the_code_waits_for_the_server_and_a_slow_visitor_holds_nobody() {
    let setup = leading_in();
    setup.registered();
    let device = setup.device();
    let id = device.device_id().unwrap();
    let sign_in = device.sign_in_with_browser(BrowserPage::SignIn).unwrap();
    let next = setup
        .server
        .browse(sign_in.page(), EMAIL, PASSWORD)
        .unwrap();
    let host = next.split('/').nth(2).unwrap();
    setup.server.set_offline(id.as_str(), true);

    thread::scope(|scope| {
        let waiting = scope.spawn(|| sign_in.wait(&RUNNING));
        let mut slow = TcpStream::connect(host).unwrap();
        scope.spawn(move || {
            while slow.write_all(b"G").is_ok() {
                thread::sleep(Duration::from_millis(100));
            }
        });
        assert!(visit(&next).starts_with("HTTP/1.1 200"));
        thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished());
        setup.server.set_offline(id.as_str(), false);
        assert!(waiting.join().unwrap().unwrap().is_some());
    });
}

#[test]
fn a_vault_says_what_is_in_it_before_it_opens() {
    let setup = leading_in();
    let (device, _) = setup.registered();
    let files = new_files(&device);
    let note = "note.md".parse().unwrap();
    files.upload(&note, b"text", None).unwrap();
    files
        .upload(&"a.png".parse().unwrap(), b"pixels", None)
        .unwrap();

    let summary = device.vaults_with_summary().unwrap().remove(0).summary;
    let summary = summary.unwrap();
    assert_eq!(summary.note_count, 1);
    assert!(summary.has_member_keys && summary.last_change_at.is_some());
    setup.server.set_rules(Rules::default());
    assert_eq!(device.vaults_with_summary().unwrap()[0].summary, None);
}

#[test]
fn a_device_knows_that_its_account_was_deleted() {
    let setup = leading_in();
    let (device, _) = setup.registered();
    setup.server.delete_account(EMAIL);

    assert!(matches!(device.vaults(), Err(Error::SignedOut)));
    assert_eq!(device.account().unwrap(), None);
    assert_eq!(device.deleted_account().unwrap().unwrap().email, EMAIL);
    assert_eq!(device.removed_from().unwrap(), None);
}

#[test]
fn a_removed_device_knows_why_it_is_signed_out() {
    let setup = leading_in();
    let (device, _) = setup.registered();
    let other = setup.device();
    other.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    other.revoke_device(&device.device_id().unwrap()).unwrap();

    assert!(matches!(device.vaults(), Err(Error::SignedOut)));
    assert_eq!(device.removed_from().unwrap().as_deref(), Some(EMAIL));
    device.sign_in(EMAIL, &password(PASSWORD)).unwrap();
    assert_eq!(device.removed_from().unwrap(), None);
}
