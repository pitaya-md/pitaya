use std::{cell::RefCell, rc::Rc, time::Duration};

use formula_ui::Formulas;
use gpui::{App, Entity, TestAppContext};
use pretty_assertions::assert_eq;
use test_window::TestWindow;

fn open(note: &str, cx: &mut TestAppContext) -> (TestWindow, Entity<Formulas>) {
    let made = Rc::new(RefCell::new(None));
    let slot = made.clone();
    let start = move |cx: &mut App| {
        formula_ui::init(cx).expect("nothing else has the id");
        cx.observe_new::<Formulas>(move |_, _, cx| {
            slot.borrow_mut().replace(cx.entity());
        })
        .detach();
    };
    let window = TestWindow::new(&[("n.md", note)], start, cx);
    window.open_note("n.md", cx);
    settle(&window, cx);
    let formulas = made.borrow_mut().take().expect("the note shows");
    (window, formulas)
}

fn settle(window: &TestWindow, cx: &mut TestAppContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(1));
        window.update(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn formulas_follow_the_note_and_leave_its_text_alone(cx: &mut TestAppContext) {
    let note = |power| {
        format!(
            "Text $x^{power}$ and $x^{power}$ and $\\frac{{1$.\n\n> $$\n> a\n> + b\n> $$\n\n- **bold $y$**\n\n| a |\n| - |\n| $\\text{{a\\|b}}$ |"
        )
    };
    let (window, formulas) = open(&note(2), cx);
    let drawn = |cx: &TestAppContext| {
        formulas.read_with(cx, |formulas, _| {
            let drawn = formulas.drawn();
            let mut drawn: Vec<_> = drawn.map(|(text, is)| (text.to_owned(), is)).collect();
            drawn.sort();
            drawn
        })
    };
    let expected = |power: &str| {
        [
            ("\\frac{1", false),
            ("\\text{a|b}", true),
            ("a\n+ b", true),
            (power, true),
            ("y", true),
        ]
        .map(|(text, is)| (text.to_owned(), is))
    };
    assert_eq!(drawn(cx), expected("x^2"));

    window.write_outside("n.md", &note(3), cx);
    settle(&window, cx);
    assert_eq!(drawn(cx), expected("x^3"));
    assert_eq!(window.text(cx), note(3));
}
