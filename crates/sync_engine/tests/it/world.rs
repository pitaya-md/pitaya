use std::{
    collections::BTreeMap,
    fs,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{MAIN_SEPARATOR, Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, SystemTime},
};

use async_channel::Receiver;
use rusqlite::Connection;
use secrets::{MemorySecrets, Password, SecretStore};
use sync::{SyncPreferences, VaultId, VaultKey, wire::EncryptionMode};
use sync_client::{
    Client, ClientOptions, Clock, DeviceInfo, NewVault, Request, Response, Transport,
    TransportError, VaultFiles, VaultKeyAccess,
};
use sync_engine::{Engine, EngineOptions, NoOpenNotes, OpenNotes, Phase};
use sync_test_server::{TestClock, TestServer};
use tempfile::TempDir;
use vault::{Vault, VaultEvent, VaultPath};

pub const SERVER: &str = "https://sync.invalid";
pub const OWNER: &str = "ada@example.org";
pub const MEMBER: &str = "bob@example.org";
pub const PASSWORD: &str = "correct horse battery";
pub const SESSIONS: usize = 4;

/// A server with a vault, and devices that are signed in. Passwords are slow to check, so all tests
/// start from copies of it. The last device belongs to another member.
struct Base {
    server: TestServer,
    sessions: Vec<Vec<u8>>,
}

fn base() -> &'static Base {
    static BASE: OnceLock<Base> = OnceLock::new();
    BASE.get_or_init(|| {
        let clock = Arc::new(TestClock::default());
        let server = TestServer::new(clock.clone());
        let mut sessions = Vec::new();
        let connect = |number| {
            let secrets = Arc::new(MemorySecrets::default());
            let id = format!(r#"{{"device_id": "device-{number}"}}"#);
            secrets.set(SERVER, id.as_bytes()).unwrap();
            let transport = Arc::new(server.clone());
            (
                client(number, transport, secrets.clone(), clock.clone()),
                secrets,
            )
        };
        let password = Password::new(PASSWORD.to_owned());
        let vault = vault_id();
        let (owner, owner_secrets) = connect(0);
        owner.register(OWNER, &password, "Ada").unwrap();
        owner
            .create_vault(&NewVault {
                id: &vault,
                name: "Notes",
                encryption_mode: EncryptionMode::EndToEnd,
                team: None,
            })
            .unwrap();
        let key = owner.create_vault_key(&vault).unwrap();
        sessions.push(owner_secrets);
        for number in 1..SESSIONS - 1 {
            let (device, secrets) = connect(number);
            device.sign_in(OWNER, &password).unwrap();
            sessions.push(secrets);
        }
        let (member, secrets) = connect(SESSIONS - 1);
        member.register(MEMBER, &password, "Bob").unwrap();
        let (invite, _) = server.invite(&vault, MEMBER, "editor", "");
        member.accept_invite(&invite).unwrap();
        for pending in owner.pending_vault_keys(&vault).unwrap().items {
            owner
                .grant_vault_key(&vault, &key, &pending.user_id, &pending.public_key.unwrap())
                .unwrap();
        }
        sessions.push(secrets);
        Base {
            server,
            sessions: sessions
                .iter()
                .map(|secrets| secrets.get(SERVER).unwrap().unwrap().to_vec())
                .collect(),
        }
    })
}

/// What the keychain of a device holds.
pub fn session(number: usize) -> Vec<u8> {
    base().sessions[number].clone()
}

pub fn vault_id() -> VaultId {
    VaultId::new("vault")
}

pub fn client(
    number: usize,
    transport: Arc<dyn Transport>,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn Clock>,
) -> Client {
    Client::new(ClientOptions {
        server: SERVER.parse().unwrap(),
        device: DeviceInfo {
            name: format!("Computer {number}"),
            kind: "macos".to_owned(),
        },
        transport,
        secrets,
        clock,
    })
}

/// Stops a device in the middle of its work, after a number of steps.
#[derive(Default)]
pub struct Fuse(AtomicI64);

/// The payload of the panic that stands for a crash.
struct Crash;

impl Fuse {
    pub fn light(&self, steps: i64) {
        self.0.store(steps, Ordering::SeqCst);
    }

