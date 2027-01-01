//! What a phone gives the core, for tests.

use std::{
    collections::HashMap,
    fs,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use serde_json::Value;
use sync_client::SystemClock;
use sync_test_server::{Rules, TestServer};

use crate::{
    KeychainFailure, OpenVault, PhoneKeychain, Protection, Server, vault_sync::SyncListener,
};

#[derive(Default)]
pub struct Keychain(Mutex<HashMap<String, Vec<u8>>>);

impl PhoneKeychain for Keychain {
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, KeychainFailure> {
        Ok(self.0.lock().get(&name).cloned())
    }

    fn write(&self, name: String, value: Vec<u8>) -> Result<(), KeychainFailure> {
        self.0.lock().insert(name, value);
        Ok(())
    }

    fn remove(&self, name: String) -> Result<(), KeychainFailure> {
        self.0.lock().remove(&name);
        Ok(())
    }
}

pub fn connect(server: &TestServer, keychain: &Arc<Keychain>) -> Server {
    connect_to("https://sync.invalid", server, keychain)
}

fn connect_to(url: &str, server: &TestServer, keychain: &Arc<Keychain>) -> Server {
    let transport = Arc::new(server.clone());
    let (name, system) = ("Phone".to_owned(), "ios".to_owned());
    Server::over(url, name, system, keychain.clone(), transport).unwrap()
}

/// The first phone of an account makes the account.
pub fn signed_in(server: &TestServer, email: &str, is_first: bool) -> Server {
    let phone = connect(server, &Arc::default());
    let page = phone.begin_sign_in(is_first).unwrap();
    let link = server.browse(&page, email, "a long password").unwrap();
    phone.finish_sign_in(&link).unwrap();
    phone
}

pub const EMAIL: &str = "ada@example.org";
pub const PASSWORD: &str = "a long password";
pub const VAULT: &str = "0193d1c2-0000-7000-8000-000000000001";
pub const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Heard(pub Mutex<Vec<Value>>);

impl SyncListener for Heard {
    fn tell(&self, event: String) {
        self.0.lock().push(serde_json::from_str(&event).unwrap());
    }
}

impl Heard {
    pub fn last(&self, kind: &str) -> Value {
        let events = self.0.lock();
        let last = events.iter().rfind(|event| event["type"] == kind);
        last.cloned().unwrap_or_default()
    }
}

pub struct Phone {
    pub folder: tempfile::TempDir,
    pub vault: OpenVault,
    pub server: Arc<Server>,
    pub heard: Arc<Heard>,
}

impl Phone {
    /// Live notes need an address that the phone can open.
    pub fn new(server: &TestServer, url: &str) -> Self {
        let core = connect_to(url, server, &Arc::default());
        let page = core.begin_sign_in(false).unwrap();
        let link = server.browse(&page, EMAIL, PASSWORD).unwrap();
        core.finish_sign_in(&link).unwrap();
        let folder = tempfile::tempdir().unwrap();
        Self {
            vault: OpenVault::new(folder.path().to_str().unwrap()).unwrap(),
            folder,
            server: Arc::new(core),
            heard: Arc::default(),
        }
    }

    pub fn start(&self, old_state: Option<String>) {
        let (server, heard) = (self.server.clone(), self.heard.clone());
        let started = self
            .vault
            .start_sync(server, VAULT.to_owned(), old_state, heard);
        started.unwrap();
    }

    pub fn write(&self, path: &str, text: &str) {
        self.vault.write_text(path, text, false).unwrap();
    }

    pub fn text(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.path().join(path)).ok()
    }

    pub fn status(&self) -> Value {
        self.heard.last("status")
    }
}

pub fn wait_until(what: &str, is_true: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_true() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn server() -> TestServer {
    let server = TestServer::new(Arc::new(SystemClock));
    server.set_rules(Rules {
        leads_in: true,
        ..Rules::default()
    });
    server
}

pub fn two_phones(server: &TestServer) -> [Phone; 2] {
    two_phones_at(server, "https://sync.invalid")
}

pub fn two_phones_at(server: &TestServer, url: &str) -> [Phone; 2] {
    let phones = [Phone::new(server, url), Phone::new(server, url)];
    let created = phones[0]
        .server
        .create_vault(VAULT.to_owned(), "Notes", Protection::Standard);
    created.unwrap();
    phones
}
