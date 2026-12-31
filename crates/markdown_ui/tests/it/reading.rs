use crate::find::NoteTest;
use editor::Bias;
use gpui::{Modifiers, Pixels, Point, TestAppContext, point, px};
use pretty_assertions::assert_eq;

fn at(test: &NoteTest, offset: usize) -> Point<Pixels> {
    let caret = test.read(|editor| editor.caret_bounds(offset, Bias::Right));
    let caret = caret.unwrap();
    point(caret.left() + px(2.), caret.center().y)
}

#[gpui::test]
fn keys_and_the_clipboard_leave_the_note_as_it_is(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("- [ ] on‸e\n- two", cx);
    test.press("cmd-a cmd-c cmd-right cmd-e");
    test.write("x");
    test.press(
        "backspace delete enter tab shift-tab cmd-v cmd-x cmd-b cmd-l cmd-alt-1 shift-enter",
    );
    assert_eq!(test.text(), "- [ ] one\n- two");
    test.press("cmd-e enter");
    assert_eq!(test.text(), "- [ ] one\n- two\n- ");
    test.press("cmd-e cmd-z");
    assert_eq!(test.text(), "- [ ] one\n- two");
}

#[gpui::test]
fn check_boxes_work_and_can_be_undone(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("- [ ] one\n\nend‸", cx);
    test.press("cmd-e");
    let text = at(&test, 6);
    for x in 0..30 {
        if test.text().contains("[x]") {
            break;
        }
        let position = point(text.x - px(x as f32), text.y);
        test.cx.simulate_click(position, Modifiers::none());
    }
    let done = date_picker::today().unwrap();
    assert_eq!(test.text(), format!("- [x] one ✅ {done}\n\nend"));
    test.press("cmd-z");
    assert_eq!(test.text(), "- [ ] one\n\nend");
}
