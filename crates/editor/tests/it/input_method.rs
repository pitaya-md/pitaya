use crate::support::EditorTest;
use editor::ChangeSet;
use gpui::{EntityInputHandler, TestAppContext};
use pretty_assertions::assert_eq;

fn compose(test: &mut EditorTest, text: &str) {
    let end = text.encode_utf16().count();
    test.edit(|editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx);
    });
}

fn commit(test: &mut EditorTest, text: &str) {
    test.edit(|editor, window, cx| editor.replace_text_in_range(None, text, window, cx));
}

fn marked(test: &mut EditorTest) -> Option<std::ops::Range<usize>> {
    test.edit(|editor, window, cx| editor.marked_text_range(window, cx))
}

#[gpui::test]
fn a_dead_key_composes_one_character(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("caf|!", cx);
    compose(&mut test, "´");
    assert_eq!(test.state(), "caf´|!");
    assert_eq!(marked(&mut test), Some(3..4));
    commit(&mut test, "é");
    assert_eq!(test.state(), "café|!");
    assert_eq!(marked(&mut test), None);
    test.press("cmd-z");
    assert_eq!(test.state(), "caf|!");
    test.press("cmd-shift-z");
    assert_eq!(test.state(), "café|!");
}

#[gpui::test]
fn a_composition_is_one_undo_step(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("🇧🇷 |", cx);
    for text in ["k", "か", "かn", "かんじ", "漢字"] {
        compose(&mut test, text);
    }
    assert_eq!(marked(&mut test), Some(5..7));
    commit(&mut test, "漢字");
    assert_eq!(test.state(), "🇧🇷 漢字|");
    test.press("cmd-z");
    assert_eq!(test.state(), "🇧🇷 |");
}

#[gpui::test]
fn a_cancelled_composition_leaves_nothing(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("a|b", cx);
    compose(&mut test, "か");
    compose(&mut test, "");
    assert_eq!(test.state(), "a|b");
    assert_eq!(marked(&mut test), None);
    test.simulate_input("x");
    test.press("cmd-z");
    assert_eq!(test.state(), "a|b");
}

#[gpui::test]
fn ranges_are_exchanged_in_utf16(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("👩‍👩‍👧 ^é|", cx);
    test.edit(|editor, window, cx| {
        let selected = editor.selected_text_range(false, window, cx).unwrap();
        assert_eq!(selected.range, 9..10);
        let mut adjusted = None;
        let text = editor.text_for_range(0..8, &mut adjusted, window, cx);
        assert_eq!(text.as_deref(), Some("👩‍👩‍👧"));
        assert_eq!(adjusted, Some(0..8));
        assert_eq!(editor.text_length_utf16(window, cx), Some(10));
    });
}

#[gpui::test]
fn a_change_of_the_app_leaves_a_composition_alone(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("then caf|!", cx);
    compose(&mut test, "´");
    test.edit(|editor, _, cx| {
        let changes = ChangeSet::new(editor.snapshot(), [(0..4, "just now")]).unwrap();
        let buffer = editor.buffer().clone();
        buffer
            .update(cx, |buffer, cx| buffer.amend(changes, cx))
            .unwrap();
    });
    assert_eq!(test.state(), "just now caf´|!");
    assert_eq!(marked(&mut test), Some(12..13));
    commit(&mut test, "é");
    assert_eq!(test.state(), "just now café|!");
    assert_eq!(marked(&mut test), None);
    test.press("cmd-z");
    assert_eq!(test.state(), "then caf|!");
    test.press("cmd-shift-z");
    assert_eq!(test.state(), "just now café|!");
}
