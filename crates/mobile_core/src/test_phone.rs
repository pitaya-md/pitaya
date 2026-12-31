//! What a phone gives the core, for tests.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use sync_test_server::TestServer;

use crate::{KeychainFailure, PhoneKeychain, Server};

#[derive(Default)]
pub struct Keychain(Mutex<HashMap<String, Vec<u8>>>);

impl PhoneKeychain for Keychain {
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, KeychainFailure> {
        Ok(self.0.lock().unwrap().get(&name).cloned())
    }

    fn write(&self, name: String, value: Vec<u8>) -> Result<(), KeychainFailure> {
        self.0.lock().unwrap().insert(name, value);
        Ok(())
    }

    fn remove(&self, name: String) -> Result<(), KeychainFailure> {
        self.0.lock().unwrap().remove(&name);
        Ok(())
    }
}

pub fn connect(server: &TestServer, keychain: &Arc<Keychain>) -> Server {
    let transport = Arc::new(server.clone());
    let (name, system) = ("Phone".to_owned(), "ios".to_owned());
    Server::over(
        "https://sync.invalid",
        name,
        system,
        keychain.clone(),
        transport,
    )
    .unwrap()
}
