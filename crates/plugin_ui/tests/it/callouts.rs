use css::Color;
use gpui::TestAppContext;
use plugin_host::PluginKind;
use plugin_ui::{PluginPackage, exported_callouts};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};

use crate::support::{init, plugins, start, wait_until};

const PLUGIN: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'callouts', name: 'Callouts', version: '1.0.0' },
    contributes: { markdown: { callouts: [
        { type: 'decision', aliases: ['Decide', 'warning'], label: 'We\\n  decided',
          color: '#102030', backgroundColor: 'var(--accent-subtle)' },
        { type: 'hint', label: 'Clue', color: 'url(https://example.com)' },
        { type: 'decision', color: 'red' },
    ] } },
});";

#[gpui::test]
fn a_pitaya_plugin_declares_types_of_callouts(cx: &mut TestAppContext) {
    let note = "Start\n\n> [!decide]\n> Go\n\n> [!tip]\n> Look\n\n> [!warning]\n> Stop\n";
    let window = TestWindow::new(&[("Note.md", note)], init, cx);
    window.open_note("Note.md", cx);
    assert!(window.shows("callout-Decide", cx));
    let manifest = r#"{"id": "callouts", "name": "Callouts", "version": "1.0.0"}"#;
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: PLUGIN.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/callouts"),
    };
    let id = start(&window, package, cx);
    wait_until("the titles are those of the plugin", cx, |cx| {
        window.shows("callout-We decided", cx) && window.shows("callout-Clue", cx)
    });
    assert!(window.shows("callout-Warning", cx));

    let vault = window.vault(cx);
    let types = cx.update(|cx| exported_callouts(&vault, cx));
    let decided = &types["decide"];
    let red = Color {
        red: 1.,
        green: 0.,
        blue: 0.,
        alpha: 1.,
    };
    assert_eq!(decided.color, Some(red));
    assert!(decided.background_color.is_some());
    assert_eq!(&types["important"], &types["tip"]);
    assert_eq!(types["tip"].color, None);

    plugins(&window, cx).update(cx, |plugins, cx| plugins.stop(&id, cx));
    wait_until("the titles are as before", cx, |cx| {
        window.shows("callout-Decide", cx) && window.shows("callout-Tip", cx)
    });
}
