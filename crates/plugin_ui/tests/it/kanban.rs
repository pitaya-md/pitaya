use gpui::TestAppContext;
use test_window::TestWindow;

use crate::support::{click, drag, drawn, init, published, start, wait_until, wait_until_still};

const BOARD: &str = "---\n\nkanban-plugin: board\n\n---\n\n## Doing\n\n- [ ] Paint the door\n- [ ] Buy paint\n\n\n## Done\n\n- [ ] Measure\n\n\n";

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn a_board_opens_and_a_card_moves_to_another_lane(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Start.md", "Start\n"), ("Board.md", BOARD)], init, cx);
    window.open_note("Start.md", cx);
    start(&window, published("obsidian-kanban"), cx);
    window.open_note("Board.md", cx);
    wait_until("the note opens as a board", cx, |cx| {
        let views = drawn(&window, cx);
        views.iter().any(|board| {
            ["Doing", "Paint the door", "Done", "Measure"]
                .iter()
                .all(|part| board.contains(part))
        })
    });

    let item = "div.kanban-plugin__item";
    drag(
        (item, "Paint the door"),
        (item, "Measure"),
        "something-is-dragging",
        &window,
        cx,
    );
    wait_until("the note has the card in the other lane", cx, |_| {
        let note = window.on_disk("Board.md").unwrap_or_default();
        note.find("## Done") < note.find("Paint the door")
    });
}

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn a_new_card_is_written_on_the_board(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Board.md", BOARD)], init, cx);
    start(&window, published("obsidian-kanban"), cx);
    window.open_note("Board.md", cx);
    wait_until("the note opens as a board", cx, |cx| {
        drawn(&window, cx)
            .iter()
            .any(|board| board.contains("Measure"))
    });
    wait_until_still(&window, cx);
    click(
        "button.kanban-plugin__new-item-button",
        "+ Add a card",
        &window,
        cx,
    );
    wait_until_still(&window, cx);
    window.typed("Sweep", cx);
    window.keys("enter", cx);
    wait_until("the note has the card", cx, |_| {
        let note = window.on_disk("Board.md").unwrap_or_default();
        note.contains("- [ ] Sweep")
    });
}
