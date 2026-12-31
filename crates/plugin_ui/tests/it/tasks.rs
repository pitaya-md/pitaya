use gpui::TestAppContext;
use test_window::TestWindow;

use crate::support::{click, drawn, init, published, start, wait_until, wait_until_still};

const FILES: &[(&str, &str)] = &[
    ("Open.md", "# Open\n\n```tasks\nnot done\n```\n"),
    ("Home.md", "- [ ] Paint the door\n- [x] Buy paint\n"),
];

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn a_query_lists_open_tasks_and_ticks_one_in_its_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(FILES, init, cx);
    window.open_note("Open.md", cx);
    start(&window, published("obsidian-tasks-plugin"), cx);
    wait_until(
        "the query lists the open task",
        cx,
        |cx| matches!(&*drawn(&window, cx), [list] if list.contains("Paint the door") && !list.contains("Buy paint")),
    );

    wait_until_still(&window, cx);
    click("input.task-list-item-checkbox", "", &window, cx);
    wait_until("the task is ticked in its note", cx, |_| {
        let note = window.on_disk("Home.md").unwrap_or_default();
        note.starts_with("- [x] Paint the door ✅")
    });
    wait_until(
        "the query leaves it out",
        cx,
        |cx| matches!(&*drawn(&window, cx), [list] if !list.contains("Paint the door")),
    );
}
