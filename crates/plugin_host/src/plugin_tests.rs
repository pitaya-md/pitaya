use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use pretty_assertions::assert_eq;

use crate::{
    DomEvent, FormFactor, HostEvent, Limits, Manifest, MemoryHost, OperatingSystem, Permission,
    Permissions, Platform, Plugin, PluginError, PluginEvent, PluginKind, PluginSpec, Settings,
    SpawnError, StopReason, VaultPath, Viewport,
};

mod application;
mod crypto;
mod database;
mod direct_eval;
mod embedded_editor;
mod phone;
mod processor;
mod style;
mod web;
mod worker;

fn path(path: &str) -> VaultPath {
    VaultPath::parse(path).unwrap()
}

pub(crate) fn platform() -> Platform {
    Platform {
        os: OperatingSystem::Macos,
        form_factor: FormFactor::Desktop,
        language: "en".to_owned(),
        time_zone: "UTC".to_owned(),
        app_version: "0.1.0".to_owned(),
        obsidian_version: "1.13.0".to_owned(),
        vault_name: "Test".to_owned(),
        vault_path: Some("/vaults/Test".into()),
        dark_mode: false,
        viewport: Viewport {
            width: 1280.0,
            height: 800.0,
            pixel_ratio: 2.0,
        },
    }
}

fn manifest(id: &str, permissions: &[Permission]) -> Manifest {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "Test plugin",
        "version": "1.0.0",
        "permissions": permissions,
    }))
    .unwrap()
}

fn vault() -> Arc<MemoryHost> {
    Arc::new(MemoryHost::new([
        (path("Note.md"), "# Title\n\nHello -- world...\n".to_owned()),
        (path("Folder/Other.md"), "Other".to_owned()),
    ]))
}

fn start(host: &Arc<MemoryHost>, spec: PluginSpec) -> Arc<Plugin> {
    let plugin = Arc::new(Plugin::spawn(spec, host.clone()).unwrap());
    host.attach(Arc::downgrade(&plugin));
    plugin
}

fn obsidian_spec(id: &str, body: &str) -> PluginSpec {
    PluginSpec {
        kind: PluginKind::Obsidian,
        manifest: manifest(id, &[]),
        source: format!(
            "const obsidian = require('obsidian');
             module.exports = class extends obsidian.Plugin {{ {body} }};"
        ),
        styles: None,
        granted: Permissions::all(),
        limits: Limits {
            memory: 64 << 20,
            turn: Duration::from_millis(400),
            startup: Duration::from_secs(5),
        },
        platform: platform(),
    }
}

fn obsidian(host: &Arc<MemoryHost>, body: &str) -> Arc<Plugin> {
    let plugin = start(host, obsidian_spec("test-plugin", body));
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    plugin
}

