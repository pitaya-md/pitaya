use crate::{commands::mark, window::PreviewTest};
use gpui::{EntityInputHandler, TestAppContext};
use pretty_assertions::assert_eq;

impl PreviewTest<'_> {
    fn marked(&self) -> String {
        let selections = self.read(|editor| editor.selections().clone());
        mark(&self.text(), &selections)
    }

    fn press(&mut self, keys: &str) -> String {
        self.cx.simulate_keystrokes(keys);
        self.marked()
    }
}

#[gpui::test]
fn each_key_is_one_undo_step(cx: &mut TestAppContext) {
    for (before, key, after) in [
        ("1. a‸\n2. b\n3. c", "enter", "1. a\n2. ‸\n3. b\n4. c"),
        ("1. a\n2. b‸\n3. c", "tab", "1. a\n   1. b‸\n2. c"),
        ("- a\n  - b‸", "shift-tab", "- a\n- b‸"),
        ("- a‸\r\n- b", "enter", "- a\r\n- ‸\r\n- b"),
        ("- a‸", "shift-enter", "- a\n  ‸"),
        ("‹a b‸", "cmd-b", "**‹a b‸**"),
        ("‹a b‸", "cmd-i", "*‹a b‸*"),
        ("‹a b‸", "cmd-shift-x", "~~‹a b‸~~"),
        ("‹a b‸", "cmd-shift-h", "==‹a b‸=="),
        ("‹a b‸", "cmd-shift-c", "`‹a b‸`"),
        ("‹a b‸", "cmd-shift-k", "[a b](‸)"),
        ("a‸", "cmd-shift-l", "- [ ] a‸"),
        ("- [x] a‸", "cmd-l", "- [ ] a‸"),
        ("a‸", "cmd-alt-1", "# a‸"),
        ("a‸", "cmd-alt-6", "###### a‸"),
    ] {
        let mut test = PreviewTest::new(before, cx);
        assert_eq!(test.press(key), after, "{key} in {before:?}");
        assert_eq!(test.press("cmd-z"), before, "undoing {key} in {before:?}");
        assert_eq!(test.press("cmd-shift-z"), after, "redoing {key}");
    }
}

gpui::actions!(test, [FocusPrevious]);

#[gpui::test]
fn an_input_method_keeps_its_keys(cx: &mut TestAppContext) {
    let mut test = PreviewTest::new("- a‸", cx);
    let editor = test.editor.clone();
    test.cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "に", None, window, cx);
        });
    });
    assert!(test.read(|editor| editor.is_composing()));
    for key in ["tab", "cmd-b", "cmd-l", "shift-tab"] {
        let before = test.text();
        test.press(key);
        let after = test.text();
        assert!(
            !after.contains("**") && !after.contains("[ ]"),
            "{key} made {after:?}"
        );
        assert!(
            after.starts_with("- a"),
            "{key} turned {before:?} into {after:?}"
        );
    }
}

#[gpui::test]
fn a_read_only_note_stays_as_it_is(cx: &mut TestAppContext) {
    let mut test = PreviewTest::new("- ‹a‸", cx);
    test.edit(|editor, _| editor.set_read_only(true));
    assert_eq!(test.press("enter tab cmd-b cmd-l cmd-alt-1"), "- ‹a‸");
}
