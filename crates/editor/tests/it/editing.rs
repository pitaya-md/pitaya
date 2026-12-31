use crate::support::EditorTest;
use editor::{ChangeSet, Editor, Selection};
use gpui::{Context, TestAppContext};
use pretty_assertions::assert_eq;

#[gpui::test]
fn typing_replaces_the_selection(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("one ^two| three", cx);
    test.simulate_input("2");
    assert_eq!(test.state(), "one 2| three");
    test.press("enter tab");
    assert_eq!(test.state(), "one 2\n\t| three");
}

#[gpui::test]
fn deletion_removes_whole_characters(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("e\u{301}👩‍👩‍👧🇧🇷| x", cx);
    test.press("backspace");
    assert_eq!(test.state(), "e\u{301}👩‍👩‍👧| x");
    test.press("backspace");
    assert_eq!(test.state(), "e\u{301}| x");
    test.press("backspace");
    assert_eq!(test.state(), "| x");
    test.press("backspace delete");
    assert_eq!(test.state(), "|x");
}

#[gpui::test]
fn every_caret_edits(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("a|\nb|\nc|", cx);
    test.simulate_input("12");
    assert_eq!(test.state(), "a12|\nb12|\nc12|");
    test.press("backspace");
    assert_eq!(test.state(), "a1|\nb1|\nc1|");
    test.press("escape");
    test.simulate_input("!");
    assert_eq!(test.text(), "a1!\nb1\nc1");
}

#[gpui::test]
fn undo_restores_text_and_selections(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("one ^two| three", cx);
    test.simulate_input("2");
    test.press("left left");
    test.press("cmd-z");
    assert_eq!(test.state(), "one ^two| three");
    test.press("cmd-shift-z");
    assert_eq!(test.state(), "one 2| three");
}

#[gpui::test]
fn a_read_only_editor_keeps_its_text(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("one ^two|", cx);
    test.edit(|editor, _, _| editor.set_read_only(true));
    test.simulate_input("x");
    test.press("backspace enter cmd-x");
    assert_eq!(test.state(), "one ^two|");
}

#[gpui::test]
fn edits_from_elsewhere_move_the_selections(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("one ^two| three", cx);
    let buffer = test.buffer.clone();
    test.update(|_, cx| {
        buffer
            .update(cx, |buffer, cx| {
                buffer.edit([(0..3, "first"), (7..7, "!")], cx)
            })
            .unwrap();
    });
    assert_eq!(test.state(), "first ^two|! three");
}

#[gpui::test]
fn an_applied_change_is_one_undo_step(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("one two|", cx);
    test.simulate_input("!");
    let apply = |editor: &mut Editor, cx: &mut Context<Editor>| {
        let edits = [(0..3, "1"), (4..7, "2")];
        let changes = ChangeSet::new(editor.snapshot(), edits).unwrap();
        editor.apply(changes, Selection::new(0, 3), cx)
    };
    test.edit(|editor, _, cx| apply(editor, cx)).unwrap();
    assert_eq!(test.state(), "^1 2|!");
    test.press("cmd-z");
    assert_eq!(test.state(), "one two!|");
    test.edit(|editor, _, cx| {
        editor.set_read_only(true);
        apply(editor, cx)
    })
    .unwrap();
    assert_eq!(test.state(), "one two!|");
}
