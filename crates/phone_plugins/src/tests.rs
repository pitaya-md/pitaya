use std::{
    fs,
    time::{Duration, Instant},
};

use notes_index::Index;
use plugin_host::{
    ConsoleLevel, EditorState, HostError, HostResult, Notification, NotificationPermission,
    Permission, PluginEvent, Reply, ViewContent, WorkspaceState,
};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;

/// The screens of a phone with no note open.
#[derive(Default)]
struct Screen(Mutex<Vec<PluginEvent>>);

impl Screen {
    fn wait_for<T>(&self, what: &str, find: impl Fn(&PluginEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(found) = self.0.lock().iter().find_map(&find) {
                return found;
            }
            assert!(
                Instant::now() < deadline,
                "no {what} in {:#?}",
                self.0.lock()
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// What the plugin logged as JSON.
    fn said(&self) -> Value {
        let said = self.wait_for("log", |event| match event {
            PluginEvent::Console {
                level: ConsoleLevel::Info,
                text,
            } => Some(text.clone()),
            _ => None,
        });
        serde_json::from_str(&said).unwrap()
    }
}

impl App for Screen {
    fn editor(&self) -> HostResult<Option<EditorState>> {
        Ok(None)
    }
    fn insert_text(&self, _: &str, _: bool) -> HostResult<()> {
        Err(HostError::Failed("no note is open".to_owned()))
    }
    fn workspace(&self) -> HostResult<WorkspaceState> {
        Ok(WorkspaceState {
            active_file: None,
            open_files: Vec::new(),
        })
    }
    fn theme_name(&self) -> HostResult<String> {
        Ok("Paper".to_owned())
    }
    fn while_saved(&self, _: &vault::VaultPath, change: &mut dyn FnMut()) {
        change();
    }
    fn open_file(&self, _: vault::VaultPath, reply: Reply<()>) {
        reply.send(Ok(()));
    }
    fn open_markdown(&self, _: String, _: String, reply: Reply<()>) {
        reply.send(Ok(()));
    }
    fn bookmarks_changed(&self) {}
    fn read_clipboard(&self, reply: Reply<String>) {
        reply.send(Ok(String::new()));
    }
    fn write_clipboard(&self, _: String, reply: Reply<()>) {
        reply.send(Ok(()));
    }
    fn open_external(&self, _: String, reply: Reply<()>) {
        reply.send(Ok(()));
    }
    fn notification_permission(&self, reply: Reply<NotificationPermission>) {
        reply.send(Ok(NotificationPermission::Denied));
    }
    fn notify(&self, _: &PluginId, _: Notification, reply: Reply<()>) {
        reply.send(Ok(()));
    }
    fn event(&self, _: &PluginId, event: PluginEvent) {
        self.0.lock().push(event);
    }
}

struct Phone {
    folder: TempDir,
    vault: Vault,
    screen: Arc<Screen>,
    plugins: PhonePlugins,
}

const FILES: [Permission; 3] = [
    Permission::VaultRead,
    Permission::VaultWrite,
    Permission::VaultDelete,
];

fn id() -> PluginId {
    PluginId::parse("test").unwrap()
}

impl Phone {
    /// A vault with two notes and a plugin that asks for `permissions`.
    fn with(permissions: &[Permission], definition: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("Vault");
        let plugin = root.join(".pitaya/plugins/test");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(folder.path().join("outside.md"), "private").unwrap();
        fs::write(root.join("Note.md"), "mine").unwrap();
        fs::write(root.join("Shared.md"), "theirs").unwrap();
        let manifest = json!({
            "id": "test", "name": "Test", "version": "1.0.0", "main": "main.js",
            "permissions": permissions,
        });
        fs::write(plugin.join("pitaya.json"), manifest.to_string()).unwrap();
        let source = format!("module.exports.default = {{ manifest: {manifest}, {definition} }};");
        fs::write(plugin.join("main.js"), source).unwrap();

        let (vault, _) = Vault::open_unwatched(&root).unwrap();
        let screen = Arc::<Screen>::default();
        let device = Device {
            os: OperatingSystem::Android,
            form_factor: FormFactor::Phone,
            language: "en".to_owned(),
            time_zone: "UTC".to_owned(),
            app_version: "0.1.0".to_owned(),
            dark_mode: false,
            viewport: Viewport {
                width: 400.0,
                height: 800.0,
                pixel_ratio: 3.0,
            },
        };
        let mut index = Index::open(vault.clone(), &vault.snapshot()).unwrap();
        let index = index.snapshot();
        let plugins = PhonePlugins::new(vault.clone(), index, screen.clone(), device).unwrap();
        Self {
            folder,
            vault,
            screen,
            plugins,
        }
    }

    fn turn_on(&self, permissions: &[Permission]) {
        let accepted = permissions.iter().copied().collect();
        self.plugins.turn_on(&id(), accepted).unwrap();
    }

    fn text(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.path().join(path)).ok()
    }
}

#[test]
fn a_path_of_a_plugin_never_leaves_the_vault() {
    let phone = Phone::with(
        &FILES,
        "activation: 'startup', contributes: {}, async activate({ vault }) {
            const attempt = (work) => work.then(() => 'done', ({ code }) => code);
            const outside = ['../outside.md', 'Folder/../../outside.md', '/../outside.md',
                             'Link/outside.md', '.pitaya/local.json', '.PITAYA/local.json',
                             '.pitaya/plugins/other/main.js'];
            const reached = [];
            for (const path of outside) {
                for (const work of [vault.readFile(path), vault.writeFile(path, 'x'),
                                    vault.deleteFile(path)]) {
                    if (await attempt(work) === 'done') reached.push(path);
                }
            }
            const root = await attempt(vault.deleteFile('/'));
            const inside = await attempt(vault.readFile('Note.md'));
            console.info(JSON.stringify({ reached, emptied: root === 'done', inside }));
        },",
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(phone.folder.path(), phone.folder.path().join("Vault/Link"))
        .unwrap();
    phone.vault.rescan().unwrap();
    phone.turn_on(&FILES);
    let said = phone.screen.said();
    let expected = json!({ "reached": [], "emptied": false, "inside": "done" });
    assert_eq!(said, expected);
    assert_eq!(phone.text("outside.md").as_deref(), Some("private"));
    assert_eq!(phone.text("Vault/Note.md").as_deref(), Some("mine"));
}

#[test]
fn a_note_that_the_person_may_only_read_stays_as_it_is() {
    let phone = Phone::with(
        &FILES,
        "activation: 'startup', contributes: {}, async activate({ vault }) {
            const attempt = (work) => work.then(() => 'done', () => 'refused');
            console.info(JSON.stringify([
                await attempt(vault.writeFile('Shared.md', 'x')),
                await attempt(vault.deleteFile('Shared.md')),
                await attempt(vault.writeFile('Note.md', 'changed')),
                await vault.readFile('Shared.md'),
            ]));
        },",
    );
    let shared = vault::VaultPath::parse("Shared.md").unwrap();
    phone
        .vault
        .set_permission(Some(move |path: &vault::VaultPath| *path != shared));
    phone.turn_on(&FILES);
    assert_eq!(
        phone.screen.said(),
        json!(["refused", "refused", "done", "theirs"])
    );
    assert_eq!(phone.text("Vault/Shared.md").as_deref(), Some("theirs"));
    assert_eq!(phone.text("Vault/Note.md").as_deref(), Some("changed"));
}

#[test]
fn what_a_plugin_kept_is_on_the_disk_when_the_app_leaves_the_screen() {
    let phone = Phone::with(
        &FILES,
        "activation: 'startup', contributes: {}, activate({ vault }) {
            localStorage.setItem('draft', 'kept');
            for (let index = 0; index < 50; index++) vault.writeFile(`New ${index}.md`, 'new');
            vault.deleteFile('Note.md');
        },",
    );
    phone.turn_on(&FILES);
    assert!(phone.plugins.save());
    let storage = phone.text("Vault/.pitaya/plugin-data/test/storage.json");
    assert!(storage.unwrap().contains("kept"));
    assert_eq!(phone.text("Vault/New 49.md").as_deref(), Some("new"));
    assert_eq!(phone.text("Vault/Note.md"), None);
    let trash = phone.vault.trash().unwrap();
    assert_eq!(trash.len(), 1, "a deleted note can be taken back");
}

