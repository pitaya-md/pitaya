use gpui::{TestAppContext, VisualTestContext};
use plugin_host::PluginKind;
use plugin_ui::{PluginPackage, PluginView};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use workspace::{Commands, actions::CloseTab};

use crate::support::{click, drawn, init, plugin, plugins, start, wait_until};

const COUNTER: &str = "
const { ItemView, Notice } = require('obsidian')
class Counter extends ItemView {
    count = 0
    getViewType() { return 'counter' }
    getDisplayText() { return 'Counter' }
    async onOpen() {
        const button = this.contentEl.createEl('button', { text: 'Add' })
        const text = this.contentEl.createEl('p', { text: 'count 0' })
        button.onclick = () => text.setText(`count ${++this.count}`)
    }
    async onClose() { await this.app.vault.create('Closed.md', `count ${this.count}`) }
}
this.registerView('counter', (leaf) => new Counter(leaf))
this.addCommand({
    id: 'open',
    name: 'Open',
    callback: () => this.app.workspace.getLeaf(true).setViewState({ type: 'counter', active: true }),
})";

fn has_command(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| Commands::get("counter:open", cx).is_some())
}

fn title(window: &TestWindow, cx: &mut TestAppContext) -> Option<String> {
    window.update(cx, |workspace, _, cx| {
        let item = workspace.pane().read(cx).active_item()?;
        item.downcast::<PluginView>()?;
        Some(item.title(cx).to_string())
    })
}

#[gpui::test]
fn a_command_opens_a_view_in_a_tab(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "Note\n")], init, cx);
    window.open_note("Note.md", cx);
    let id = start(&window, plugin("counter", COUNTER), cx);
    assert!(has_command(cx));

    window.update(cx, |_, window, cx| {
        let command = Commands::get("counter:open", cx).unwrap();
        window.dispatch_action(command.action().boxed_clone(), cx);
    });
    wait_until("the view is in a tab", cx, |cx| {
        title(&window, cx).as_deref() == Some("Counter") && drawn(&window, cx).len() == 1
    });
    click("button", "Add", &window, cx);
    wait_until("the button counts", cx, |cx| {
        drawn(&window, cx)[0].contains("count 1")
    });

    window.act(CloseTab, cx);
    wait_until("the plugin closes its view", cx, |_| {
        window.on_disk("Closed.md").as_deref() == Some("count 1")
    });
    assert_eq!(title(&window, cx), None);

    let all = plugins(&window, cx);
    all.update(cx, |all, cx| all.stop(&id, cx));
    cx.run_until_parked();
    assert!(!has_command(cx), "a plugin that stopped has no commands");
}

const PORTABLE: &str = "const { definePlugin } = require('@pitaya.md/api');
const add = {
    initialState: { count: 0, name: '' },
    render: ({ count, name }) => ({ type: 'stack', children: [
        { type: 'input', label: 'Name', value: name, action: 'rename' },
        { type: 'text', value: `${name || 'count'} ${count}` },
        { type: 'button', label: 'Add', action: 'add' },
    ] }),
    reduce(state, action, payload) {
        if (action === 'add') return { ...state, count: state.count + 1 };
        if (action === 'rename') return { ...state, name: payload };
    },
};
module.exports.default = definePlugin({
    manifest: { id: 'portable', name: 'Portable', version: '1.0.0', permissions: ['vault:write', 'workspace:tabs'] },
    contributes: {
        commands: [{ id: 'ask', label: 'Ask', defaultHotkey: 'mod+shift+u', run: ({ ui }) => { ui.openModal('ask') } }],
        sidebarItems: [
            { id: 'board', label: 'Show Board', icon: 'plus', view: 'board' },
            { id: 'lazy', label: 'Show Lazy', icon: 'plus', view: 'lazy' },
        ],
        views: [
            { id: 'board', label: 'Board', icon: 'plus', location: 'tab', ...add },
            { id: 'lazy', label: 'Lazy', icon: 'plus', location: 'sidebar-right' },
            { id: 'ask', label: 'Sure?', icon: 'plus', location: 'modal',
              render: () => ({ type: 'button', label: 'Yes', action: 'yes' }),
              async onAction({ vault, ui }) { await vault.writeFile('Yes.txt', 'yes'); ui.closeModal('portable:modal-3') } },
        ],
    },
    load: async () => ({ views: { lazy: { render: () => ({ type: 'nonsense' }) } } }),
});";

#[gpui::test]
fn a_pitaya_plugin_shows_its_views(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "Note\n")], init, cx);
    window.open_note("Note.md", cx);
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(
            r#"{ "id": "portable", "name": "Portable", "version": "1.0.0", "permissions": ["vault:write", "workspace:tabs"] }"#,
        )
        .unwrap(),
        source: PORTABLE.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/portable"),
    };
    start(&window, package, cx);
    let run = |command: &str, cx: &mut TestAppContext| {
        window.update(cx, |_, window, cx| {
            let command = Commands::get(command, cx).unwrap();
            window.dispatch_action(command.action().boxed_clone(), cx);
        });
    };
    let shows = |text: &str, cx: &mut TestAppContext| {
        drawn(&window, cx).iter().any(|drawn| drawn.contains(text))
    };

    run("portable:sidebar.board", cx);
    wait_until("the tab shows its view", cx, |cx| shows("count 0", cx));
    assert_eq!(title(&window, cx).as_deref(), Some("Board"));
    click("button", "Add", &window, cx);
    wait_until("the button counts", cx, |cx| shows("count 1", cx));
    click("input", "", &window, cx);
    for letters in ["a", "b", "c"] {
        window.typed(letters, cx);
        cx.run_until_parked();
    }
    wait_until("the field keeps the focus", cx, |cx| shows("abc 1", cx));

    VisualTestContext::from_window(window.shell.into(), cx)
        .simulate_keystrokes("secondary-shift-u");
    wait_until("the dialog shows", cx, |cx| shows("Sure?", cx));
    click("button", "Yes", &window, cx);
    wait_until("the dialog has closed itself", cx, |cx| {
        !shows("Sure?", cx) && window.on_disk("Yes.txt").as_deref() == Some("yes")
    });

    run("portable:sidebar.lazy", cx);
    wait_until("the sidebar says what failed", cx, |cx| {
        shows("Unknown view node", cx) && shows("abc 1", cx)
    });
}
