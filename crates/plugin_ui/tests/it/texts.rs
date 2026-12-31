use std::{cell::RefCell, rc::Rc};

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use markdown_ui::{LinkTarget, OpenLink};
use plugin_host::PluginKind;
use plugin_ui::{PluginPackage, PluginState, ShownPart, ShownRun, shown_texts};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use theme::TextLook;

use crate::{
    settings::{open_settings, press},
    support::{init, plugins, start, wait_until},
};

const NOTE: &str = "\
Start

A -- b **c -> d** `e -> f` [g -> h](http://i.example/j->k) $l -> m$

| n -> o |
| - |
";

fn smart_typography() -> PluginPackage {
    let manifest = include_str!("../../../plugin_host/tests/fixtures/smart-typography.json");
    let source = include_str!("../../../plugin_host/tests/fixtures/smart-typography.js");
    PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: source.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/smart-typography"),
    }
}

#[gpui::test]
fn a_plugin_shows_other_texts_and_leaves_the_note_alone(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", NOTE)], init, cx);
    window.open_note("Note.md", cx);
    let id = start(&window, smart_typography(), cx);
    let shown = |cx: &mut TestAppContext| {
        let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
        visual.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let names = [
            "plugin-text-1-—",
            "plugin-text-1-→",
            "plugin-text-2-→",
            "plugin-text-3-→",
            "plugin-text-4-→",
        ];
        names.map(|name| visual.debug_bounds(name).is_some())
    };
    let all = [true, true, true, true, false];
    wait_until("the texts show", cx, |cx| shown(cx) == all);

    window.typed("-> ", cx);
    wait_until("a new one shows", cx, |cx| shown(cx) == [true; 5]);
    assert_eq!(window.text(cx), format!("-> {NOTE}"));

    let settings = open_settings(&format!("plugin.{id}"), cx);
    press("Arrows", settings);
    wait_until("the arrows are off", cx, |cx| {
        shown(cx) == [true, false, false, false, false]
    });
}

const ITEM: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'item', name: 'Item', version: '1.0.0', permissions: ['vault:write'] },
    contributes: {
        commands: [{
            id: 'about',
            label: 'About',
            run: ({ vault }, payload) => vault.writeFile('About.txt', JSON.stringify(payload)),
        }],
        contextMenuItems: [{ id: 'about', label: 'About', location: 'editor', command: 'about' }],
    },
});";

#[gpui::test]
fn an_item_that_a_plugin_declares_runs_its_command_on_the_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "Text\n")], init, cx);
    window.open_note("Note.md", cx);
    let manifest = r#"{"id": "item", "name": "Item", "version": "1.0.0",
        "permissions": ["vault:write"]}"#;
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: ITEM.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/item"),
    };
    start(&window, package, cx);
    window.keys("shift-f10", cx);
    window.keys("up enter", cx);
    wait_until("the command ran", cx, |_| {
        window.on_disk("About.txt").is_some()
    });
    assert_eq!(
        window.on_disk("About.txt").as_deref(),
        Some(r#"{"location":"editor","filePath":"Note.md"}"#)
    );
}

const STUCK: &str = "const { definePlugin } = require('@pitaya.md/api');
module.exports.default = definePlugin({
    manifest: { id: 'stuck', name: 'Stuck', version: '1.0.0', permissions: ['vault:read'] },
    contributes: { markdown: { inline: [
        { id: 'slow', pattern: '(a+)+!', replacement: { type: 'text', content: 'x' } },
    ] } },
});";

