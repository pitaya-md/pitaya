use crate::support::EditorTest;
use gpui::TestAppContext;
use pretty_assertions::assert_eq;

#[gpui::test]
fn copied_text_replaces_the_selection(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("^one| two", cx);
    test.press("cmd-c cmd-right cmd-v");
    assert_eq!(test.state(), "one twoone|");
    test.press("cmd-a cmd-x");
    assert_eq!(test.state(), "|");
    test.press("cmd-v");
    assert_eq!(test.state(), "one twoone|");
}
