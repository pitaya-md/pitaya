use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use async_channel::Receiver;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use secrets::{MemorySecrets, Password};
use settings_ui::{SettingsWindow, open_settings};
use sync::{
    Access, AccessLevel, PathRule, Principal, Role, RuleEntry, SyncPreferences,
    wire::EncryptionMode,
};
use sync_client::{
    AccountSlot, Client, ClientOptions, DeviceInfo, NewInvite, Request, Response, ServerUrl,
    SystemClock, Transport, TransportError, VaultKeyAccess,
};
use sync_engine::{
    Engine, EngineOptions, NoOpenNotes, Phase, Sync,
    link::{self, Server},
};
use sync_test_server::TestServer;
use sync_ui::{AccountState, SyncServices, VaultSync};
use tempfile::TempDir;
use test_window::{TestWindow, vault_path};
use vault::{Vault, VaultEvent};
use workspace::{AppStore, Commands, open_app_link};

pub const EMAIL: &str = "ada@example.org";
pub const PLANS: &str = "https://sync.invalid/plans";
/// An address where nothing answers.
pub const NO_SERVER: &str = "https://nobody.invalid";
pub const PASSWORD: &str = "correct horse battery";

pub fn address() -> ServerUrl {
    "https://sync.invalid".parse().unwrap()
}

fn device(name: &str) -> DeviceInfo {
    DeviceInfo {
        name: name.to_owned(),
        kind: "macos".to_owned(),
    }
}

pub fn server() -> TestServer {
    TestServer::new(Arc::new(SystemClock))
}

