use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretError, SecretStore};
use sync::UserId;
use sync_client::{AccountSlot, BrowserPage, Client, Error};
use sync_test_server::Rules;
use zeroize::Zeroizing;

use crate::setup::{EMAIL, PASSWORD, Setup, options, password};

const OTHER: &str = "eve@example.org";
const THIRD: &str = "king@example.org";
const LIST: &str = "https://sync.invalid accounts";

/// A keychain that a person can lock, or whose list of accounts alone fails.
#[derive(Default)]
struct Keychain {
    entries: MemorySecrets,
    is_locked: AtomicBool,
    refuses_list: AtomicBool,
}

impl Keychain {
    fn check(&self, name: &str) -> Result<(), SecretError> {
        let refuses = name == LIST && self.refuses_list.load(Ordering::SeqCst);
        match refuses || self.is_locked.load(Ordering::SeqCst) {
            true => Err(SecretError("it is locked".to_owned())),
            false => Ok(()),
        }
    }
}

impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.check(name)?;
        self.entries.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        self.check(name)?;
        self.entries.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        self.check(name)?;
        self.entries.delete(name)
    }
}

struct Computer {
    setup: Setup,
    keychain: Arc<Keychain>,
}

impl Computer {
    /// Ada is the first account. The others exist on the server only.
    fn new() -> Self {
        let setup = Setup::new();
        setup.server.set_rules(Rules {
            leads_in: true,
            ..Rules::default()
        });
        for email in [OTHER, THIRD] {
            let device = setup.device();
            device.register(email, &password(PASSWORD), "").unwrap();
        }
        let this = Self {
            setup,
            keychain: Arc::default(),
        };
        let first = this.client(AccountSlot::First);
        first.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
        this
    }

    /// A client as the next start of the app makes it.
    fn client(&self, slot: AccountSlot) -> Client {
        let server = Arc::new(self.setup.server.clone());
        let secrets = Arc::clone(&self.keychain);
        Client::with_slot(options(server, secrets, self.setup.clock.clone()), slot)
    }

    fn of(&self, user: &UserId) -> Client {
        self.client(AccountSlot::Of(user.clone()))
    }

    fn sign_in(&self, slot: AccountSlot, email: &str) -> sync_client::Result<UserId> {
        let client = self.client(slot);
        let sign_in = client.sign_in_with_browser(BrowserPage::SignIn).unwrap();
        let back = self.setup.server.browse(sign_in.page(), email, PASSWORD);
        let back = back.unwrap();
        let (_, code) = back.split_once("code=").unwrap();
        let code = code.split('&').next().unwrap();
        sign_in.finish_with(code).map(|account| account.user_id)
    }

    fn listed(&self) -> Vec<String> {
        let list = self.client(AccountSlot::First).other_accounts().unwrap();
        list.into_iter().map(|known| known.email).collect()
    }
}

fn email(client: &Client) -> Option<String> {
    client.account().unwrap().map(|account| account.email)
}

#[test]
fn each_account_of_a_server_keeps_its_own_session() {
    let computer = Computer::new();
    let eve = computer.sign_in(AccountSlot::New, OTHER).unwrap();
    assert_eq!(computer.listed(), [OTHER]);
    let (first, second) = (computer.client(AccountSlot::First), computer.of(&eve));
    assert_eq!(email(&first).as_deref(), Some(EMAIL));
    assert_eq!(email(&second).as_deref(), Some(OTHER));
    assert_ne!(first.device_id().unwrap(), second.device_id().unwrap());

    for known in [EMAIL, OTHER] {
        computer.sign_in(AccountSlot::New, known).unwrap();
        assert_eq!(computer.listed(), [OTHER], "{known} twice");
        assert!(first.vaults().is_ok() && second.vaults().is_ok());
    }
    let ada = first.account().unwrap().unwrap().user_id;
    let of_ada = first.only_for(ada);
    first.sign_out(false).unwrap();
    assert!(second.vaults().is_ok());
    assert_eq!(email(&computer.of(&eve)).as_deref(), Some(OTHER));
    first.sign_in(THIRD, &password(PASSWORD)).unwrap();
    assert!(first.vaults().is_ok());
    assert!(matches!(of_ada.vaults(), Err(Error::SignedOut)));
    assert_eq!(email(&of_ada), None);

    second.sign_out(false).unwrap();
    assert!(computer.listed().is_empty());
    assert_eq!(email(&first).as_deref(), Some(THIRD));
    let slot = AccountSlot::Of(eve.clone());
    let wrong = computer.sign_in(slot.clone(), THIRD);
    assert!(matches!(wrong, Err(Error::OtherAccount)));
    assert_eq!(email(&computer.of(&eve)), None);
    computer.sign_in(slot, OTHER).unwrap();
    assert!(computer.of(&eve).vaults().is_ok());
    assert_eq!(computer.listed(), [OTHER]);
}

#[test]
fn a_keychain_that_fails_half_way_loses_no_account() {
    let computer = Computer::new();
    let keychain = &computer.keychain;
    keychain.refuses_list.store(true, Ordering::SeqCst);
    let unlisted = computer.sign_in(AccountSlot::New, OTHER);
    assert!(matches!(unlisted, Err(Error::Secrets(_))));
    keychain.refuses_list.store(false, Ordering::SeqCst);
    assert!(computer.listed().is_empty());
    let eve = computer.sign_in(AccountSlot::New, OTHER).unwrap();
    assert_eq!(computer.listed(), [OTHER]);
    assert!(computer.of(&eve).vaults().is_ok());

    keychain.entries.delete(LIST).unwrap();
    let second = computer.of(&eve);
    second.list_account().unwrap();
    assert_eq!(computer.listed(), [OTHER]);

    keychain.is_locked.store(true, Ordering::SeqCst);
    for slot in [AccountSlot::First, AccountSlot::Of(eve.clone())] {
        let account = computer.client(slot).account();
        assert!(matches!(account, Err(Error::Secrets(_))));
    }
    let list = computer.client(AccountSlot::First).other_accounts();
    assert!(matches!(list, Err(Error::Secrets(_))));
    let refused = computer.sign_in(AccountSlot::New, THIRD);
    assert!(matches!(refused, Err(Error::Secrets(_))));
    keychain.is_locked.store(false, Ordering::SeqCst);
    assert_eq!(email(&computer.of(&eve)).as_deref(), Some(OTHER));

    computer.setup.server.revoke_sessions();
    assert!(matches!(second.vaults(), Err(Error::SignedOut)));
    assert_eq!(email(&computer.of(&eve)), None);
    assert_eq!(computer.listed(), [OTHER], "it says who has to sign in");
}
