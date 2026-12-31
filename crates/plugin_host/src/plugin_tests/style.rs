use pretty_assertions::assert_eq;
use serde_json::Value;

use super::*;

const THEME: &str = "body { --accent: #ff0000; --gap: calc(2px * 3) }
    .theme-dark { --accent: #00ff00 }
    .card { color: var(--accent); padding: 1px 2px }";

fn styled(host: &Arc<MemoryHost>, granted: Permissions) -> Arc<Plugin> {
    host.set_style_sheets([THEME]);
    let source = "onload() {
        this.addCommand({ id: 'read', name: 'read', callback: () => this.read() });
        document.body.createDiv({ cls: 'card' });
    }
    read() {
        const card = document.querySelector('.card');
        const style = getComputedStyle(card);
        new obsidian.Notice(JSON.stringify({
            color: style.color,
            accent: getComputedStyle(document.body).getPropertyValue('--accent'),
            gap: style.getPropertyValue('--gap'),
            padding: style.padding,
            margin: style.marginTop,
            size: getComputedStyle(card.createEl('em', { attr: { style: 'font-size: 2em' } })).fontSize,
            display: style.display,
            sheets: document.styleSheets.length,
            selectors: [...document.styleSheets].flatMap((it) => [...it.cssRules]).map((it) => it.selectorText),
        }));
    }";
    let plugin = start(
        host,
        PluginSpec {
            granted,
            styles: Some(".card { margin-top: 1em !important } em { font-size: 9px }".to_owned()),
            ..obsidian_spec("test-plugin", source)
        },
    );
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    plugin
}

fn read(host: &MemoryHost, plugin: &Plugin) -> Value {
    plugin
        .run_command("test-plugin:read")
        .wait_blocking()
        .unwrap();
    let notice = host
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            PluginEvent::NoticeShown { text, .. } => Some(text),
            _ => None,
        });
    serde_json::from_str(&notice.unwrap()).unwrap()
}

#[test]
fn a_plugin_that_may_not_read_the_theme_only_sees_its_own_sheets() {
    let host = Arc::new(MemoryHost::default());
    let granted = Permission::ALL
        .into_iter()
        .filter(|&permission| permission != Permission::ThemeRead)
        .collect();
    let seen = read(&host, &styled(&host, granted));
    assert_eq!(seen["sheets"], 1);
    assert_eq!(seen["accent"], "");
    assert_eq!(seen["color"], "rgb(0, 0, 0)");
    assert_eq!(seen["margin"], "16px");
}
