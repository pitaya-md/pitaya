use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use test_window::TestWindow;

use crate::common::{DONE, OPEN, books, keys, ready};

const BOARD: &str = "  views:
    - id: board
      type: board
      name: Board
";

/// The names of each group, as the board has them side by side.
fn columns(window: &TestWindow, cx: &TestAppContext) -> Vec<Vec<String>> {
    let columns = ready(window, cx, |ready| {
        let groups = ready.evaluation.groups().iter();
        let names = groups.map(|group| {
            let rows = group.rows.iter().filter_map(|id| ready.database.row(*id));
            rows.map(|row| row.title.clone()).collect()
        });
        names.collect()
    });
    columns.unwrap()
}

#[gpui::test]
fn a_card_goes_to_the_next_group_with_the_focus(cx: &mut TestAppContext) {
    let window = books(BOARD, cx);
    assert_eq!(columns(&window, cx), [["Dune"], ["Emma"], ["Ivanhoe"]]);

    keys("alt-right", &window, cx);
    let dune = window.on_disk("Books/Dune.md").unwrap();
    assert!(dune.contains(DONE) && !dune.contains(OPEN), "{dune}");

    // The column of notes without a status is the last one, and the value goes away there.
    keys("alt-right", &window, cx);
    assert!(!window.on_disk("Books/Dune.md").unwrap().contains("status"));
    keys("shift-enter", &window, cx);
    window.typed("x", cx);
    assert!(window.text(cx).ends_with("sand"));
}
