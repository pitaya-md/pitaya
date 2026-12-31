use crate::support::EditorTest;
use gpui::TestAppContext;
use pretty_assertions::assert_eq;

#[gpui::test]
fn movement_follows_characters_words_and_lines(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("|one e\u{301}👩‍👩‍👧\ntwo", cx);
    test.press("right right right right right");
    assert_eq!(test.state(), "one e\u{301}|👩‍👩‍👧\ntwo");
    test.press("right right");
    assert_eq!(test.state(), "one e\u{301}👩‍👩‍👧\n|two");
    test.press("left alt-left");
    assert_eq!(test.state(), "one |e\u{301}👩‍👩‍👧\ntwo");
    test.press("cmd-left");
    assert_eq!(test.state(), "|one e\u{301}👩‍👩‍👧\ntwo");
    test.press("alt-right shift-cmd-right");
    assert_eq!(test.state(), "one^ e\u{301}👩‍👩‍👧|\ntwo");
    test.press("cmd-down");
    assert_eq!(test.state(), "one e\u{301}👩‍👩‍👧\ntwo|");
    test.press("cmd-up");
    assert_eq!(test.state(), "|one e\u{301}👩‍👩‍👧\ntwo");
}