fn pitaya_spec(permissions: &[Permission], definition: &str) -> PluginSpec {
    let declared = serde_json::to_string(permissions).unwrap();
    PluginSpec {
        kind: PluginKind::Pitaya,
        manifest: manifest("test-plugin", permissions),
        source: format!(
            "const {{ definePlugin }} = require('@pitaya.md/api');
             module.exports.default = definePlugin({{
                 manifest: {{ id: 'test-plugin', name: 'Test', version: '1.0.0',
                              permissions: {declared} }},
                 {definition}
             }});"
        ),
        styles: None,
        granted: permissions.iter().copied().collect(),
        ..obsidian_spec("test-plugin", "")
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn failure_message(error: PluginError) -> String {
    match error {
        PluginError::Thrown(failure) => failure.message,
        error => panic!("{error}"),
    }
}

#[test]
fn smart_typography_rewrites_the_active_note() {
    let host = vault();
    host.open(&path("Note.md")).unwrap();
    let manifest: Manifest =
        serde_json::from_str(include_str!("../tests/fixtures/smart-typography.json")).unwrap();
    let granted = manifest.permissions.iter().copied().collect();
    let plugin = start(
        &host,
        PluginSpec {
            kind: PluginKind::Pitaya,
            manifest,
            source: include_str!("../tests/fixtures/smart-typography.js").to_owned(),
            styles: None,
            granted,
            limits: Limits::default(),
            platform: platform(),
        },
    );
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    assert!(plugin.run_command("apply-to-note").wait_blocking().unwrap());

    assert_eq!(host.file("Note.md").unwrap(), "# Title\n\nHello — world…\n");
    wait_until("the notice", || host.notifications().len() == 1);
    assert!(matches!(
        plugin.open_settings().wait_blocking().unwrap(),
        Some(Settings::Fields { .. })
    ));
    plugin.disable().wait_blocking().unwrap();
}

#[test]
fn an_obsidian_plugin_goes_through_its_lifecycle() {
    let host = vault();
    let plugin = obsidian(
        &host,
        "async onload() {
            this.settings = Object.assign({ on: false }, await this.loadData());
            this.addCommand({ id: 'toggle', name: 'Toggle', callback: () => this.flip() });
            this.addStatusBarItem().setText('ready');
            const plugin = this;
            this.addSettingTab(new (class extends obsidian.PluginSettingTab {
                display() {
                    this.containerEl.empty();
                    new obsidian.Setting(this.containerEl).setName('On').addToggle((toggle) =>
                        toggle.setValue(plugin.settings.on).onChange(() => plugin.flip()));
                }
            })(this.app, this));
        }
        async flip() { this.settings.on = !this.settings.on; await this.saveData(this.settings); }",
    );
    assert!(
        plugin
            .run_command("test-plugin:toggle")
            .wait_blocking()
            .unwrap()
    );
    let data = || host.file(".pitaya/plugins/test-plugin/data.json");
    wait_until("the saved settings", || {
        data().is_some_and(|json| json.contains("\"on\": true"))
    });

    let Some(Settings::Tab { node }) = plugin.open_settings().wait_blocking().unwrap() else {
        panic!("the plugin has a settings tab");
    };
    let toggle = {
        let document = plugin.document().lock().unwrap();
        assert_eq!(document.text_content(node), "On");
        document.find_class("checkbox-container").unwrap()
    };
    plugin.send(HostEvent::Dom(DomEvent::new("click", toggle)));
    wait_until("the click", || {
        data().is_some_and(|json| json.contains("\"on\": false"))
    });

    plugin.disable().wait_blocking().unwrap();
    let document = plugin.document().lock().unwrap();
    assert_eq!(document.find_class("status-bar-item"), None);
    assert_eq!(document.find_class("mod-settings"), None);
}

#[test]
fn a_plugin_keeps_enter_from_its_form() {
    let host = vault();
    let plugin = obsidian(
        &host,
        "onload() {
            const form = document.body.createEl('form', { cls: 'form' });
            const input = form.createEl('input', { cls: 'field' });
            let picks = true;
            input.addEventListener('keydown', (event) => {
                if (picks) event.preventDefault();
                picks = false;
            });
            form.addEventListener('submit', () => new obsidian.Notice('sent'));
        }",
    );
    let (form, field) = {
        let document = plugin.document().lock().unwrap();
        let find = |class| document.find_class(class).unwrap();
        (find("form"), find("field"))
    };
    let notices = || {
        let is_notice = |event: &PluginEvent| matches!(event, PluginEvent::NoticeShown { .. });
        host.take_events().iter().filter(|it| is_notice(it)).count()
    };
    let press_enter = || {
        let mut key = DomEvent::new("keydown", field);
        key.details.insert("key".into(), "Enter".into());
        plugin.send(HostEvent::Dom(key));
        plugin.send(HostEvent::Dom(DomEvent::new("submit", form)));
        plugin.open_settings().wait_blocking().unwrap();
    };
    press_enter();
    assert_eq!(notices(), 0);
    press_enter();
    assert_eq!(notices(), 1);
}

#[test]
fn the_vault_api_reads_writes_and_reports_changes() {
    let host = vault();
    let plugin = obsidian(
        &host,
        "async onload() {
            const seen = [];
            for (const name of ['create', 'modify', 'rename', 'delete'])
                this.registerEvent(this.app.vault.on(name, (file) => seen.push(name + ' ' + file.path)));
            const { vault } = this.app;
            const file = await vault.create('New.md', 'one');
            await vault.modify(file, 'two');
            await vault.process(file, (text) => text + ' three');
            const text = await vault.read(file);
            await vault.rename(file, 'Folder/Renamed.md');
            const names = vault.getMarkdownFiles().map((it) => it.path).sort();
            await vault.delete(vault.getFileByPath('Note.md'));
            await vault.create('Log.json', JSON.stringify({ text, names, seen, path: file.path }));
        }",
    );
    let log: serde_json::Value = serde_json::from_str(&host.file("Log.json").unwrap()).unwrap();
    assert_eq!(
        log,
        serde_json::json!({
            "text": "two three",
            "names": ["Folder/Other.md", "Folder/Renamed.md", "Note.md"],
            "seen": ["create New.md", "modify New.md", "modify New.md",
                     "rename Folder/Renamed.md", "delete Note.md"],
            "path": "Folder/Renamed.md",
        })
    );
    drop(plugin);
}

