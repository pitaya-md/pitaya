use std::{fs, sync::Arc, time::Duration};

use agent_ui::AgentMemory;
use gpui::{
    App, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext,
};
use memory::store::{set_memory_folder, turn_on};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, Password};
use settings_ui::open_settings;
use sync::{SyncPath, VaultId, wire::EncryptionMode};
use sync_client::{
    AgentAccess, AgentFolders, AgentGrant, AgentLine, AgentMode, Client, ClientOptions, DeviceInfo,
    SystemClock, VaultKeyAccess,
};
use sync_engine::link::{self, Server};
use sync_test_server::TestServer;
use sync_ui::SyncServices;
use test_window::{TestWindow, vault_path, write};
use vault::Vault;

use super::{click, settings_window};

const URL: &str = "https://sync.example.org";

fn until(what: &str, cx: &mut VisualTestContext, is_so: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if is_so(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("waited too long for {what}");
}

fn shown(name: &'static str, cx: &mut VisualTestContext) {
    until(name, cx, |cx| cx.debug_bounds(name).is_some());
}

/// A vault that syncs with a server of its own.
struct Synced {
    window: TestWindow,
    server: TestServer,
    client: Client,
    id: VaultId,
}

impl Synced {
    fn new(files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        let server = TestServer::new(Arc::new(SystemClock));
        let device = DeviceInfo {
            name: "Computer".to_owned(),
            kind: "linux".to_owned(),
        };
        let secrets = Arc::new(MemorySecrets::default());
        let client = Client::new(ClientOptions {
            server: URL.parse().unwrap(),
            device: device.clone(),
            transport: Arc::new(server.clone()),
            secrets: secrets.clone(),
            clock: Arc::new(SystemClock),
        });
        let password = Password::new("correct horse battery".to_owned());
        client
            .register("eve@example.org", &password, "Eve")
            .unwrap();
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            write(folder.path(), path, text);
        }
        let id = {
            let (vault, _events) = Vault::open(folder.path()).unwrap();
            turn_on(&vault).unwrap();
            let protection = EncryptionMode::EndToEnd;
            let official = Server::Official;
            let files =
                link::create(&vault, &client, &official, "Notes", protection, None).unwrap();
            files.vault().clone()
        };
        let services = SyncServices {
            official: Some(URL.parse().unwrap()),
            plans: None,
            device,
            transport: Arc::new(server.clone()),
            secrets,
            clock: Arc::new(SystemClock),
        };
        let init = |cx: &mut App| {
            live_index::init(cx);
            cx.set_global(services);
            agent_ui::init(cx).unwrap();
        };
        let window = TestWindow::open(folder, init, cx);
        let open = window.vault(cx);
        let memory = cx.update(|cx| AgentMemory::of(&open, cx));
        memory.update(cx, AgentMemory::refresh);
        cx.run_until_parked();
        Self {
            window,
            server,
            client,
            id,
        }
    }
}

