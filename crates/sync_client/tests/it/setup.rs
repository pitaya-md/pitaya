use std::sync::Arc;

use secrets::{MemorySecrets, Password, SecretStore};
use sync::{VaultId, VaultKey, wire::EncryptionMode};
use sync_client::{
    Client, ClientOptions, Clock, DeviceInfo, NewVault, SignedIn, Transport, VaultFiles,
};
use sync_test_server::{TestClock, TestServer};

pub const EMAIL: &str = "ada@example.org";
pub const PASSWORD: &str = "correct horse batería";

pub fn password(text: &str) -> Password {
    Password::new(text.to_owned())
}

pub struct Setup {
    pub clock: Arc<TestClock>,
    pub server: TestServer,
}

impl Setup {
    pub fn new() -> Self {
        let clock = Arc::new(TestClock::default());
        Self {
            server: TestServer::new(clock.clone()),
            clock,
        }
    }

    pub fn device(&self) -> Client {
        self.device_with(Arc::new(MemorySecrets::default()))
    }

    pub fn device_with(&self, secrets: Arc<dyn SecretStore>) -> Client {
        client(Arc::new(self.server.clone()), secrets, self.clock.clone())
    }

    pub fn registered(&self) -> (Client, SignedIn) {
        let device = self.device();
        let signed_in = device.register(EMAIL, &password(PASSWORD), "Ada").unwrap();
        (device, signed_in)
    }
}

pub fn client(
    transport: Arc<dyn Transport>,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn Clock>,
) -> Client {
    client_of("https://sync.invalid", transport, secrets, clock)
}

pub fn connected(server: &str, transport: Arc<dyn Transport>, clock: Arc<dyn Clock>) -> Client {
    client_of(server, transport, Arc::new(MemorySecrets::default()), clock)
}

fn client_of(
    server: &str,
    transport: Arc<dyn Transport>,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn Clock>,
) -> Client {
    Client::new(ClientOptions {
        server: server.parse().unwrap(),
        ..options(transport, secrets, clock)
    })
}

pub fn options(
    transport: Arc<dyn Transport>,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn Clock>,
) -> ClientOptions {
    ClientOptions {
        server: "https://sync.invalid".parse().unwrap(),
        device: DeviceInfo {
            name: "Test computer".to_owned(),
            kind: "macos".to_owned(),
        },
        transport,
        secrets,
        clock,
    }
}

pub fn new_vault(device: &Client) -> (VaultId, VaultKey) {
    let vault = VaultId::new("vault");
    device
        .create_vault(&NewVault {
            id: &vault,
            name: "Notes",
            encryption_mode: EncryptionMode::EndToEnd,
            team: None,
        })
        .unwrap();
    let key = device.create_vault_key(&vault).unwrap();
    (vault, key)
}

pub fn new_files(device: &Client) -> VaultFiles {
    let (vault, key) = new_vault(device);
    VaultFiles::new(device.clone(), vault, key)
}