#[test]
fn missing_apis_are_reported_by_name() {
    let host = vault();
    let plugin = start(
        &host,
        obsidian_spec(
            "test-plugin",
            "onload() { new (require('electron').remote.BrowserWindow)(); }",
        ),
    );
    plugin.load().wait_blocking().unwrap();
    let Err(PluginError::Thrown(failure)) = plugin.enable().wait_blocking() else {
        panic!("electron is not available");
    };
    assert_eq!(
        failure.missing_api.as_deref(),
        Some("require(\"electron\").remote.BrowserWindow")
    );
}

#[test]
fn an_infinite_loop_stops_only_its_own_plugin() {
    let host = vault();
    let healthy = obsidian(
        &host,
        "onload() { this.addCommand({ id: 'ping', name: 'Ping', callback() {} }); }",
    );
    for body in [
        "onload() { this.addCommand({ id: 'hang', name: 'Hang', callback() { while (true) {} } }); }",
        "onload() { this.addCommand({ id: 'hang', name: 'Hang', callback() {
            while (true) { try { while (true) {} } catch {} }
        } }); }",
        "onload() { this.addCommand({ id: 'hang', name: 'Hang', callback() {
            const again = () => Promise.resolve().then(again);
            again();
        } }); }",
        "onload() { this.addCommand({ id: 'hang', name: 'Hang', callback() {
            /(a+)+!/.test('a'.repeat(60));
        } }); }",
    ] {
        let hanging = obsidian(&host, body);
        let started = Instant::now();
        let result = hanging.run_command("test-plugin:hang").wait_blocking();
        if let Err(error) = result {
            assert_eq!(
                error,
                PluginError::Stopped(StopReason::TimedOut(Duration::from_millis(400)))
            );
        }
        wait_until("the timeout", || hanging.stop_reason().is_some());
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(matches!(
            hanging.enable().wait_blocking(),
            Err(PluginError::Stopped(StopReason::TimedOut(_)))
        ));
        assert!(
            healthy
                .run_command("test-plugin:ping")
                .wait_blocking()
                .unwrap()
        );
    }
}

#[test]
fn memory_growth_stops_the_plugin() {
    for body in [
        "onload() { const kept = []; while (true) kept.push({ size: kept.length }); }",
        "onload() { const kept = []; while (true) kept.push(new Uint8Array(1 << 20).fill(1)); }",
        "onload() { const kept = []; while (true) kept.push('x'.repeat(100000) + kept.length); }",
    ] {
        let host = vault();
        let plugin = start(&host, obsidian_spec("test-plugin", body));
        plugin.load().wait_blocking().unwrap();
        assert_eq!(
            plugin.enable().wait_blocking(),
            Err(PluginError::Stopped(StopReason::OutOfMemory)),
            "{body}"
        );
        wait_until("the stop event", || {
            host.take_events()
                .contains(&PluginEvent::Stopped(StopReason::OutOfMemory))
        });
    }
}

