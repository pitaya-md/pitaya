use gpui::{ParentElement, Styled, TestAppContext, div, px};
use ui::{Button, dialog_buttons, dialog_footer};

use crate::{area, bounds, show};

#[gpui::test]
fn long_buttons_stay_inside_of_a_dialog(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| {
        let button = |id: &'static str| {
            let button = Button::new(id, "Usar um arquivo de exportação");
            div().child(area(id, button))
        };
        let buttons = dialog_buttons()
            .child(button("forget"))
            .child(button("discard"))
            .child(button("go-on"));
        let footer = dialog_footer(Some(button("start")), buttons);
        area("dialog", div().w(px(480.)).child(footer))
    });
    let dialog = bounds(cx, "dialog");
    for name in ["start", "forget", "discard", "go-on"] {
        let button = bounds(cx, name);
        assert!(
            button.left() >= dialog.left() && button.right() <= dialog.right(),
            "{name} is at {button:?}, outside of {dialog:?}"
        );
    }
    assert!(bounds(cx, "start").bottom() <= bounds(cx, "forget").top());
    assert_eq!(bounds(cx, "go-on").right(), dialog.right());
}
