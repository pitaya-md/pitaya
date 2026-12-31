#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use gpui::{App, Global, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use marketplace::{Web, WebError};
use marketplace_ui::MarketplaceWeb;
use plugin_host::PluginId;
use plugin_ui::{PluginState, Plugins, SecretKeeper};
use pretty_assertions::assert_eq;
use secrets::MemorySecrets;
use serde_json::{Value, json};
use settings_ui::DeviceConfig;
use sync_client::{DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::SyncServices;
use tempfile::TempDir;
use test_window::TestWindow;
use url::Url;

const SERVER: &str = "https://sync.invalid";
const REGISTRY: &str = "https://raw.githubusercontent.com/pitaya-md/registry";
const CODE: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'calendar', name: 'Calendar', version: '1.0.0', permissions: ['vault:read'] },
});";

#[derive(Default)]
struct FakeWeb(Mutex<BTreeMap<String, Vec<u8>>>);

impl Web for FakeWeb {
    fn get(&self, address: &Url, _: u64) -> Result<Vec<u8>, WebError> {
        let found = self.0.lock().unwrap().get(address.as_str()).cloned();
        found.ok_or_else(|| WebError::NotFound(address.clone()))
    }
}

impl FakeWeb {
    fn put(&self, address: &str, content: impl ToString) {
        let content = content.to_string().into_bytes();
        self.0.lock().unwrap().insert(address.to_owned(), content);
    }

    fn release(&self, name: &str, version: &str, files: &[(&str, &str)]) {
        let assets = files.iter().map(|(file, content)| {
            let address = format!("https://github.com/ana/{name}/{version}/{file}");
            self.put(&address, content);
            json!({ "name": file, "browser_download_url": address })
        });
        let assets: Vec<_> = assets.collect();
        let api = format!("https://api.github.com/repos/ana/{name}/releases/latest");
        self.put(&api, json!({ "tag_name": version, "assets": assets }));
        let latest = format!("https://github.com/ana/{name}/releases/latest/download");
        self.put(&format!("{latest}/manifest.json"), files[0].1);
    }

    /// A registry with the plugin "Calendar" and the theme "Sepia".
    fn publish(&self, version: &str) {
        let entry = |id: &str, name: &str| json!([{ "id": id, "name": name, "repo": format!("ana/{id}"), "author": "Ana" }]);
        let registry = |file: &str, content: Value| {
            self.put(&format!("{REGISTRY}/{file}"), content);
        };
        registry("main/plugins.json", entry("calendar", "Calendar"));
        registry("main/themes.json", entry("sepia", "Sepia"));
        registry("main/blocked.json", json!([]));
        let stats = json!({ "plugins": { "calendar": { "latest": version } }, "themes": {} });
        registry("data/stats.json", stats);
        let readme = "https://raw.githubusercontent.com/ana/calendar/main/README.md";
        self.put(readme, "# Calendar\n\nShows days.\n");

        let manifest = json!({
            "id": "calendar", "name": "Calendar", "version": version,
            "permissions": ["vault:read"],
        });
        let manifest = manifest.to_string();
        self.release(
            "calendar",
            version,
            &[("manifest.json", &manifest), ("main.js", CODE)],
        );
        let manifest = json!({
            "id": "sepia", "name": "sepia", "displayName": "Sepia", "author": "Ana",
            "version": "1.0.0", "colorschemes": { "dark": "dark.css", "light": "light.css" },
        });
        let manifest = manifest.to_string();
        let sheet = "body { --bg-primary: #f4ecd8; }";
        let files = [
            ("manifest.json", &*manifest),
            ("dark.css", sheet),
            ("light.css", sheet),
        ];
        self.release("sepia", "1.0.0", &files);
    }
}

struct DeviceFolder(
    #[expect(dead_code, reason = "it stays on the disk as long as the app")] TempDir,
);

impl Global for DeviceFolder {}

fn init(web: Arc<FakeWeb>) -> impl FnOnce(&mut App) {
    init_with(web, TestServer::new(Arc::new(SystemClock)))
}

fn init_with(web: Arc<FakeWeb>, server: TestServer) -> impl FnOnce(&mut App) {
    move |cx| {
        cx.set_global(SyncServices {
            official: Some(SERVER.parse().unwrap()),
            plans: None,
            device: DeviceInfo {
                name: "Computer".to_owned(),
                kind: "macos".to_owned(),
            },
            transport: Arc::new(server),
            secrets: Arc::new(MemorySecrets::default()),
            clock: Arc::new(SystemClock),
        });
        settings_ui::init(cx);
        let device = tempfile::tempdir().unwrap();
        DeviceConfig::init(device.path(), cx);
        cx.set_global(DeviceFolder(device));
        live_index::init(cx);
        cx.set_global(SecretKeeper(Arc::new(MemorySecrets::default())));
        plugin_ui::init(cx).unwrap();
        history_ui::init(cx).unwrap();
        templates_ui::init(cx).unwrap();
        database_ui::init(cx).unwrap();
        sync_ui::init(cx).unwrap();
        cx.set_global(MarketplaceWeb(web));
        marketplace_ui::init(cx).unwrap();
    }
}

