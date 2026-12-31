use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use plugin_ui::PluginState;
use pretty_assertions::assert_eq;
use test_window::TestWindow;
use workspace::Commands;

use crate::support::{drawn, init, plugin, plugins, start, wait_until, wait_until_still};

const NOTE: &str = "Start\n\n```good\none\n```\n\n```bad\ntwo\n```\n";

const GOOD: &str = "this.registerMarkdownCodeBlockProcessor('good', (source, element) => {
    element.createEl('p', { text: 'drawn ' + source })
})";

#[gpui::test]
fn a_plugin_that_hangs_is_stopped_and_loses_no_text(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", NOTE)], init, cx);
    window.open_note("Note.md", cx);
    start(&window, plugin("good", GOOD), cx);
    let hang = "this.registerMarkdownCodeBlockProcessor('bad', () => { while (true) {} })";
    let bad = start(&window, plugin("bad", hang), cx);

    window.typed("Typed ", cx);
    window.save(cx);
    let all = plugins(&window, cx);
    let state = all.read_with(cx, |all, _| all.state(&bad).cloned());
    assert_eq!(
        state,
        Some(PluginState::Running),
        "typing did not wait for it"
    );
    assert_eq!(window.on_disk("Note.md"), Some(format!("Typed {NOTE}")));

    wait_until("the plugin is stopped", cx, |cx| {
        all.read_with(cx, |all, _| {
            matches!(all.state(&bad), Some(PluginState::Failed(_)))
        })
    });
    wait_until(
        "the other plugin still draws",
        cx,
        |cx| matches!(&*drawn(&window, cx), [block] if block.contains("drawn one")),
    );
}

#[gpui::test]
fn a_plugin_that_throws_says_why_it_failed(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", NOTE)], init, cx);
    let bad = plugin("bad", "throw new Error('no luck')");
    let id = bad.manifest.id.clone();
    let all = plugins(&window, cx);
    all.update(cx, |all, cx| all.start(bad, cx));
    wait_until("the plugin failed with its reason", cx, |cx| {
        all.read_with(cx, |all, _| match all.state(&id) {
            Some(PluginState::Failed(reason)) => reason.contains("no luck"),
            _ => false,
        })
    });
}

const BROKEN_ACTIONS: &str = "
const { Menu } = require('obsidian')
this.addCommand({ id: 'late', name: 'Late', callback: async () => {
    await null
    throw new Error('no luck with the command')
} })
this.addCommand({ id: 'closed', name: 'Closed', callback: () => Promise.reject('closed by the user') })
this.addCommand({ id: 'item', name: 'Item', callback: () => {
    const menu = new Menu()
    menu.addItem((item) => item.setTitle('Broken').onClick(() => { throw new Error('no luck') }))
    menu.items[0].handleEvent(new MouseEvent('click'))
} })";

#[gpui::test]
fn what_the_user_starts_in_a_plugin_says_when_it_fails(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", NOTE)], init, cx);
    start(&window, plugin("broken", BROKEN_ACTIONS), cx);
    let run = |command: &str, cx: &mut TestAppContext| {
        window.update(cx, |_, window, cx| {
            let command = Commands::get(command, cx).unwrap();
            window.dispatch_action(command.action().boxed_clone(), cx);
        });
    };
    run("broken:closed", cx);
    wait_until_still(&window, cx);
    assert!(!window.shows("toast", cx), "closing a dialog is no failure");
    for command in ["broken:late", "broken:item"] {
        run(command, cx);
        wait_until(command, cx, |cx| window.shows("toast", cx));
        let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
        let toast = visual.debug_bounds("toast").unwrap();
        let dismiss = point(toast.right() - px(24.), toast.center().y);
        visual.simulate_click(dismiss, Modifiers::none());
        assert!(
            !window.shows("toast", cx),
            "{command} left more than one message"
        );
    }
}