#[gpui::test]
fn a_stuck_plugin_is_stopped_and_holds_up_no_other(cx: &mut TestAppContext) {
    let note = format!("Start\n\n{} -> b\n", "a".repeat(60));
    let window = TestWindow::new(&[("Note.md", &note)], init, cx);
    window.open_note("Note.md", cx);
    let manifest = r#"{"id": "stuck", "name": "Stuck", "version": "1.0.0",
        "permissions": ["vault:read"]}"#;
    let stuck = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: STUCK.to_owned(),
        styles: None,
        folder: vault_path(".pitaya/plugins/stuck"),
    };
    let all = plugins(&window, cx);
    let id = stuck.manifest.id.clone();
    all.update(cx, |all, cx| all.start(stuck, cx));
    let has_failed = |cx: &mut TestAppContext| {
        all.read_with(cx, |all, _| {
            matches!(all.state(&id), Some(PluginState::Failed(_)))
        })
    };
    start(&window, smart_typography(), cx);
    wait_until("the arrow shows", cx, |cx| {
        window.shows("plugin-text-1-→", cx)
    });
    assert!(!has_failed(cx));
    wait_until("the plugin is stopped", cx, has_failed);
    assert!(window.shows("plugin-text-1-→", cx));
}

const SEMANTIC: &str = "const { definePlugin } = require('@pitaya.md/api');
const text = (value) => ({ type: 'text', value });
module.exports.default = definePlugin({
    manifest: { id: 'smart', name: 'Smart', version: '1.0.0', permissions: ['vault:read'] },
    contributes: { markdown: { semantic: [
        {
            id: 'broken',
            selector: { type: 'text' },
            priority: 1,
            transform: () => ({ type: 'html', value: '<b>' }),
        },
        {
            id: 'tickets',
            selector: { type: 'text' },
            transform: ({ node, surface }) => node.value.split(/(#\\d+)/).flatMap((part) => {
                if (!part.startsWith('#')) return part.includes('now')
                    ? [{ type: 'span', className: 'when', children: [text(part)] }]
                    : [text(part)];
                const children = [text('Ticket ' + part), { type: 'code', value: surface }];
                return [{ type: 'link', href: 'https://i.example/' + part.slice(1), children }];
            }),
        },
    ] } },
});";

#[gpui::test]
fn a_plugin_turns_texts_into_links_that_open(cx: &mut TestAppContext) {
    let note = "Start\n\nSee #1, `#2`\n\nnow\n";
    let window = TestWindow::new(&[("Note.md", note)], init, cx);
    window.open_note("Note.md", cx);
    let manifest = r#"{"id": "smart", "name": "Smart", "version": "1.0.0",
        "permissions": ["vault:read"]}"#;
    let package = PluginPackage {
        kind: PluginKind::Pitaya,
        manifest: serde_json::from_str(manifest).unwrap(),
        source: SEMANTIC.to_owned(),
        styles: Some(".when { font-weight: 600 }".to_owned()),
        folder: vault_path(".pitaya/plugins/smart"),
    };
    start(&window, package, cx);

    let vault = window.vault(cx);
    let shown = cx.update(|cx| shown_texts(&vault, note.into(), cx));
    let shown = cx.foreground_executor().block_test(shown);
    let run = |text: &'static str, is_code| ShownRun {
        text: text.into(),
        look: TextLook::default(),
        href: Some("https://i.example/1".into()),
        is_code,
    };
    let look = TextLook {
        weight: Some(600.),
        ..TextLook::default()
    };
    let link = ShownPart::Runs(vec![run("Ticket #1", false), run("export", true)]);
    assert_eq!(shown, [(11..13, link), (21..24, ShownPart::Look(look))]);

    let name = "plugin-text-1-Ticket #1live-preview";
    wait_until("the link shows", cx, |cx| window.shows(name, cx));
    let preview = window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        note.read(cx).preview().unwrap().clone()
    });
    let opened = Rc::new(RefCell::new(Vec::new()));
    let _subscription = cx.update(|cx| {
        let opened = opened.clone();
        cx.subscribe(&preview, move |_, event: &OpenLink, _| {
            opened.borrow_mut().push(event.target.clone());
        })
    });
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    let at = visual.debug_bounds(name).unwrap().center();
    let command = visual.read(Modifiers::secondary_key);
    visual.simulate_click(at, command);
    let target = LinkTarget::Destination("https://i.example/1".into());
    assert_eq!(*opened.borrow(), [target]);
    visual.simulate_click(at, Modifiers::none());
    assert_eq!(opened.borrow().len(), 1);
    wait_until("the caret shows what the note has", cx, |cx| {
        !window.shows(name, cx)
    });
    assert_eq!(window.text(cx), note);
}