#[test]
fn dropping_a_plugin_interrupts_it() {
    let host = vault();
    let mut spec = obsidian_spec("test-plugin", "onload() { while (true) {} }");
    spec.limits.startup = Duration::from_secs(60);
    let plugin = Plugin::spawn(spec, host).unwrap();
    plugin.load().wait_blocking().unwrap();
    let enabling = plugin.enable();
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    drop(plugin);
    assert_eq!(
        enabling.wait_blocking(),
        Err(PluginError::Stopped(StopReason::Dropped))
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn permissions_are_enforced_outside_javascript() {
    let host = vault();
    host.open(&path("Note.md")).unwrap();
    let attempts = [
        ("vault.readFile('Note.md')", Permission::VaultRead),
        ("vault.writeFile('Note.md', '')", Permission::VaultWrite),
        ("vault.deleteFile('Note.md')", Permission::VaultDelete),
        ("vault.onFileEvent(() => {})", Permission::VaultWatch),
        ("editor.getActiveFileContent()", Permission::EditorRead),
        ("editor.insertAtCursor('x')", Permission::EditorWrite),
        ("workspace.getOpenFiles()", Permission::WorkspaceTabs),
        ("theme.getActiveThemeName()", Permission::ThemeRead),
        ("bookmarks.list()", Permission::BookmarksRead),
        ("bookmarks.add('Note.md')", Permission::BookmarksWrite),
        ("data.read('x')", Permission::Data),
    ];
    for (attempt, permission) in attempts {
        let definition = format!(
            "contributes: {{ commands: [{{ id: 'try', label: 'Try', run: (ctx) => ctx.{attempt} }}] }}"
        );
        for permissions in [&[][..], &[permission][..]] {
            let plugin = start(&host, pitaya_spec(permissions, &definition));
            plugin.load().wait_blocking().unwrap();
            plugin.enable().wait_blocking().unwrap();
            let result = plugin.run_command("try").wait_blocking();
            if permissions.is_empty() {
                assert_eq!(
                    failure_message(result.unwrap_err()),
                    format!("the plugin needs the {permission} permission"),
                    "{attempt}"
                );
            } else if attempt != "vault.deleteFile('Note.md')" {
                assert_eq!(result, Ok(true), "{attempt}");
            }
        }
        host.open(&path("Note.md")).ok();
    }
}

#[test]
fn a_plugin_cannot_run_without_the_permissions_it_declares() {
    let host = vault();
    let mut spec = pitaya_spec(&[Permission::VaultRead, Permission::VaultWrite], "");
    spec.granted = Permission::VaultRead.into();
    let Err(SpawnError::NotGranted(missing)) = Plugin::spawn(spec, host) else {
        panic!("vault:write was not granted");
    };
    assert_eq!(missing, [Permission::VaultWrite]);
}

#[test]
fn plugins_cannot_leave_the_vault_or_open_pitayas_folder() {
    let host = Arc::new(MemoryHost::new([
        (path(".pitaya/local.json"), "secret".to_owned()),
        (path(".pitaya/plugins/other/data.json"), "secret".to_owned()),
        (path(".obsidian/plugins/other/main.js"), "code".to_owned()),
        (
            path(".pitaya/plugins/test-plugin/data.json"),
            "{}".to_owned(),
        ),
    ]));
    let plugin = obsidian(
        &host,
        "async onload() {
            const { adapter } = this.app.vault;
            const results = [];
            for (const path of ['../x', '/etc/passwd', '.pitaya/local.json', '.PITAYA/local.json',
                                '.pitaya/plugins/other/data.json', './.pitaya/local.json',
                                '.pitaya/plugins/test-plugin/../other/data.json',
                                '.pitaya/plugins/test-plugin/data.json']) {
                const request = { type: 'vault.read', path };
                results.push(await this.app.$client.call(request).then(() => 'read', (it) => it.code));
            }
            const foreign = [];
            for (const path of ['.PITAYA/plugins/other/main.js', '.Obsidian/plugins/other/main.js']) {
                foreign.push(await adapter.read(path).then(() => 'read', (it) => it.code));
                foreign.push(await adapter.write(path, 'x').then(() => 'written', (it) => it.code));
            }
            const visible = (await adapter.list('/')).folders;
            const found = [];
            for (const path of ['.pitaya', '.pitaya/plugins', '.pitaya/local.json',
                                '.pitaya/plugins/other']) {
                if (await adapter.exists(path)) found.push(path);
            }
            await adapter.write('Results.json', JSON.stringify({ results, foreign, visible, found }));
        }",
    );
    let results: serde_json::Value =
        serde_json::from_str(&host.file("Results.json").unwrap()).unwrap();
    assert_eq!(
        results,
        serde_json::json!({
            "results": ["invalid", "invalid", "permission-denied", "permission-denied",
                        "permission-denied", "permission-denied", "invalid", "read"],
            "foreign": ["permission-denied", "permission-denied", "permission-denied",
                        "permission-denied"],
            "visible": [],
            "found": [".pitaya", ".pitaya/plugins"],
        })
    );
    drop(plugin);
}

#[test]
fn a_forged_dom_batch_stops_the_plugin() {
    let host = vault();
    let plugin = obsidian(
        &host,
        "onload() { this.addCommand({ id: 'forge', name: 'Forge', callback: () =>
            this.app.$client.host.emit(JSON.stringify({ type: 'dom', ops: [4, 123456] })) }); }",
    );
    let _ = plugin.run_command("test-plugin:forge").wait_blocking();
    wait_until("the stop", || plugin.stop_reason().is_some());
    assert!(matches!(
        plugin.stop_reason(),
        Some(StopReason::Protocol(_))
    ));
}

#[test]
fn rejections_and_listener_errors_are_reported() {
    let host = vault();
    let plugin = obsidian(
        &host,
        "onload() {
            Promise.reject(new TypeError('nobody caught this'));
            setTimeout(() => { throw new Error('from a timer') }, 1);
            queueMicrotask(() => { throw new Error('from a microtask') });
            this.app.workspace.onLayoutReady(() => { throw new Error('from layout') });
        }",
    );
    plugin.send(HostEvent::LayoutReady { is_opening: true });
    let mut messages = Vec::new();
    wait_until("four failures", || {
        messages.extend(
            host.take_events()
                .into_iter()
                .filter_map(|event| match event {
                    PluginEvent::Failed(failure) => Some(failure.message),
                    _ => None,
                }),
        );
        messages.len() == 4
    });
    messages.sort();
    assert_eq!(
        messages,
        [
            "from a microtask",
            "from a timer",
            "from layout",
            "nobody caught this"
        ]
    );
}