fn open_page<'a>(window: &TestWindow, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    cx.update(App::reset_prompt_builder);
    let cx = VisualTestContext::from_window(window.shell.into(), cx).into_mut();
    cx.update(|window, _| window.activate_window());
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    cx.cx
        .update(|cx| settings_ui::run_command("marketplace.open", cx));
    cx.run_until_parked();
    cx
}

fn uninstall(name: &str, links: usize, cx: &mut VisualTestContext) {
    press(&format!("More for {name}"), cx);
    for _ in 0..links {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_prompt_answer("Uninstall");
}

fn wait_until(
    what: &str,
    cx: &mut VisualTestContext,
    mut is_done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    const STEP: Duration = Duration::from_millis(10);
    for _ in 0..2000 {
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        cx.executor().advance_clock(STEP);
        thread::sleep(STEP);
    }
    panic!("waited in vain until {what}");
}

fn nodes(cx: &mut VisualTestContext) -> Value {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    serde_json::from_str(&tree.unwrap()).unwrap()
}

/// Moves the keyboard to the control with this label, once it is there, and presses it.
fn press(label: &str, cx: &mut VisualTestContext) {
    let mut keys = 0;
    wait_until(label, cx, |cx| {
        let tree = nodes(cx);
        let focused = tree["gpui_focus"].as_str().map(|id| &tree["nodes"][id]);
        let is_there = focused.is_some_and(|node| {
            node["aria"]["label"] == *label && node["aria"]["disabled"] != true
        });
        if !is_there {
            cx.simulate_keystrokes("tab");
            keys += 1;
            assert!(keys < 600, "the keyboard does not reach {label}");
        }
        is_there
    });
    cx.simulate_keystrokes("space");
    let keystroke = Keystroke::parse("space").unwrap();
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
}

#[gpui::test]
fn a_plugin_is_installed_updated_and_removed(cx: &mut TestAppContext) {
    let web = Arc::new(FakeWeb::default());
    web.publish("1.0.0");
    let window = TestWindow::new(&[("Note.md", "Start\n")], init(web.clone()), cx);
    let vault = window.vault(cx);
    let plugins = cx.update(|cx| Plugins::of(&vault, cx));
    cx.update(|cx| {
        let settings = DeviceConfig::store(cx).clone();
        settings.update(cx, |settings, cx| {
            settings.update(|settings| settings.plugins.allow_community = true, cx);
        });
    });
    let id = PluginId::parse("calendar").unwrap();
    let version = |cx: &mut VisualTestContext| {
        plugins.read_with(cx, |plugins, _| {
            let plugin = plugins.installed().first();
            plugin.map(|plugin| plugin.manifest.version.clone())
        })
    };
    let state =
        |cx: &mut VisualTestContext| plugins.read_with(cx, |all, _| all.state(&id).cloned());

    let page = open_page(&window, cx);
    let link = "pitaya://marketplace/plugins/calendar";
    page.cx.update(|cx| workspace::open_app_link(link, cx));
    press("Install", page);
    wait_until("the plugin is installed", page, |cx| {
        version(cx).as_deref() == Some("1.0.0")
    });
    assert_eq!(state(page), None);
    press("Turn On…", page);
    let (_, message) = page.pending_prompt().unwrap();
    assert!(message.contains("Read vault files"), "{message}");
    page.simulate_prompt_answer("Turn On");
    wait_until("the plugin runs", page, |cx| {
        state(cx) == Some(PluginState::Running)
    });

    let settings = ".pitaya/plugins/calendar/settings.json";
    window.write_outside(settings, "{}", page);
    web.publish("1.1.0");
    press("Refresh", page);
    press("Calendar", page);
    press("Update to 1.1.0", page);
    wait_until("the update runs", page, |cx| {
        version(cx).as_deref() == Some("1.1.0") && state(cx) == Some(PluginState::Running)
    });
    assert_eq!(window.on_disk(settings).as_deref(), Some("{}"));

    uninstall("Calendar", 1, page);
    wait_until("the plugin is gone", page, |cx| version(cx).is_none());
    assert_eq!(state(page), None);
    assert_eq!(window.on_disk(settings), None);
    assert!(!plugins.read_with(page, |plugins, _| plugins.is_on(&id)));
}

#[gpui::test]
fn a_theme_that_left_the_registry_is_used_until_it_is_removed(cx: &mut TestAppContext) {
    let web = Arc::new(FakeWeb::default());
    web.publish("1.0.0");
    let window = TestWindow::new(&[("Note.md", "Start\n")], init(web.clone()), cx);
    let vault = window.vault(cx);
    let config = vault.read_with(cx, |vault, _| vault.config().clone());
    let theme = |cx: &mut VisualTestContext| {
        config.read_with(cx, |config, cx| {
            config.settings.read(cx).get().appearance.theme.to_string()
        })
    };

    let page = open_page(&window, cx);
    press("What to browse", page);
    page.simulate_keystrokes("right");
    press("Sepia", page);
    press("Install", page);
    press("Use Theme", page);
    assert_eq!(theme(page), "sepia");
    for file in ["plugins", "themes"] {
        web.put(&format!("{REGISTRY}/main/{file}.json"), "[]");
    }
    press("Refresh", page);
    press("Sepia", page);
    assert_eq!(theme(page), "sepia");
    uninstall("Sepia", 0, page);
    wait_until("the theme is gone", page, |cx| {
        config.read_with(cx, |config, _| config.themes().is_empty())
    });
    wait_until("the default theme is back", page, |cx| {
        theme(cx) == "default"
    });
}

#[gpui::test]
fn a_linked_template_is_saved_only_when_the_user_adds_it(cx: &mut TestAppContext) {
    const TEMPLATES: &str = ".pitaya/templates/manifest.json";
    let web = Arc::new(FakeWeb::default());
    web.publish("1.0.0");
    let server = TestServer::new(Arc::new(SystemClock));
    let fields = json!({
        "kind": "note", "name": "Journal", "owner_name": "Eve", "version": 2,
        "updated_at": "2026-12-26T10:00:00Z",
    });
    let note = json!({ "name": "Another name", "targetFolderPattern": "Days" });
    let bundle = json!({ "format": 1, "kind": "note", "files": [
        { "path": "template.json", "content": note.to_string() },
        { "path": "template.md", "content": "# Today\n\n![](https://elsewhere.invalid/a.png)\n" },
    ] });
    let bundle = bundle.to_string();
    server.publish_template("a-journal", &fields, bundle.as_bytes(), false);
    let init = init_with(web, server.clone());
    let window = TestWindow::new(&[("Note.md", "Start\n")], init, cx);

    let page = open_page(&window, cx);
    let open = |link: &str, page: &mut VisualTestContext| {
        page.cx.update(|cx| workspace::open_app_link(link, cx));
        page.run_until_parked();
    };
    let shows = |text: &str, page: &mut VisualTestContext| nodes(page).to_string().contains(text);
    server.forget_requests();
    open(
        "pitaya://t/a-journal?server=https%3A%2F%2Felsewhere.invalid",
        page,
    );
    wait_until("the refusal", page, |cx| {
        shows("which is not the server of this vault", cx)
    });
    let asked = server.requests();
    let asked_for_it = |target: &str| target.contains("a-journal");
    assert!(!asked.iter().any(|request| asked_for_it(&request.target)));

    open("pitaya://t/a-journal", page);
    wait_until("the preview", page, |cx| shows("Add to Vault", cx));
    assert_eq!(window.on_disk(TEMPLATES), None);
    press("Add to Vault", page);
    wait_until("the template", page, |_| {
        window.on_disk(TEMPLATES).is_some()
    });
    let templates: Value = serde_json::from_str(&window.on_disk(TEMPLATES).unwrap()).unwrap();
    let template = &templates["templates"][0];
    assert_eq!(template["name"], "Journal");
    assert_eq!(template["source"], "link");
    assert_eq!(template["remote"]["id"], "a-journal");
    let body = format!(
        ".pitaya/templates/{}",
        template["bodyPath"].as_str().unwrap()
    );
    assert!(window.on_disk(&body).unwrap().starts_with("# Today"));

    open("pitaya://t/a-journal", page);
    wait_until("the copy of the vault", page, |cx| shows("\"Open\"", cx));
    assert!(!shows("Add to Vault", page));
    let mut fields = fields;
    fields["version"] = json!(3);
    server.publish_template("a-journal", &fields, bundle.as_bytes(), false);
    open("pitaya://t/a-journal", page);
    wait_until("the newer version", page, |cx| shows("Add Version 3", cx));
}
