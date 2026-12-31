use std::time::{Duration, Instant};

use gpui::{TestAppContext, VisualTestContext};
use plugin_host::{Permission, PluginId};
use plugin_ui::PluginState;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use settings_ui::{DeviceConfig, SettingsWindow};
use test_window::TestWindow;

use crate::{
    settings::{open_settings, press},
    support::{drawn, init, plugin, plugins, start, wait_until},
};

const DRAWS: &str = "module.exports = class extends require('obsidian').Plugin {
    onload() {
        this.registerMarkdownCodeBlockProcessor('good', (source, element) => {
            element.createEl('p', { text: 'drawn ' + source + this.manifest.minAppVersion })
        })
    }
}";

const SLOW_TO_END: &str = "
this.register(() => { const end = Date.now() + 200; while (Date.now() < end); })";

#[gpui::test]
fn files_change_only_after_a_plugin_that_was_turned_off_has_ended(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], init, cx);
    let id = start(&window, plugin("slow", SLOW_TO_END), cx);
    let all = plugins(&window, cx);
    let turned_off = Instant::now();
    let changed = all.update(cx, |all, cx| {
        all.stop(&id, cx);
        all.change_files(&id, move |_| turned_off.elapsed(), cx)
    });
    let changed = cx.spawn(async move |_| {
        let waited = changed.await;
        assert!(waited >= Duration::from_millis(200), "{waited:?}");
    });
    wait_until("the files have changed", cx, |_| changed.is_ready());
}

const FILES: &[(&str, &str)] = &[
    ("Note.md", "Start\n\n```good\none\n```\n"),
    (
        ".obsidian/plugins/good/manifest.json",
        r#"{"id": "good", "name": "Good Blocks", "version": "1.2.0", "author": "Ada", "main": "src/main.ts", "minAppVersion": "1.4.0"}"#,
    ),
    (".obsidian/plugins/good/main.js", DRAWS),
    (
        ".obsidian/plugins/empty/manifest.json",
        r#"{"id": "empty", "name": "Empty", "version": "1.0.0"}"#,
    ),
    (
        ".pitaya/plugins/old/manifest.json",
        r#"{"id": "old", "name": "Old", "version": "1.0.0"}"#,
    ),
    (".pitaya/plugins/old/main.js", ""),
    (
        ".pitaya/local.json",
        r#"{"agentMemory": {"enabled": false}}"#,
    ),
];

#[gpui::test]
fn a_plugin_runs_only_after_the_user_turns_it_on(cx: &mut TestAppContext) {
    let window = TestWindow::new(FILES, init, cx);
    window.open_note("Note.md", cx);
    let all = plugins(&window, cx);
    let good = PluginId::parse("good").unwrap();

    let settings = open_settings("plugins", cx);
    all.read_with(settings, |all, _| {
        let found: Vec<_> = all
            .installed()
            .iter()
            .map(|plugin| &plugin.manifest.name)
            .collect();
        assert_eq!(found, ["Good Blocks"]);
        let [old, empty] = all.broken() else {
            panic!("{:?}", all.broken())
        };
        assert!(old.reason.contains("earlier version of Pitaya"));
        assert_eq!(empty.reason, "main.js is missing");
        assert_eq!(all.state(&good), None);
    });

    press("Allow plugins from other people", settings);
    settings.simulate_prompt_answer("Turn On");
    settings.run_until_parked();
    assert_eq!(
        all.read_with(settings, |all, _| all.state(&good).cloned()),
        None
    );

    press("Good Blocks", settings);
    let (title, message) = settings.pending_prompt().unwrap();
    assert_eq!(title, "Turn on Good Blocks?");
    assert!(message.contains("read, change and delete"), "{message}");
    settings.simulate_prompt_answer("Turn On");
    wait_until(
        "the plugin draws",
        cx,
        |cx| matches!(&*drawn(&window, cx), [block] if block.contains("drawn one1.4.0")),
    );
    let stored: Value =
        serde_json::from_str(&window.on_disk(".pitaya/local.json").unwrap()).unwrap();
    assert_eq!(
        stored,
        json!({
            "agentMemory": {"enabled": false},
            "enabledPlugins": ["good"],
            "pluginPermissions": {"good": Permission::ALL},
        })
    );

    all.update(cx, |all, cx| all.turn_off(&good, cx));
    wait_until("the note shows its text again", cx, |cx| {
        drawn(&window, cx).is_empty()
    });
    assert_eq!(
        all.read_with(cx, |all, _| all.state(&good).cloned()),
        None::<PluginState>
    );

    let main = ".obsidian/plugins/empty/main.js";
    window.write_outside(main, "module.exports = class {}", cx);
    let mut settings = cx.windows().into_iter();
    let settings = settings.find_map(|window| window.downcast::<SettingsWindow>());
    let settings = VisualTestContext::from_window(settings.unwrap().into(), cx).into_mut();
    press("Look Again", settings);
    wait_until("the completed plugin is found", cx, |cx| {
        all.read_with(cx, |all, _| all.installed().len() == 2)
    });
}