    fn burn(&self) {
        if self.0.load(Ordering::SeqCst) > 0 && self.0.fetch_sub(1, Ordering::SeqCst) == 1 {
            resume_unwind(Box::new(Crash));
        }
    }
}

struct Fragile<T> {
    inner: T,
    fuse: Arc<Fuse>,
}

impl Transport for Fragile<TestServer> {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        self.fuse.burn();
        let response = self.inner.send(request);
        self.fuse.burn();
        response
    }
}

impl Clock for Fragile<Arc<TestClock>> {
    fn now(&self) -> SystemTime {
        self.fuse.burn();
        self.inner.now()
    }

    fn sleep(&self, duration: Duration) {
        self.inner.sleep(duration);
    }
}

pub struct World {
    pub server: TestServer,
    pub clock: Arc<TestClock>,
}

impl World {
    pub fn new() -> Self {
        let clock = Arc::new(TestClock::default());
        Self {
            server: base().server.fork(clock.clone()),
            clock,
        }
    }

    /// A device that nobody signed in on.
    pub fn stranger(&self) -> Client {
        let secrets = Arc::new(MemorySecrets::default());
        client(
            SESSIONS,
            Arc::new(self.server.clone()),
            secrets,
            self.clock.clone(),
        )
    }

    /// Devices 0 to 2 belong to the owner of the vault, and 3 belongs to another member.
    pub fn device(&self, number: usize) -> Device {
        self.device_in(number, tempfile::tempdir().unwrap())
    }