/// The engine works on a thread of its own, so tests wait for it.
pub fn until(what: &str, mut is_done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is_done() {
        assert!(Instant::now() < end, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A network in which one answer can take long.
pub struct Network {
    server: TestServer,
    /// How many more times the engine panics when it asks the server.
    pub defects: AtomicUsize,
    pub is_offline: AtomicBool,
    /// Whether the next answer waits.
    is_slow: AtomicBool,
    waiting: Mutex<bool>,
    moves: Condvar,
}

impl Network {
    pub fn new(server: &TestServer) -> Arc<Self> {
        Arc::new(Self {
            server: server.clone(),
            defects: AtomicUsize::new(0),
            is_offline: AtomicBool::new(false),
            is_slow: AtomicBool::new(false),
            waiting: Mutex::new(false),
            moves: Condvar::new(),
        })
    }
}

impl Transport for Network {
    fn send(&self, request: Request) -> Result<Response, TransportError> {
        if request.url.starts_with(NO_SERVER) || self.is_offline.load(Ordering::SeqCst) {
            return Err(TransportError::Failed("nothing answers".to_owned()));
        }
        if thread::current().name() == Some("sync") {
            let left = |defects: usize| defects.checked_sub(1);
            let is_broken = self
                .defects
                .try_update(Ordering::SeqCst, Ordering::SeqCst, left)
                .is_ok();
            assert!(!is_broken, "a defect in the engine");
        }
        let listens = request.url.contains("/events");
        let response = self.server.send(request);
        if !listens && self.is_slow.swap(false, Ordering::SeqCst) {
            let mut waiting = self.waiting.lock().unwrap();
            *waiting = true;
            drop(self.moves.wait_while(waiting, |waiting| *waiting));
        }
        response
    }
}

pub fn services(server: &TestServer) -> SyncServices {
    services_over(Network::new(server), Arc::default())
}

fn services_over(transport: Arc<Network>, secrets: Arc<MemorySecrets>) -> SyncServices {
    SyncServices {
        official: Some(address()),
        plans: Some(PLANS.into()),
        device: device("This Computer"),
        transport,
        secrets,
        clock: Arc::new(SystemClock),
    }
}

/// The app on a vault.
pub struct ThisComputer {
    server: TestServer,
    pub window: TestWindow,
}

impl ThisComputer {
    pub fn new(server: &TestServer, files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        Self::with_secrets(server, files, Arc::default(), cx)
    }

    pub fn over(network: Arc<Network>, files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        Self::with_network(network, files, Arc::default(), cx)
    }

    /// The app on a computer where people signed in before.
    pub fn with_accounts(
        server: &TestServer,
        emails: &[&str],
        files: &[(&str, &str)],
        cx: &mut TestAppContext,
    ) -> Self {
        let secrets = Arc::<MemorySecrets>::default();
        for (number, email) in emails.iter().enumerate() {
            let slot = match number {
                0 => AccountSlot::First,
                _ => AccountSlot::New,
            };
            let options = ClientOptions {
                server: address(),
                device: device("This Computer"),
                transport: Arc::new(server.clone()),
                secrets: secrets.clone(),
                clock: Arc::new(SystemClock),
            };
            let client = Client::with_slot(options, slot);
            let password = Password::new(PASSWORD.to_owned());
            client.sign_in(email, &password).unwrap();
        }
        Self::with_secrets(server, files, secrets, cx)
    }

    fn with_secrets(
        server: &TestServer,
        files: &[(&str, &str)],
        secrets: Arc<MemorySecrets>,
        cx: &mut TestAppContext,
    ) -> Self {
        Self::with_network(Network::new(server), files, secrets, cx)
    }

    fn with_network(
        network: Arc<Network>,
        files: &[(&str, &str)],
        secrets: Arc<MemorySecrets>,
        cx: &mut TestAppContext,
    ) -> Self {
        let server = network.server.clone();
        let services = services_over(network, secrets);
        let init = |cx: &mut gpui::App| {
            cx.set_global(services);
            history_ui::init(cx).unwrap();
            sync_ui::init(cx).unwrap();
        };
        Self {
            server,
            window: TestWindow::new(files, init, cx),
        }
    }

    fn sync(&self, cx: &TestAppContext) -> Entity<VaultSync> {
        let vault = self.window.vault(cx);
        cx.read(|cx| VaultSync::of_config(vault.read(cx).config(), cx).unwrap())
    }

    pub fn summary(&self, cx: &TestAppContext) -> Option<String> {
        let sync = self.sync(cx);
        let summary = sync.read_with(cx, |sync, _| sync.summary());
        summary.map(|summary| summary.text.to_string())
    }

    /// Changes what the signed-in person may do in the vault.
    pub fn set_access(&self, server: &TestServer, access: Access, cx: &TestAppContext) {
        let link = |sync: &VaultSync, _: &gpui::App| sync.link().unwrap().vault.clone();
        let vault = self.sync(cx).read_with(cx, link).unwrap();
        server.set_access(&vault, EMAIL, access);
    }

    pub fn can_write(&self, path: &str, cx: &TestAppContext) -> bool {
        self.window.vault(cx).read_with(cx, |open, _| {
            let vault = open.vault();
            vault.may_write(&vault_path(path))
        })
    }

    /// The other folder of this computer that keeps sync off here.
    pub fn other_folder(&self, cx: &TestAppContext) -> Option<PathBuf> {
        let other = |sync: &VaultSync, _: &gpui::App| sync.other_folder().map(Path::to_owned);
        self.sync(cx).read_with(cx, other)
    }

    /// Whether the app may change the notes while the vault is not open.
    pub fn has_full_access(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| AppStore::state(cx).vaults[0].has_full_access)
    }

    pub fn unlink(&self, cx: &mut TestAppContext) {
        self.sync(cx).update(cx, VaultSync::unlink);
    }

    pub fn exclude(&self, path: &str, cx: &mut TestAppContext) {
        self.sync(cx).update(cx, |sync, cx| sync.exclude(path, cx));
    }

    pub fn wait_until(
        &self,
        what: &str,
        is_so: impl Fn(&Self, &mut TestAppContext) -> bool,
        cx: &mut TestAppContext,
    ) {
        until(what, || {
            cx.run_until_parked();
            is_so(self, cx)
        });
    }

    /// Closes the vault and opens it again in the same window.
    pub fn open_again(&self, cx: &mut TestAppContext) {
        let elsewhere = tempfile::tempdir().unwrap();
        let open = |root: &Path, cx: &mut TestAppContext| {
            let root = root.canonicalize().unwrap();
            let shell = self.window.shell;
            until("the vault", || {
                shell
                    .update(cx, |shell, window, cx| {
                        shell.open(root.clone(), window, cx);
                    })
                    .unwrap();
                cx.run_until_parked();
                let vault = self.window.vault(cx);
                vault.read_with(cx, |open, _| open.vault().location() == root)
            });
        };
        open(elsewhere.path(), cx);
        open(self.window.folder.path(), cx);
    }

    pub fn account_state(&self, cx: &TestAppContext) -> AccountState {
        self.sync(cx).read_with(cx, |sync, cx| {
            sync.account().unwrap().read(cx).state().clone()
        })
    }

    pub fn run(&self, command: &str, cx: &mut TestAppContext) {
        self.window.update(cx, |_, window, cx| {
            let command = Commands::get(command, cx).unwrap();
            window.dispatch_action(command.action().boxed_clone(), cx);
        });
        cx.run_until_parked();
    }

    pub fn wait_for_summary(&self, text: &str, cx: &mut TestAppContext) {
        until(text, || {
            cx.run_until_parked();
            self.summary(cx).as_deref() == Some(text)
        });
    }

    /// Waits for something in the window of the vault.
    pub fn wait_to_see(&self, name: &'static str, cx: &mut TestAppContext) {
        until(name, || {
            cx.run_until_parked();
            self.window.shows(name, cx)
        });
    }

    /// Opens the page of the settings window about the sync of the vault.
    pub fn page(&self, cx: &mut TestAppContext) -> Screen<'static> {
        self.settings("sync", cx)
    }

    pub fn content_page(&self, cx: &mut TestAppContext) -> Screen<'static> {
        self.settings("sync.content", cx)
    }

    /// Opens the settings window on the list of vaults.
    pub fn vaults_page(&self, cx: &mut TestAppContext) -> Screen<'static> {
        self.settings(settings::Page::Vaults.id(), cx)
    }

    pub fn account_page(&self, cx: &mut TestAppContext) -> Screen<'static> {
        self.settings("account", cx)
    }

    fn settings(&self, page: &str, cx: &mut TestAppContext) -> Screen<'static> {
        cx.update(|cx| {
            settings_ui::init(cx);
            cx.reset_prompt_builder();
            open_settings(Some(page), cx);
        });
        cx.run_until_parked();
        let mut windows = cx.windows().into_iter();
        let settings = windows.find_map(|window| window.downcast::<SettingsWindow>());
        let cx = VisualTestContext::from_window(settings.unwrap().into(), cx).into_mut();
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(size(px(900.), px(1600.)));
        cx.run_until_parked();
        let mut screen = Screen {
            cx,
            server: self.server.clone(),
        };
        if screen.shows("sync.setup") {
            screen.cx.simulate_keystrokes("escape");
            screen.cx.run_until_parked();
        }
        screen
    }
}