fn weather(permissions: &[&str]) -> String {
    let manifest = json!({
        "id": "weather", "name": "Weather", "version": "1.0.0", "permissions": permissions,
    });
    manifest.to_string()
}

const WEATHER: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'weather', name: 'Weather', version: '1.0.0', permissions: ['vault:read'] },
});";

#[gpui::test]
fn an_update_that_asks_for_more_waits_for_the_user(cx: &mut TestAppContext) {
    let first = weather(&["vault:read"]);
    let files = [
        ("Note.md", "Start\n"),
        (".pitaya/plugins/weather/pitaya.json", &*first),
        (".pitaya/plugins/weather/main.js", WEATHER),
    ];
    let window = TestWindow::new(&files, init, cx);
    let all = plugins(&window, cx);
    let id = PluginId::parse("weather").unwrap();
    let state = |cx: &mut TestAppContext| all.read_with(cx, |all, _| all.state(&id).cloned());

    let settings = open_settings("plugins", cx);
    press("Allow plugins from other people", settings);
    settings.simulate_prompt_answer("Turn On");
    settings.run_until_parked();
    press("Weather", settings);
    settings.simulate_prompt_answer("Turn On");
    wait_until("the plugin runs", settings, |cx| {
        state(cx) == Some(PluginState::Running)
    });

    let manifest = weather(&["vault:read", "network"]);
    window.write_outside(".pitaya/plugins/weather/pitaya.json", &manifest, settings);
    wait_until("the plugin is stopped", settings, |cx| state(cx).is_none());

    press("Review", settings);
    let (title, message) = settings.pending_prompt().unwrap();
    assert_eq!(title, "Let Weather do more?");
    assert!(message.contains("Use the network"), "{message}");
    assert!(!message.contains("Read vault files"), "{message}");
    settings.simulate_prompt_answer("Turn On");
    wait_until("the plugin runs again", settings, |cx| {
        state(cx) == Some(PluginState::Running)
    });
}

#[gpui::test]
fn a_plugin_that_is_on_and_can_no_longer_run_is_not_silent(cx: &mut TestAppContext) {
    let files = [
        ("Note.md", "Start\n"),
        (".pitaya/local.json", r#"{"enabledPlugins": ["weather"]}"#),
    ];
    let window = TestWindow::new(&files, init, cx);
    let all = plugins(&window, cx);
    cx.update(|cx| {
        let store = DeviceConfig::store(cx).clone();
        store.update(cx, |store, cx| {
            store.update(|settings| settings.plugins.allow_community = true, cx);
        });
    });
    cx.run_until_parked();
    assert!(!window.shows("toast", cx));

    let earlier = ".pitaya/plugins/weather/manifest.json";
    window.write_outside(earlier, &weather(&[]), cx);
    wait_until("the plugin is found", cx, |cx| {
        all.read_with(cx, |all, _| !all.broken().is_empty())
    });
    assert!(window.shows("toast", cx));
}