#[test]
fn plugins_compiled_to_es5_can_extend_obsidian_classes() {
    let host = vault();
    let mut spec = obsidian_spec("test-plugin", "");
    spec.source = "
        var Plugin = require('obsidian').Plugin;
        function MyPlugin() { return Plugin.apply(this, arguments) || this; }
        Object.setPrototypeOf(MyPlugin, Plugin);
        MyPlugin.prototype = Object.create(Plugin.prototype);
        MyPlugin.prototype.constructor = MyPlugin;
        MyPlugin.prototype.onload = function () {
            this.addCommand({ id: 'ok', name: 'Ok', callback: function () {} });
        };
        module.exports = MyPlugin;"
        .to_owned();
    let plugin = start(&host, spec);
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    assert!(
        plugin
            .run_command("test-plugin:ok")
            .wait_blocking()
            .unwrap()
    );
}

#[test]
fn the_editor_edits_the_active_note() {
    let host = vault();
    host.open(&path("Note.md")).unwrap();
    host.select(9, 14);
    let plugin = obsidian(
        &host,
        "onload() { this.addCommand({ id: 'edit', name: 'Edit', editorCallback: (editor, view) => {
            if (!(view instanceof obsidian.MarkdownView)) throw new Error('no view');
            const word = editor.getSelection();
            editor.replaceSelection('é' + word.toUpperCase() + '𝕏');
            editor.replaceRange('!', editor.getCursor());
            editor.setLine(0, '# ' + view.file.basename + ' ' + editor.lineCount());
        } }); }",
    );
    assert!(
        plugin
            .run_command("test-plugin:edit")
            .wait_blocking()
            .unwrap()
    );
    assert_eq!(
        host.editor_text().unwrap(),
        "# Note 4\n\néHELLO𝕏! -- world...\n"
    );
}

/// Runs `attempt` in an Obsidian plugin that has every permission but `denied`.
fn attempt_without(denied: Permission, attempt: &str) -> Result<(), PluginError> {
    let host = vault();
    host.open(&path("Note.md")).unwrap();
    let body = format!("async onload() {{ {attempt} }}");
    let plugin = start(
        &host,
        PluginSpec {
            granted: Permission::ALL
                .into_iter()
                .filter(|&permission| permission != denied)
                .collect(),
            ..obsidian_spec("test-plugin", &body)
        },
    );
    plugin.load().wait_blocking()?;
    plugin.enable().wait_blocking()
}

#[test]
fn obsidian_plugins_can_be_denied_each_capability() {
    for (attempt, permission) in [
        ("this.app.plugins.enabledPlugins", Permission::PluginsRead),
        (
            "await new Promise((resolve, reject) => {
                const request = indexedDB.open('db');
                request.onsuccess = resolve;
                request.onerror = () => reject(request.error);
            })",
            Permission::Data,
        ),
        (
            "this.registerMarkdownPostProcessor(() => {})",
            Permission::VaultRead,
        ),
        (
            "new Worker(URL.createObjectURL(new Blob([''])))",
            Permission::Workers,
        ),
        ("this.app.$editor.undo()", Permission::EditorWrite),
        (
            "this.app.$editor.$client.query({ type: 'editor.reveal', from: 0, to: 1, center: false })",
            Permission::EditorWrite,
        ),
    ] {
        assert_eq!(attempt_without(Permission::Notifications, attempt), Ok(()));
        assert_eq!(
            failure_message(attempt_without(permission, attempt).unwrap_err()),
            format!("the plugin needs the {permission} permission"),
            "{attempt}"
        );
    }
}

#[test]
fn a_plugin_learns_nothing_of_another_but_its_id() {
    let host = vault();
    let _other = start(
        &host,
        obsidian_spec("other-plugin", "onload() { this.secret = 'x' }"),
    );
    obsidian(
        &host,
        "onload() {
            const { plugins } = this.app;
            if (!plugins.enabledPlugins.has('other-plugin')) throw new Error('its id is hidden');
            const seen = [plugins.getPlugin('other-plugin'), plugins.plugins['other-plugin'],
                plugins.manifests['other-plugin']];
            if (seen.some(Boolean)) throw new Error('it is exposed');
            if (plugins.getPlugin('test-plugin') !== this) throw new Error('it does not see itself');
        }",
    );
}