    pub fn device_in(&self, number: usize, folder: TempDir) -> Device {
        let fuse = Arc::new(Fuse::default());
        let secrets = Arc::new(MemorySecrets::default());
        secrets.set(SERVER, &base().sessions[number]).unwrap();
        let transport = Arc::new(Fragile {
            inner: self.server.clone(),
            fuse: fuse.clone(),
        });
        let clock = Arc::new(Fragile {
            inner: self.clock.clone(),
            fuse: fuse.clone(),
        });
        let client = client(number, transport, secrets, clock);
        let VaultKeyAccess::Open(key) = client.vault_key(&vault_id()).unwrap() else {
            panic!("the vault has a key");
        };
        let info = folder.path().join(".pitaya/vault.json");
        if !info.exists() {
            fs::create_dir_all(info.parent().unwrap()).unwrap();
            fs::write(info, format!(r#"{{"id": "vault-{number}"}}"#)).unwrap();
        }
        let (vault, events) = Vault::open_unwatched(folder.path()).unwrap();
        Device {
            number,
            folder,
            fuse,
            client,
            key,
            vault: Some(vault),
            events,
            engine: None,
            preferences: SyncPreferences::default(),
            heard: Vec::new(),
            notes: Arc::new(|| Box::new(NoOpenNotes)),
        }
    }

    pub fn wait(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    /// Lets the devices sync until none has anything left to do.
    pub fn settle(&self, devices: &mut [Device]) {
        let mut quiet = 0;
        for _ in 0..600 {
            let mut is_quiet = true;
            for device in devices.iter_mut() {
                let wait = device.tick();
                let phase = device.engine().status().phase;
                is_quiet &= wait > Duration::ZERO && phase == Phase::UpToDate;
            }
            quiet = if is_quiet { quiet + 1 } else { 0 };
            if quiet == 4 {
                return;
            }
            self.wait(if is_quiet { 31 } else { 2 });
        }
        let states: Vec<_> = devices
            .iter_mut()
            .map(|device| device.engine().status())
            .collect();
        panic!("the devices do not come to rest: {states:#?}");
    }
}

pub struct Device {
    pub number: usize,
    pub folder: TempDir,
    pub fuse: Arc<Fuse>,
    pub client: Client,
    pub key: VaultKey,
    vault: Option<Vault>,
    pub events: Receiver<VaultEvent>,
    pub engine: Option<Engine>,
    pub preferences: SyncPreferences,
    /// The files in `.pitaya/` whose changes the vault reported.
    pub heard: Vec<VaultPath>,
    pub notes: Arc<dyn Fn() -> Box<dyn OpenNotes>>,
}

impl Device {
    pub fn vault(&self) -> &Vault {
        self.vault.as_ref().unwrap()
    }

    pub fn root(&self) -> &Path {
        self.folder.path()
    }

    pub fn files(&self) -> VaultFiles {
        VaultFiles::new(self.client.clone(), vault_id(), self.key.clone())
    }

    pub fn engine(&mut self) -> &mut Engine {
        if self.engine.is_none() {
            let engine = Engine::open(EngineOptions {
                vault: self.vault().clone(),
                files: self.files(),
                preferences: self.preferences.clone(),
                notes: (self.notes)(),
                uploads_at_once: 1,
            });
            self.engine = Some(engine.unwrap());
        }
        self.engine.as_mut().unwrap()
    }

    /// One step of the engine.
    pub fn tick(&mut self) -> Duration {
        self.attempt(|device| {
            device.engine();
            while let Ok(event) = device.events.try_recv() {
                if let VaultEvent::ConfigChanged(paths) = &event {
                    device.heard.extend_from_slice(paths);
                }
                device.engine().vault_changed(&event);
            }
            device.engine().tick()
        })
        .unwrap_or_default()
    }

    /// Runs `work`, which a lit fuse can end. That restarts the device and returns `None`.
    pub fn attempt<R>(&mut self, work: impl FnOnce(&mut Self) -> R) -> Option<R> {
        match catch_unwind(AssertUnwindSafe(|| work(self))) {
            Ok(result) => Some(result),
            Err(panic) if panic.is::<Crash>() => {
                self.restart();
                None
            }
            Err(panic) => resume_unwind(panic),
        }
    }

    pub fn restart(&mut self) {
        self.close();
        self.reopen();
    }

    pub fn close(&mut self) {
        self.fuse.light(0);
        self.engine = None;
        self.vault = None;
    }

    pub fn reopen(&mut self) {
        let (vault, events) = Vault::open_unwatched(self.folder.path()).unwrap();
        self.vault = Some(vault);
        self.events = events;
    }

    pub fn write(&self, path: &str, text: &str) {
        let path = place(path);
        match self.vault().read_bytes(&path) {
            Ok(blob) => self
                .vault()
                .replace(&path, blob.revision, text.as_bytes())
                .unwrap(),
            Err(_) => self.vault().create(&path, text).unwrap(),
        };
    }

    pub fn delete(&self, path: &str) {
        self.vault().delete(&place(path)).unwrap();
    }

    pub fn rename(&self, from: &str, to: &str) {
        self.vault().rename(&place(from), &place(to)).unwrap();
    }

    pub fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap()
    }

    /// How many texts the state of sync keeps for changes that were not sent.
    pub fn starts(&self) -> usize {
        let state = Connection::open(self.root().join(".pitaya/sync.db")).unwrap();
        let count = "SELECT count(*) FROM start";
        state.query_row(count, [], |row| row.get(0)).unwrap()
    }

    /// Every file that a person sees, with its content.
    pub fn tree(&self) -> BTreeMap<String, String> {
        let mut tree = BTreeMap::new();
        collect(self.root(), self.root(), &mut tree);
        tree
    }

    /// Every file on the server.
    pub fn remote_tree(&self) -> BTreeMap<String, String> {
        let files = self.files();
        let index = files.list().unwrap();
        assert!(index.files.rejected.is_empty());
        let open = |path: &sync::SyncPath| files.download(path, None).unwrap().bytes;
        index
            .files
            .items
            .iter()
            .map(|file| {
                let text = String::from_utf8_lossy(&open(&file.path)).into_owned();
                (file.path.to_string(), text)
            })
            .collect()
    }
}

pub fn place(path: &str) -> VaultPath {
    VaultPath::parse(path).unwrap()
}

fn collect(root: &Path, folder: &Path, tree: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let location: PathBuf = entry.unwrap().path();
        let relative = location.strip_prefix(root).unwrap();
        if relative.starts_with(".pitaya") || relative.starts_with(".trash") {
            continue;
        }
        if location.is_dir() {
            collect(root, &location, tree);
        } else {
            let text = String::from_utf8_lossy(&fs::read(&location).unwrap()).into_owned();
            tree.insert(
                relative.to_str().unwrap().replace(MAIN_SEPARATOR, "/"),
                text,
            );
        }
    }
}
