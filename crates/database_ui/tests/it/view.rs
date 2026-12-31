use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use test_window::TestWindow;
use workspace::actions::CloseTab;

use crate::common::{SETTINGS, books, draw, keys, names, page, ready};

const READ_BOOKS: &str = "  views:
    - id: table
      type: table
      name: Table
      filters:
        - { key: read, op: is, value: true }
";

#[gpui::test]
fn a_new_row_is_what_the_filters_ask_for(cx: &mut TestAppContext) {
    let window = books(READ_BOOKS, cx);
    keys("down enter", &window, cx);
    assert!(
        window
            .on_disk("Books/Untitled.md")
            .unwrap()
            .contains("read: true")
    );
    assert_eq!(names(&window, cx), ["Emma", "Untitled"]);
}

const TWO_VIEWS: &str = "  views:
    - id: table
      type: table
      name: Table
    - id: board
      type: board
      name: Board
";

fn shown_view(window: &TestWindow, cx: &TestAppContext) -> String {
    ready(window, cx, |ready| ready.view().id.clone()).unwrap()
}

fn open_again(window: &TestWindow, cx: &mut TestAppContext) {
    window.act(CloseTab, cx);
    assert!(page(window, cx).is_none());
    window.open_note(SETTINGS, cx);
    draw(window, cx);
}

#[gpui::test]
fn a_database_opens_with_its_default_view(cx: &mut TestAppContext) {
    let window = books(TWO_VIEWS, cx);
    assert_eq!(shown_view(&window, cx), "table");

    let shown = page(&window, cx).unwrap();
    shown.update(cx, |page, cx| page.set_default_view("board".to_owned(), cx));
    draw(&window, cx);
    let settings = window.on_disk(SETTINGS).unwrap();
    assert!(settings.contains("defaultView: board"), "{settings}");
    assert_eq!(shown_view(&window, cx), "table");

    open_again(&window, cx);
    assert_eq!(shown_view(&window, cx), "board");
}

#[gpui::test]
fn a_deleted_view_is_gone_and_the_notes_stay(cx: &mut TestAppContext) {
    let settings = format!("  defaultView: board\n{TWO_VIEWS}");
    let window = books(&settings, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    assert_eq!(shown_view(&window, cx), "board");

    let shown = page(&window, cx).unwrap();
    for answer in ["Cancel", "Delete View"] {
        window.update(cx, |_, window, cx| {
            shown.update(cx, |page, cx| {
                page.delete_view("board".to_owned(), "Board", window, cx);
            });
        });
        cx.simulate_prompt_answer(answer);
        draw(&window, cx);
        let is_there = window.on_disk(SETTINGS).unwrap().contains("board");
        assert_eq!(is_there, answer == "Cancel");
    }
    assert_eq!(shown_view(&window, cx), "table");
    assert_eq!(names(&window, cx), ["Dune", "Emma", "Ivanhoe"]);

    open_again(&window, cx);
    assert_eq!(shown_view(&window, cx), "table");
}
