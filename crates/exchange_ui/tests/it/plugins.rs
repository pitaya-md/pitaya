use std::{fs, thread, time::Duration};

use gpui::TestAppContext;
use plugin_host::PluginKind;
use plugin_ui::{PluginPackage, PluginState, Plugins};
use settings_ui::DeviceConfig;
use test_window::{TestWindow, vault_path};

const STEP: Duration = Duration::from_millis(10);

fn wait_until(cx: &mut TestAppContext, mut is_done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..2000 {
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        cx.executor().advance_clock(STEP);
        thread::sleep(STEP);
    }
    panic!("it took too long");
}

#[gpui::test]
fn a_note_goes_out_with_the_texts_that_a_plugin_shows(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let device = tempfile::tempdir().unwrap();
    cx.update(|cx| {
        settings_ui::init(cx);
        DeviceConfig::init(device.path(), cx);
    });
    let note = "---\nway: a -> b\n---\né -> **c -> d** `e -> f`\n";
    let window = TestWindow::new(&[("Trip.md", note)], super::init, cx);
    window.open_note("Trip.md", cx);
    let manifest = include_str!("../../../plugin_host/tests/fixtures/smart-typography.json");
    let source = include_str!("../../../plugin_host/tests/fixtures/smart-typography.js");
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: source.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/smart-typography"),
    };
    let id = package.manifest.id.clone();
    let vault = window.vault(cx);
    let plugins = cx.update(|cx| Plugins::of(&vault, cx));
    plugins.update(cx, |plugins, cx| plugins.start(package, cx));
    wait_until(cx, |cx| {
        plugins.read_with(cx, |plugins, _| {
            matches!(plugins.state(&id), Some(PluginState::Running))
        })
    });

    super::export_into(
        folder.path(),
        "export.active-html",
        "Trip.html",
        &window,
        cx,
    );
    let path = folder.path().join("Trip.html");
    wait_until(cx, |_| path.exists());
    let html = fs::read_to_string(path).unwrap();
    assert!(html.contains("é → <strong>c → d</strong>"), "{html}");
    assert!(html.contains("e -&gt; f"), "{html}");
}

/// Plugins that came from Obsidian do nothing until the user agrees, and never take the place of
/// one that the vault has.
#[gpui::test]
fn plugins_of_obsidian_come_turned_off(cx: &mut TestAppContext) {
    let device = tempfile::tempdir().unwrap();
    cx.update(|cx| {
        settings_ui::init(cx);
        DeviceConfig::init(device.path(), cx);
    });
    let theirs = tempfile::tempdir().unwrap();
    let folder = theirs.path().join("Notes");
    let code = "module.exports = class extends require('obsidian').Plugin {}";
    let manifest = |id: &str| {
        format!(r#"{{"id": "{id}", "name": "{id}", "version": "1.0.0", "minAppVersion": "1.0.0"}}"#)
    };
    let plugins = ".obsidian/plugins";
    for (path, text) in [
        ("Home.md", String::new()),
        (
            ".obsidian/community-plugins.json",
            r#"["clock", "mine"]"#.to_owned(),
        ),
        (&*format!("{plugins}/clock/main.js"), code.to_owned()),
        (
            &*format!("{plugins}/clock/manifest.json"),
            manifest("clock"),
        ),
        (&*format!("{plugins}/clock/data.json"), "theirs".to_owned()),
        (&*format!("{plugins}/idle/main.js"), code.to_owned()),
        (&*format!("{plugins}/idle/manifest.json"), manifest("idle")),
        (&*format!("{plugins}/idle-old/main.js"), code.to_owned()),
        (
            &*format!("{plugins}/idle-old/manifest.json"),
            manifest("idle"),
        ),
        (&*format!("{plugins}/mine/main.js"), code.to_owned()),
        (&*format!("{plugins}/mine/manifest.json"), manifest("mine")),
        (&*format!("{plugins}/mine/data.json"), "theirs".to_owned()),
    ] {
        let location = folder.join(path);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
    }
    let mine = manifest("mine");
    let files = [
        (".pitaya/plugins/mine/pitaya.json", &*mine),
        (".pitaya/plugins/mine/main.js", ""),
        (".pitaya/plugins/mine/data.json", "mine"),
    ];
    let window = TestWindow::new(&files, super::init, cx);
    super::run("import.obsidian", &window, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    window.click("obsidian.start", cx);
    cx.run_until_parked();
    super::run("import.show-result", &window, cx);
    assert!(window.shows("import.turn-on", cx));

    let vault = window.vault(cx);
    let all = cx.update(|cx| Plugins::of(&vault, cx));
    let state = |id: &str, cx: &mut TestAppContext| {
        let id = plugin_ui::PluginId::parse(id).unwrap();
        all.read_with(cx, |all, _| (all.is_on(&id), all.state(&id).cloned()))
    };
    let data = |id: &str| window.on_disk(&format!("{plugins}/{id}/data.json"));
    assert_eq!(data("clock").as_deref(), Some("theirs"));
    assert_eq!(data("mine"), None);
    let kept = window.on_disk(".pitaya/plugins/mine/data.json").unwrap();
    assert_eq!(kept, "mine");
    for id in ["clock", "idle", "mine"] {
        assert_eq!(state(id, cx), (false, None), "{id}");
    }

    window.click("import.turn-on", cx);
    wait_until(cx, |cx| {
        state("clock", cx) == (true, Some(PluginState::Running))
    });
    for id in ["idle", "mine"] {
        assert_eq!(state(id, cx), (false, None), "{id}");
    }
    let list = folder.join(".obsidian/community-plugins.json");
    assert_eq!(fs::read_to_string(list).unwrap(), r#"["clock", "mine"]"#);

    window.keys("escape", cx);
    cx.run_until_parked();
    fs::remove_dir_all(vault.read_with(cx, |vault, _| {
        let folder = vault_path(&format!("{plugins}/clock"));
        vault.vault().location_of(&folder)
    }))
    .unwrap();
    super::run("import.obsidian", &window, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    window.click("obsidian.start", cx);
    cx.run_until_parked();
    super::run("import.show-result", &window, cx);
    assert!(window.shows("import.turn-on", cx));
    assert!(!state("clock", cx).0);
}