/// A window of the settings.
pub struct Screen<'a> {
    pub server: TestServer,
    pub cx: &'a mut VisualTestContext,
}

impl Screen<'_> {
    /// Goes to the browser and back.
    pub fn sign_in_as(&mut self, email: &str, password: &str) {
        self.click("sync.sign-in");
        self.wait_for("sync.has-code");
        self.come_back_as(email, password);
    }

    /// Does in the browser what the person would.
    pub fn come_back_as(&mut self, email: &str, password: &str) {
        let back = self.answer_of_the_page(email, password);
        let (host, path) = back
            .strip_prefix("http://")
            .and_then(|back| back.split_once('/'))
            .unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        stream.read_to_string(&mut String::new()).unwrap();
    }

    pub fn answer_of_the_page(&self, email: &str, password: &str) -> String {
        let page = self.opened_address().unwrap();
        self.server.browse(&page, email, password).unwrap()
    }

    /// Answers the question of a private vault.
    pub fn enter_password(&mut self, password: &str) {
        self.wait_for("sync.unlock-password");
        self.fill("sync.unlock-password", password);
        self.click("sync.unlock");
    }

    pub fn shows(&mut self, name: &'static str) -> bool {
        self.cx.run_until_parked();
        self.cx.update(|window, _| window.refresh());
        self.cx.debug_bounds(name).is_some()
    }

    pub fn wait_for(&mut self, name: &'static str) {
        until(name, || self.shows(name));
    }

    pub fn click(&mut self, name: &'static str) {
        assert!(self.shows(name), "{name} is not on the page");
        let place = self.cx.debug_bounds(name).unwrap().center();
        self.cx.simulate_click(place, Modifiers::none());
        self.cx.run_until_parked();
    }

    pub fn fill(&mut self, name: &'static str, text: &str) {
        self.click(name);
        let select_all = if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        };
        self.cx.simulate_keystrokes(select_all);
        self.cx.simulate_input(text);
    }

    pub fn answer(&mut self, button: &str) {
        self.cx.simulate_prompt_answer(button);
        self.cx.run_until_parked();
    }

    pub fn open_link(&mut self, link: &str) {
        self.cx.update(|_, cx| open_app_link(link, cx));
        self.cx.run_until_parked();
    }

    /// Goes to another app, as for the browser, and back.
    pub fn leave_and_come_back(&mut self) {
        self.cx.deactivate_window();
        self.cx.update(|window, _| window.activate_window());
        self.cx.run_until_parked();
    }

    pub fn opened_address(&self) -> Option<String> {
        self.cx.opened_url()
    }

    /// Opens a menu and chooses the entry in this place, counted from 1.
    pub fn choose_in_menu(&mut self, menu: &'static str, place: usize) {
        self.click(menu);
        for _ in 0..place {
            self.cx.simulate_keystrokes("down");
        }
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
    }

    /// Answers the system's dialog for a folder that is there.
    pub fn choose_folder(&mut self, folder: &Path) {
        self.cx
            .simulate_path_prompt_response(|_| Some(vec![folder.to_owned()]));
        self.cx.run_until_parked();
    }

    /// Answers the system's dialog for a new folder.
    pub fn choose_new_folder(&mut self, folder: &Path) {
        self.cx
            .simulate_new_path_selection(|_| Some(folder.to_owned()));
        self.cx.run_until_parked();
    }

    /// Goes on with the new vault. A file that just came in can still hold it up, and then the page
    /// asks the person to try again.
    pub fn recreate(&mut self) {
        let not_in_sync = "problem: This vault is not in sync now. Wait until it is, and decide \
                           what needs a decision, so that nothing is left out.";
        self.click("sync.recreate");
        self.enter_password(PASSWORD);
        until("sync.replaced", || {
            if self.shows(not_in_sync) {
                self.click("sync.recreate");
            }
            self.shows("sync.replaced")
        });
    }

    pub fn wait_until_gone(&mut self, name: &'static str) {
        until(name, || !self.shows(name));
    }
}