#[gpui::test]
fn a_cloud_agent_is_let_in_changed_and_ended(cx: &mut TestAppContext) {
    let files = [
        ("Work/Plan.md", "# Plan\n"),
        ("Diary/Monday.md", "# Monday\n"),
    ];
    let synced = Synced::new(&files, cx);
    let Synced {
        window, client, id, ..
    } = &synced;
    let open = window.vault(cx);
    let memory = cx.update(|cx| AgentMemory::of(&open, cx));
    cx.update(|cx| open_settings(Some("agents"), cx));
    cx.run_until_parked();
    let cx = &mut settings_window(cx);
    let accesses = || client.agent_accesses(id).unwrap();
    let row =
        |access: &AgentAccess| -> &'static str { format!("agents.cloud-{}", access.id).leak() };

    click("agents.add", cx);
    click("agents.add-cloud", cx);
    shown("cloud-dialog", cx);
    click("agents.folder-Work", cx);
    click("agents.save", cx);
    shown("agents.copy-line", cx);
    let [made] = accesses().try_into().unwrap();
    assert_eq!(made.grant.mode, AgentMode::Read);
    let work = AgentFolders::These(vec!["Work/".to_owned()]);
    assert_eq!(made.grant.folders, work);

    click("agents.done", cx);
    shown("agents.line-is-lost", cx);
    click("agents.copy-line", cx);
    let line = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(line.is_some_and(|line| line.contains(&made.id)));
    click("agents.done", cx);
    assert!(cx.debug_bounds("cloud-dialog").is_none());

    let vault = open.read_with(cx, |open, _| open.vault().clone());
    set_memory_folder(&vault, &vault_path("Notebook")).unwrap();
    memory.update(cx, AgentMemory::refresh);
    shown(row(&made), cx);
    click(row(&made), cx);
    click("agents.all-folders", cx);
    click("agents.save", cx);
    until("the change", cx, |cx| {
        cx.debug_bounds("cloud-dialog").is_none()
    });
    let [changed] = accesses().try_into().unwrap();
    assert_eq!(changed.id, made.id);
    assert_eq!(changed.grant.folders, AgentFolders::All);
    assert_eq!(changed.grant.name, made.grant.name);
    assert_eq!(changed.grant.memory_folder, "Memory/");

    until("the new state", cx, |cx| {
        click(row(&made), cx);
        cx.debug_bounds("agents.end").is_some()
    });
    click("agents.end", cx);
    click("agents.end-now", cx);
    until("the end", cx, |cx| {
        cx.debug_bounds("cloud-dialog").is_none()
    });
    assert_eq!(accesses(), []);
    until("the shorter list", cx, |cx| {
        cx.debug_bounds(row(&made)).is_none()
    });
}