#[test]
fn a_plugin_waits_for_the_person_to_accept_its_permissions() {
    let phone = Phone::with(&FILES, "contributes: {},");
    let local = phone.folder.path().join("Vault/.pitaya/local.json");
    fs::write(&local, r#"{ "enabledPlugins": ["test"] }"#).unwrap();
    let waiting = phone.plugins.start();
    assert!(matches!(
        waiting.as_slice(),
        [(manifest, StartError::Unaccepted(Unaccepted::Everything))] if manifest.id == id()
    ));
    assert!(phone.plugins.plugin(&id()).is_none());

    let some = [Permission::VaultRead].into_iter().collect();
    assert!(matches!(
        phone.plugins.turn_on(&id(), some),
        Err(StartError::Unaccepted(Unaccepted::More(_)))
    ));
    assert!(phone.plugins.plugin(&id()).is_none());

    phone.turn_on(&FILES);
    assert!(phone.plugins.plugin(&id()).is_some());
    phone.plugins.stop();
    assert!(phone.plugins.plugin(&id()).is_none());
    assert!(phone.plugins.start().is_empty());
    assert!(phone.plugins.plugin(&id()).is_some());
    phone.plugins.turn_off(&id()).unwrap();
    assert!(phone.plugins.start().is_empty());
    assert!(phone.plugins.plugin(&id()).is_none());
}

#[test]
fn a_view_that_left_the_screen_says_nothing_more() {
    let phone = Phone::with(
        &[],
        "contributes: { views: [{ id: 'clock', label: 'Clock', icon: 'x', location: 'tab',
            initialState: {}, render: () => ({ type: 'text', value: 'now' }) }] },",
    );
    phone.turn_on(&[]);
    let plugins = &phone.plugins;
    plugins.show_view(&id(), "1", "clock").unwrap();
    phone.screen.wait_for("view", |event| {
        matches!(event, PluginEvent::ViewChanged { id, content: ViewContent::Ready { .. } } if id == "1")
            .then_some(())
    });
    let late = PluginEvent::ViewChanged {
        id: "1".to_owned(),
        content: ViewContent::Loading,
    };
    assert!(plugins.running.takes(&id(), 0, &late));
    plugins.hide_view(&id(), "1").unwrap();
    assert!(!plugins.running.takes(&id(), 0, &late));
}