/// The dialog that turns on sync.
impl Screen<'_> {
    /// Opens the dialog, unless it is open.
    pub fn set_up(&mut self) {
        if !self.shows("sync.setup") {
            self.wait_for("sync.set-up");
            self.click("sync.set-up");
        }
    }

    pub fn sign_in(&mut self) {
        self.sign_in_with(PASSWORD);
    }

    pub fn sign_in_with(&mut self, password: &str) {
        self.set_up_as(EMAIL, password);
    }

    pub fn set_up_as(&mut self, email: &str, password: &str) {
        self.set_up();
        self.wait_for("sync.sign-in");
        self.sign_in_as(email, password);
    }

    /// Joins the private vault of another computer.
    pub fn join_the_vault_on_the_server(&mut self) {
        self.choose_the_vault_on_the_server();
        if self.shows("sync.unlock-password") {
            self.enter_password(PASSWORD);
        }
    }

    pub fn choose_the_vault_on_the_server(&mut self) {
        self.set_up();
        self.wait_for("sync.turn-on");
        if !self.shows("sync.vault-0") {
            self.choose_segment("sync.vault-kind", 1, 2);
        }
        self.click("sync.vault-0");
        self.click("sync.turn-on");
    }

    /// Clicks one of the equal parts of a control.
    pub fn choose_segment(&mut self, name: &'static str, place: usize, count: usize) {
        assert!(self.shows(name), "{name} is not on the page");
        let bounds = self.cx.debug_bounds(name).unwrap();
        let part = bounds.size.width / count as f32;
        let x = bounds.left() + part * (place as f32 + 0.5);
        self.cx
            .simulate_click(point(x, bounds.center().y), Modifiers::none());
        self.cx.run_until_parked();
    }
}