#[gpui::test]
fn a_person_hears_that_an_access_did_not_change_after_the_settings_closed(cx: &mut TestAppContext) {
    let synced = Synced::new(&[("Work/Plan.md", "# Plan\n")], cx);
    let Synced {
        window, client, id, ..
    } = &synced;
    let grant = AgentGrant {
        name: "Helper".to_owned(),
        mode: AgentMode::Read,
        memory_folder: "Memory/".to_owned(),
        folders: AgentFolders::These(vec!["Work/".to_owned()]),
    };
    let VaultKeyAccess::Open(key) = client.vault_key(id).unwrap() else {
        panic!("the vault is closed");
    };
    client.create_agent_access(id, &grant, &key).unwrap();
    let [access] = client.agent_accesses(id).unwrap().try_into().unwrap();
    let row: &'static str = format!("agents.cloud-{}", access.id).leak();
    cx.update(|cx| open_settings(Some("agents"), cx));
    cx.run_until_parked();
    let settings = &mut settings_window(cx);
    shown(row, settings);
    click(row, settings);
    click("agents.all-folders", settings);
    client.delete_agent_access(id, &access.id).unwrap();
    let position = settings.debug_bounds("agents.save").unwrap().center();
    settings.update(|window, cx| {
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        let down = MouseDownEvent {
            button,
            modifiers,
            position,
            click_count: 1,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            button,
            modifiers,
            position,
            click_count: 1,
        };
        window.dispatch_event(down.to_platform_input(), cx);
        window.dispatch_event(up.to_platform_input(), cx);
        window.remove_window();
    });

    for _ in 0..500 {
        cx.run_until_parked();
        if window.shows("toast", cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("nobody was told");
}

#[gpui::test]
fn everything_that_a_cloud_agent_did_is_undone_and_the_rest_stays(cx: &mut TestAppContext) {
    let files = [
        ("Changed.md", "one\n\ntwo\n\nthree\n"),
        ("Both.md", "one\n"),
        ("Inbox/Moved.md", "text\n"),
        ("Links.md", "[[Inbox/Moved]]\n"),
        ("Deleted.md", "text\n"),
        ("Windows.md", "one\r\n\r\ntwo\r\n"),
        ("First.md", "first\n"),
        ("Second.md", "second\n"),
        ("Trade.md", "[[First]] [[Second]]\n\ntext\n"),
    ];
    let synced = Synced::new(&files, cx);
    let Synced {
        window,
        server,
        client,
        id,
    } = &synced;
    let VaultKeyAccess::Open(key) = client.vault_key(id).unwrap() else {
        panic!("the vault is closed");
    };
    let grant = AgentGrant {
        name: "Helper".to_owned(),
        mode: AgentMode::Edit,
        folders: AgentFolders::All,
        memory_folder: "Memory/".to_owned(),
    };
    let created = client.create_agent_access(id, &grant, &key).unwrap();
    let line: AgentLine = created.line.parse().unwrap();
    let agent = line.open(Arc::new(server.clone()), Arc::new(SystemClock));
    let agent = agent.unwrap().files;
    let path = |path: &str| path.parse::<SyncPath>().unwrap();
    let main = &mut VisualTestContext::from_window(window.shell.into(), cx);
    until("the first sync", main, |_| {
        agent.list().unwrap().files.items.len() >= files.len()
    });

    let write = |note: &str, text: &str| {
        let base = agent
            .info(&path(note))
            .unwrap()
            .map_or(0, |file| file.version);
        agent
            .upload(&path(note), text.as_bytes(), Some(base))
            .unwrap();
    };
    write("Changed.md", "one, agent\n\ntwo\n\nthree\n");
    write("Both.md", "one, agent\n");
    write("New.md", "agent\n");
    write("Links.md", "[[Archive/Moved]]\n");
    agent
        .rename(&path("Inbox/Moved.md"), &path("Archive/Moved.md"), Some(1))
        .unwrap();
    agent.delete(&path("Deleted.md"), Some(1)).unwrap();
    write("Windows.md", "one\r\n\r\ntwo, agent\r\n");
    write("First.md", "first, agent\n");
    write("Trade.md", "[[Second]] [[First]]\n\nagent\n");
    for (from, to) in [
        ("First.md", "Third.md"),
        ("Second.md", "First.md"),
        ("Third.md", "Second.md"),
    ] {
        let base = agent.info(&path(from)).unwrap().unwrap().version;
        agent.rename(&path(from), &path(to), Some(base)).unwrap();
    }
    until("the work of the agent", main, |_| {
        let text = |path| window.on_disk(path).unwrap_or_default();
        text("Archive/Moved.md") == "text\n"
            && text("Links.md").contains("Archive")
            && text("Both.md").contains("agent")
            && text("Changed.md").contains("agent")
            && text("Windows.md").contains("agent")
            && text("Trade.md").contains("agent")
            && text("First.md") == "second\n"
            && text("Second.md") == "first, agent\n"
            && window.on_disk("New.md").is_some()
            && window.on_disk("Deleted.md").is_none()
    });
    let root = window.folder.path();
    fs::write(root.join("Changed.md"), "one, agent\n\ntwo\n\nthree, Eve\n").unwrap();
    fs::write(root.join("Both.md"), "one, agent and Eve\n").unwrap();

    let row: &'static str = format!("agents.cloud-{}", created.access.id).leak();
    cx.update(|cx| open_settings(Some("agents"), cx));
    cx.run_until_parked();
    let settings = &mut settings_window(cx);
    shown(row, settings);
    click(row, settings);
    click("agents.changes", settings);
    shown("agents.change-Both.md", settings);
    click("agents.undo-all", settings);
    click("agents.undo-now", settings);
    until("the end of the undo", settings, |cx| {
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.debug_bounds("agents.undo-now").is_none()
    });

    let text = |path| window.on_disk(path);
    assert_eq!(text("Changed.md").unwrap(), "one\n\ntwo\n\nthree, Eve\n");
    assert_eq!(text("Both.md").unwrap(), "one, agent and Eve\n");
    assert_eq!(text("Windows.md").unwrap(), "one\r\n\r\ntwo\r\n");
    assert_eq!(text("First.md").unwrap(), "second\n");
    assert_eq!(text("Second.md").unwrap(), "first\n");
    assert_eq!(text("Trade.md").unwrap(), "[[Second]] [[First]]\n\ntext\n");
    assert_eq!(text("New.md"), None);
    assert_eq!(text("Archive/Moved.md"), None);
    assert_eq!(text("Inbox/Moved.md").unwrap(), "text\n");
    assert_eq!(text("Links.md").unwrap(), "[[Inbox/Moved]]\n");
    assert_eq!(text("Deleted.md").unwrap(), "text\n");
    let [access] = client.agent_accesses(id).unwrap().try_into().unwrap();
    assert_eq!(access.grant.mode, AgentMode::Read);
}
