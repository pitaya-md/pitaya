use gpui::TestAppContext;
use plugin_host::PluginKind;
use plugin_ui::PluginPackage;
use pretty_assertions::assert_eq;
use serde_json::json;
use test_window::{TestWindow, vault_path};

use crate::support::{init, start, wait_until};

const SENDS: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'bell', name: 'Bell', version: '1.0.0', permissions: PERMISSIONS },
    activation: 'startup',
    async activate(ctx) {
        const send = (title, id) => ctx.notifications.send({ id, title, body: 'Soon' });
        const results = [await send('First', 'a'), await send('Second', 'a'), await send('Third')];
        const words = results.map((result) => result.delivered || result.reason);
        await ctx.vault.writeFile('Report.md', words.join());
    },
});";

fn send(permissions: &[&str], cx: &mut TestAppContext) -> (String, Vec<(String, String)>) {
    cx.update(|cx| cx.set_app_identity("test", "Test"));
    let window = TestWindow::new(&[("Note.md", "")], init, cx);
    let manifest = json!({
        "id": "bell", "name": "Bell", "version": "1.0.0", "permissions": permissions,
    });
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_value(manifest).unwrap(),
        source: SENDS.replace("PERMISSIONS", &json!(permissions).to_string()),
        styles: None,
        folder: vault_path(".pitaya/plugins/bell"),
    };
    start(&window, package, cx);
    wait_until("the plugin is done", cx, |_| {
        window.on_disk("Report.md").is_some()
    });
    let shown = cx.shown_system_notifications().into_iter();
    let shown = shown.map(|shown| (shown.title.to_string(), shown.tag.to_string()));
    (window.on_disk("Report.md").unwrap(), shown.collect())
}

#[gpui::test]
fn a_plugin_shows_notifications_of_the_system(cx: &mut TestAppContext) {
    let (report, shown) = send(&["vault:write", "notifications"], cx);
    assert_eq!(report, "true,true,true");
    let titles: Vec<_> = shown.iter().map(|(title, _)| title.as_str()).collect();
    assert_eq!(titles, ["First", "Second", "Third"]);
    assert_eq!(shown[0].1, shown[1].1);
    assert_ne!(shown[1].1, shown[2].1);
}

#[gpui::test]
fn a_plugin_without_the_permission_shows_none(cx: &mut TestAppContext) {
    let (report, shown) = send(&["vault:write"], cx);
    assert_eq!(
        report,
        "missing-capability,missing-capability,missing-capability"
    );
    assert_eq!(shown, []);
}
