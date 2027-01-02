use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use pretty_assertions::assert_eq;
use test_window::TestWindow;

use crate::common::{DONE, OPEN, SETTINGS, books, draw, keys, ready};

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

/// Takes the card of Dune by its corner and holds it this far from the card of Emma.
fn hold_dune(
    from_emma: Point<Pixels>,
    window: &TestWindow,
    cx: &mut TestAppContext,
) -> Point<Pixels> {
    draw(window, cx);
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    let corner = |card, visual: &mut VisualTestContext| {
        visual.debug_bounds(card).unwrap().origin + point(px(8.), px(8.))
    };
    let dune = corner("card-Books/Dune.md", &mut visual);
    let place = corner("card-Books/Emma.md", &mut visual) + from_emma;
    visual.simulate_mouse_down(dune, MouseButton::Left, Modifiers::none());
    for position in [dune + point(px(10.), px(0.)), place, place] {
        visual.simulate_mouse_move(position, MouseButton::Left, Modifiers::none());
    }
    place
}

fn let_go(at: Point<Pixels>, window: &TestWindow, cx: &mut TestAppContext) {
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    draw(window, cx);
}

#[gpui::test]
fn a_dragged_card_keeps_the_place_where_it_was_dropped(cx: &mut TestAppContext) {
    let window = books(BOARD, cx);
    let place = hold_dune(point(px(0.), px(40.)), &window, cx);
    let_go(place, &window, cx);
    assert_eq!(columns(&window, cx)[1], ["Emma", "Dune"]);
    assert!(window.on_disk("Books/Dune.md").unwrap().contains(DONE));

    let place = hold_dune(point(px(0.), px(-4.)), &window, cx);
    let_go(place, &window, cx);
    assert_eq!(columns(&window, cx)[1], ["Dune", "Emma"]);
}

#[gpui::test]
fn escape_gives_a_held_card_back(cx: &mut TestAppContext) {
    let window = books(BOARD, cx);
    let settings = window.on_disk(SETTINGS);
    let place = hold_dune(point(px(0.), px(40.)), &window, cx);
    keys("escape", &window, cx);
    let_go(place, &window, cx);
    assert_eq!(columns(&window, cx), [["Dune"], ["Emma"], ["Ivanhoe"]]);
    assert!(window.on_disk("Books/Dune.md").unwrap().contains(OPEN));
    assert_eq!(window.on_disk(SETTINGS), settings);
}
