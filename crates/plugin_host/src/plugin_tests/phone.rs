use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::{OpenTarget, StatusItem, StatusSide, ViewContent};

fn phone(host: &Arc<MemoryHost>, permissions: &[Permission], definition: &str) -> Arc<Plugin> {
    let mut spec = pitaya_spec(permissions, definition);
    spec.platform = Platform {
        os: OperatingSystem::Android,
        form_factor: FormFactor::Phone,
        ..platform()
    };
    spec.limits = Limits::of_phone();
    let plugin = start(host, spec);
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    plugin
}

fn ready(id: &str, descriptor: Value) -> PluginEvent {
    let content = ViewContent::Ready { descriptor };
    PluginEvent::ViewChanged {
        id: id.to_owned(),
        content,
    }
}

const COUNTER: &str = "
    contributes: {
        views: [
            { id: 'counter', label: 'Counter', icon: 'hash', location: 'tab',
              initialState: { count: 0 } },
            { id: 'ask', label: 'Ask', icon: 'x', location: 'modal' },
        ],
        commands: [
            { id: 'open', label: 'Open', run: (ctx) => ctx.workspace.openView('counter') },
            { id: 'ask', label: 'Ask', run: (ctx) => {
                globalThis.dialog = ctx.ui.openModal('ask', { title: 'Sure?', initialState: { of: 1 } });
            } },
            { id: 'close', label: 'Close', run: (ctx) => ctx.ui.closeModal(globalThis.dialog) },
        ],
    },
    load: async () => ({ views: {
        counter: {
            render: ({ count }) => ({ type: 'button', label: `${count}`, action: 'add' }),
            reduce: (state, action, by) => ({ count: state.count + by }),
            onAction: (ctx, action, by, state) => {
                if (state.count > 4) throw new Error('enough');
            },
        },
        ask: { render: ({ of }) => ({ type: 'text', value: `${of}` }) },
    } }),";

#[test]
fn a_phone_gets_views_and_dialogs_as_data() {
    let host = vault();
    let plugin = phone(&host, &[Permission::WorkspaceTabs], COUNTER);
    assert!(host.take_events().iter().any(|event| matches!(
        event,
        PluginEvent::Contributed(added) if added["views"][0] == json!(
            { "id": "counter", "label": "Counter", "icon": "hash", "location": "tab" })
    )));

    plugin
        .run_command("test-plugin:open")
        .wait_blocking()
        .unwrap();
    let requested = PluginEvent::ViewRequested {
        view: "counter".to_owned(),
        target: OpenTarget::Active,
    };
    assert_eq!(host.take_events(), [requested]);

    let state = json!({ "count": 2 });
    plugin
        .show_view("1", "counter", state.as_object())
        .wait_blocking()
        .unwrap();
    let button = |label: &str| json!({ "type": "button", "label": label, "action": "add" });
    let mut events = Vec::new();
    wait_until("the view", || {
        events.extend(host.take_events());
        events.len() == 2
    });
    let loading = PluginEvent::ViewChanged {
        id: "1".to_owned(),
        content: ViewContent::Loading,
    };
    assert_eq!(events, [loading, ready("1", button("2"))]);
    plugin
        .act_in_view("1", "add", &json!(3))
        .wait_blocking()
        .unwrap();
    plugin.hide_view("1").wait_blocking().unwrap();
    plugin
        .act_in_view("1", "add", &json!(3))
        .wait_blocking()
        .unwrap();
    let events = host.take_events();
    assert_eq!(events[0], ready("1", button("5")));
    assert!(matches!(&events[1], PluginEvent::Failed(failure) if failure.message == "enough"));
    assert_eq!(events.len(), 2);

    plugin
        .run_command("test-plugin:ask")
        .wait_blocking()
        .unwrap();
    plugin
        .run_command("test-plugin:close")
        .wait_blocking()
        .unwrap();
    let id = "test-plugin:modal-1".to_owned();
    assert_eq!(
        host.take_events(),
        [
            PluginEvent::ModalOpened {
                id: id.clone(),
                view: "ask".to_owned(),
                title: "Sure?".to_owned(),
            },
            PluginEvent::ViewChanged {
                id: id.clone(),
                content: ViewContent::Loading,
            },
            ready(&id, json!({ "type": "text", "value": "1" })),
            PluginEvent::ViewClosed { id },
        ]
    );
}

#[test]
fn a_phone_shows_the_status_items_that_a_setting_allows() {
    let host = vault();
    let plugin = phone(
        &host,
        &[],
        "settings: { on: { type: 'boolean', default: false, label: 'On' } },
         contributes: { statusBarItems: [
             { id: 'words', position: 'left', text: '12 words', command: 'count', when: 'on' }] },",
    );
    plugin
        .set_setting("on", &json!(true))
        .wait_blocking()
        .unwrap();
    plugin.disable().wait_blocking().unwrap();
    let mut events = host.take_events();
    events.retain(|event| !matches!(event, PluginEvent::Contributed(_)));
    let words = StatusItem {
        id: "words".to_owned(),
        side: StatusSide::Left,
        text: Some("12 words".to_owned()),
        icon: None,
        tooltip: None,
        command: Some("count".to_owned()),
    };
    assert_eq!(
        events,
        [
            PluginEvent::StatusItemsChanged(vec![words]),
            PluginEvent::StatusItemsChanged(Vec::new()),
        ]
    );
}

#[test]
fn a_phone_plugin_has_the_web_without_a_document() {
    let body = "
        activation: 'startup',
        contributes: {},
        async activate(ctx) {
            const source = 'onmessage = ({ data }) => postMessage(data * 2)';
            const worker = new Worker(URL.createObjectURL(new Blob([source])));
            const doubled = new Promise((resolve) => { worker.onmessage = ({ data }) => resolve(data) });
            worker.postMessage(21);
            const attempt = (work) => { try { return work() } catch (error) { return error.name } };
            localStorage.setItem('kept', 'yes');
            await ctx.vault.writeFile('Results.json', JSON.stringify([
                await doubled, typeof document, window === globalThis, localStorage.getItem('kept'),
                matchMedia('(pointer: coarse)').matches, attempt(() => ctx.vault.getVaultPath()),
                new Intl.NumberFormat('en').format(1234.5),
            ]));
        },";
    let results = |permissions: &[Permission]| -> Value {
        let host = vault();
        let plugin = phone(&host, permissions, body);
        wait_until("the results", || host.file("Results.json").is_some());
        drop(plugin);
        serde_json::from_str(&host.file("Results.json").unwrap()).unwrap()
    };
    let write = [Permission::VaultWrite, Permission::Workers];
    let expected = |path: &str| json!([42, "undefined", true, "yes", true, path, "1,234.5"]);
    assert_eq!(results(&write), expected("PermissionDeniedError"));
    let read = [
        Permission::VaultRead,
        Permission::VaultWrite,
        Permission::Workers,
    ];
    assert_eq!(results(&read), expected("/vaults/Test"));
}

#[test]
fn obsidian_plugins_do_not_start_on_a_phone() {
    let host = vault();
    let mut spec = obsidian_spec("test-plugin", "");
    spec.platform.form_factor = FormFactor::Phone;
    let plugin = start(&host, spec);
    assert!(plugin.load().wait_blocking().is_err());
    assert!(matches!(
        plugin.stop_reason(),
        Some(StopReason::Engine(reason)) if reason.contains("do not run on phones")
    ));
}
