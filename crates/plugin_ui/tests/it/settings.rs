use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualContext, VisualTestContext};
use serde_json::Value;
use settings_ui::SettingsWindow;
use test_window::TestWindow;

use crate::support::{click_in, drawn, init, published, start, wait_until};

pub fn open_settings<'a>(page: &str, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    cx.update(|cx| settings_ui::open_settings(Some(page), cx));
    cx.run_until_parked();
    let mut windows = cx.windows().into_iter();
    let window = windows.find_map(|window| window.downcast::<SettingsWindow>());
    let cx = VisualTestContext::from_window(window.unwrap().into(), cx).into_mut();
    cx.update(|window, _| window.activate_window());
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    cx
}

fn accessibility_tree(cx: &mut VisualTestContext) -> Value {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    serde_json::from_str(&tree.unwrap()).unwrap()
}

/// Moves the keyboard to the control with this label and presses the space bar.
pub fn press(label: &str, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        let tree = accessibility_tree(cx);
        let focused = tree["gpui_focus"].as_str().map(|id| &tree["nodes"][id]);
        if focused.is_some_and(|node| node["aria"]["label"] == *label) {
            cx.simulate_keystrokes("space");
            let keystroke = Keystroke::parse("space").unwrap();
            cx.simulate_event(KeyUpEvent { keystroke });
            cx.run_until_parked();
            return;
        }
        cx.simulate_keystrokes("tab");
    }
    panic!("the keyboard does not reach {label}");
}

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn a_settings_tab_of_a_plugin_changes_its_data(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Note.md", "Start\n")], init, cx);
    let id = start(&window, published("dataview"), cx);

    let settings = open_settings(&format!("plugin.{id}"), cx);
    let handle = settings.window_handle();
    wait_until(
        "the settings are drawn",
        cx,
        |cx| matches!(&*drawn(&window, cx), [tab] if tab.contains("Enable inline queries")),
    );
    click_in(handle, "div.checkbox-container", "", &window, cx);
    let data = format!(".obsidian/plugins/{id}/data.json");
    wait_until("the first switch is off", cx, |_| {
        let data = window.on_disk(&data).unwrap_or_default();
        data.contains("\"enableInlineDataview\": false")
    });
}