pub fn wait_for_file(file: &Path, text: &str, cx: &mut TestAppContext) {
    until("a file", || {
        cx.run_until_parked();
        fs::read_to_string(file).is_ok_and(|now| now == text)
    });
}

/// Makes an account on another computer.
pub fn register(server: &TestServer, email: &str) -> Client {
    let client = Client::new(ClientOptions {
        server: address(),
        device: device("Third Computer"),
        transport: Arc::new(server.clone()),
        secrets: Arc::new(MemorySecrets::default()),
        clock: Arc::new(SystemClock),
    });
    let password = Password::new(PASSWORD.to_owned());
    client.register(email, &password, "Eve").unwrap();
    client
}

/// Another device of the same person, without a window.
pub struct OtherComputer {
    pub client: Client,
    folder: TempDir,
    vault: Vault,
    events: Receiver<VaultEvent>,
    sync: Sync,
}

impl OtherComputer {
    /// Makes the account and its vault.
    pub fn create(server: &TestServer, files: &[(&str, &str)]) -> Self {
        Self::start(server, files, |vault, client, password| {
            client.register(EMAIL, password, "Ada").unwrap();
            link::create(
                vault,
                client,
                &Server::Official,
                "Notes",
                EncryptionMode::EndToEnd,
                None,
            )
            .unwrap();
        })
    }

    /// The same with a vault that the server can read.
    pub fn with_open_vault(server: &TestServer, name: &str, files: &[(&str, &str)]) -> Self {
        Self::start(server, files, |vault, client, password| {
            client.register(EMAIL, password, "Ada").unwrap();
            link::create(
                vault,
                client,
                &Server::Official,
                name,
                EncryptionMode::Managed,
                None,
            )
            .unwrap();
        })
    }

    pub fn join(server: &TestServer, files: &[(&str, &str)]) -> Self {
        Self::start(server, files, |vault, client, password| {
            client.sign_in(EMAIL, password).unwrap();
            let remote = client.vaults().unwrap().remove(0);
            link::join(vault, client, &Server::Official, &remote.id).unwrap();
        })
    }

