use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use plugin_host::PluginKind;
use plugin_ui::PluginPackage;
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};

use crate::support::{click, drawn, init, start, wait_until, wait_until_still};

const PLUGIN: &str = "const { definePlugin } = require('@pitaya.md/api');
let fails = 0;
module.exports.default = definePlugin({
    manifest: { id: 'status', name: 'Status', version: '1.0.0', permissions: ['vault:write'] },
    settings: {
        shown: { type: 'boolean', label: 'Shown', default: true },
        more: { type: 'boolean', label: 'More', default: false },
    },
    contributes: {
        commands: [
            { id: 'hide', label: 'Hide', run: async ({ settings }) => {
                await settings.set('shown', false);
                await settings.set('more', true);
            } },
            { id: 'fails', label: 'Fails', run: async ({ commands, vault }) => {
                fails++;
                if (fails < 4) commands.execute('fails');
                else await vault.writeFile('Failed.txt', '');
                throw new Error('no '.repeat(1000));
            } },
            { id: 'about', label: 'About',
              run: ({ vault }, payload) => vault.writeFile('About.txt', JSON.stringify(payload)) },
        ],
        statusBarItems: [
            { id: 'left', position: 'left', text: 'Hide me', command: 'hide', when: 'shown' },
            { id: 'more', position: 'right', text: 'First', command: 'fails', when: 'more' },
            { id: 'right', position: 'right', icon: 'plus', text: 'Stays' },
            ...Array.from({ length: 20 }, (_, index) => (
                { id: `hidden-${index}`, position: 'right', text: `${index}`, when: 'more' })),
        ],
        contextMenuItems: [{ id: 'about', label: 'About', location: 'tab', command: 'about' }],
    },
});";

#[gpui::test]
fn a_pitaya_plugin_adds_to_the_status_bar_and_to_the_menu_of_a_tab(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("A.md", "A\n"), ("B.md", "B\n")], init, cx);
    window.open_note("A.md", cx);
    window.open_note("B.md", cx);
    let manifest = r#"{"id": "status", "name": "Status", "version": "1.0.0",
        "permissions": ["vault:write"]}"#;
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: PLUGIN.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/status"),
    };
    start(&window, package, cx);
    let shown = |cx: &mut TestAppContext| {
        let mut texts = drawn(&window, cx);
        texts.retain(|text| !text.is_empty());
        texts
    };
    wait_until("both items show", cx, |cx| {
        shown(cx) == ["Hide me", "Stays"]
    });
    click("span", "Hide me", &window, cx);
    wait_until("the settings hide one and show the first ones", cx, |cx| {
        shown(cx) == ["First", "Stays", "0", "1", "2", "3", "4", "5", "6"]
    });
    assert!(!window.shows("toast", cx));
    click("span", "First", &window, cx);
    wait_until("the user learns that the command failed", cx, |cx| {
        window.shows("toast", cx) && window.on_disk("Failed.txt").is_some()
    });
    wait_until_still(&window, cx);
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    let toast = visual.debug_bounds("toast").unwrap();
    assert!(toast.size.height < px(260.));
    let dismiss = point(toast.right() - px(18.), toast.top() + px(18.));
    visual.simulate_click(dismiss, Modifiers::none());
    assert!(!window.shows("toast", cx), "each failure left a message");

    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    let first_tab = visual.debug_bounds("tabs").unwrap().origin + point(px(20.), px(16.));
    visual.simulate_mouse_down(first_tab, MouseButton::Right, Modifiers::none());
    visual.simulate_mouse_up(first_tab, MouseButton::Right, Modifiers::none());
    window.keys("up enter", cx);
    wait_until("the command ran", cx, |_| {
        window.on_disk("About.txt").is_some()
    });
    let about = window.on_disk("About.txt").unwrap();
    let about: serde_json::Value = serde_json::from_str(&about).unwrap();
    assert_eq!(about["location"], "tab");
    assert_eq!(about["filePath"], "A.md");
    assert!(about["tabId"].is_string());
}
