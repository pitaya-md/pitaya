use gpui::TestAppContext;
use jiff::Zoned;
use test_window::TestWindow;

use crate::support::{click, drawn, init, published, start, wait_until};

const PANEL: &str = "plugin.calendar.calendar";

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn a_calendar_in_the_sidebar_makes_the_note_of_a_day(cx: &mut TestAppContext) {
    let today = Zoned::now().date();
    let note = format!("{today}.md");
    let window = TestWindow::new(&[("Start.md", "Start\n")], init, cx);
    window.open_note("Start.md", cx);
    start(&window, published("calendar"), cx);

    let month = today.strftime("%b").to_string();
    wait_until(
        "the calendar has a month",
        cx,
        |cx| matches!(&*drawn(&window, cx), [panel] if panel.contains(&month) && panel.contains("28")),
    );

    window.update(cx, |workspace, window, cx| {
        workspace.show_panel(PANEL, window, cx)
    });
    click("div.today", &today.day().to_string(), &window, cx);
    wait_until("the plugin asks in a dialog", cx, |cx| {
        let views = drawn(&window, cx);
        views.iter().any(|view| view.contains("does not exist"))
    });
    click("button", "Create", &window, cx);
    wait_until("the new note of today is open", cx, |cx| {
        let is_open = window.update(cx, |workspace, _, cx| {
            let path = workspace.pane().read(cx).active_path().cloned();
            path.is_some_and(|path| path.as_str() == note)
        });
        is_open && drawn(&window, cx).len() == 1
    });
    assert_eq!(window.on_disk(&note).as_deref(), Some(""));
}