    fn start(
        server: &TestServer,
        files: &[(&str, &str)],
        connect: impl FnOnce(&Vault, &Client, &Password),
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            fs::write(folder.path().join(path), text).unwrap();
        }
        let client = Client::new(ClientOptions {
            server: address(),
            device: device("Other Computer"),
            transport: Arc::new(server.clone()),
            secrets: Arc::new(MemorySecrets::default()),
            clock: Arc::new(SystemClock),
        });
        let (vault, events) = Vault::open_unwatched(folder.path()).unwrap();
        connect(&vault, &client, &Password::new(PASSWORD.to_owned()));
        let files_there = link::open(&link::read(&vault).unwrap(), &client, &address()).unwrap();
        let engine = Engine::open(EngineOptions {
            vault: vault.clone(),
            files: files_there,
            preferences: SyncPreferences::default(),
            notes: Box::new(NoOpenNotes),
            uploads_at_once: 1,
        });
        let sync = Sync::start(engine.unwrap()).unwrap();
        until("the other computer", || {
            sync.status().phase == Phase::UpToDate
        });
        Self {
            client,
            folder,
            vault,
            events,
            sync,
        }
    }

    /// What another folder of the same person has in `.pitaya/sync.json`.
    pub fn linked(&self) -> String {
        fs::read_to_string(self.folder.path().join(".pitaya/sync.json")).unwrap()
    }

    /// The vault in the list of the first page.
    pub fn row(&self) -> &'static str {
        let vault = link::read(&self.vault).unwrap().vault.unwrap();
        format!("start.vault-{}", vault.as_str()).leak()
    }

    /// Ends the access of the app after the password changed.
    pub fn sign_this_computer_out(&self, password: &str) {
        let password = Password::new(password.to_owned());
        self.client.sign_in(EMAIL, &password).unwrap();
        let mut devices = self.client.devices().unwrap().into_iter();
        let device = devices.find(|device| device.name == "This Computer");
        self.client.revoke_device(&device.unwrap().id).unwrap();
    }

    /// Invites someone to edit the vault and returns the link.
    pub fn invite(&self, email: &str) -> String {
        self.invite_as(email, Role::Editor)
    }

    pub fn invite_as(&self, email: &str, role: Role) -> String {
        let vault = link::read(&self.vault).unwrap().vault.unwrap();
        let VaultKeyAccess::Open(key) = self.client.vault_key(&vault).unwrap() else {
            panic!("the vault is closed");
        };
        let invite = NewInvite {
            id: format!("{role:?}-invite-of-{email}"),
            email: email.to_owned(),
            role,
            grants: Vec::new(),
        };
        let invite = self.client.invite(&vault, &key, &invite).unwrap();
        invite.link.unwrap().expose().to_owned()
    }

    /// Closes a folder for everyone who does not manage the vault, or gives `editor` access too.
    pub fn restrict(&self, folder: &str, editor: Option<&str>) {
        let vault = link::read(&self.vault).unwrap().vault.unwrap();
        let members = self.client.overview(&vault).unwrap().members.items;
        let entries = editor.map(|email| {
            let mut members = members.iter();
            let member = members.find(|member| member.email == email).unwrap();
            RuleEntry {
                principal: Principal::User(member.user_id.clone()),
                level: AccessLevel::Edit,
            }
        });
        let change = |rule: &mut PathRule| {
            rule.restricted = true;
            rule.entries = entries.into_iter().collect();
        };
        self.client
            .change_path_rule(&vault, folder, change)
            .unwrap();
    }

    pub fn is_restricted(&self, folder: &str) -> bool {
        let vault = link::read(&self.vault).unwrap().vault.unwrap();
        let rules = self.client.overview(&vault).unwrap().rules.items;
        let mut rules = rules.iter();
        rules.any(|rule| rule.path == folder && rule.restricted)
    }

    /// Writes a file and waits until the server has so many versions of it.
    pub fn write(&self, path: &str, text: &str, versions: usize) {
        fs::write(self.folder.path().join(path), text).unwrap();
        self.look_at_files();
        let (history, path) = (self.sync.history(), vault_path(path));
        until("the upload", || {
            history.versions(&path).unwrap().len() == versions
        });
    }

    /// Deletes a file and waits until the server has done it too.
    pub fn delete(&self, path: &str) {
        self.vault.delete(&vault_path(path)).unwrap();
        self.look_at_files();
        let history = self.sync.history();
        until("the deletion", || {
            let deleted = history.deleted().unwrap();
            deleted.iter().any(|(gone, _)| gone.as_str() == path)
        });
    }

    fn look_at_files(&self) {
        self.vault.rescan().unwrap();
        while let Ok(event) = self.events.try_recv() {
            self.sync.vault_changed(event);
        }
    }

    pub fn remove_member(&self, email: &str) {
        let vault = link::read(&self.vault).unwrap().vault.unwrap();
        let members = self.client.overview(&vault).unwrap().members.items;
        let member = members.iter().find(|member| member.email == email).unwrap();
        self.client.remove_member(&vault, &member.user_id).unwrap();
    }

    /// Also gives the key of the vault to the members who wait for it.
    /// Keeps the key of the vault from new members until it goes on.
    pub fn pause(&self) {
        self.sync.pause();
    }

    pub fn resume(&self) {
        self.sync.resume();
    }

    /// Waits until the server refuses the vault.
    pub fn wait_until_refused(&self) {
        self.look_at_files();
        self.sync.sync_now();
        until("a refusal", || {
            matches!(self.sync.status().phase, Phase::Interrupted { .. })
        });
    }

    pub fn has(&self, path: &str) -> bool {
        self.folder.path().join(path).exists()
    }

    pub fn wait_for(&self, path: &str, text: &str) {
        until(path, || {
            fs::read_to_string(self.folder.path().join(path)).is_ok_and(|now| now == text)
        });
    }
}
