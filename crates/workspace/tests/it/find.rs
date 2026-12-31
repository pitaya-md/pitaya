use editor::Editor;
use gpui::{Entity, TestAppContext};
use pretty_assertions::assert_eq;

use crate::support::TestWindow;

const NOTES: &[(&str, &str)] = &[("a.md", "one two one two one"), ("b.md", "three one")];

pub fn editor(window: &TestWindow, cx: &TestAppContext) -> Entity<Editor> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        note.read(cx).editor().clone()
    })
}

fn matches(editor: &Entity<Editor>, cx: &TestAppContext) -> usize {
    editor.read_with(cx, |editor, _| editor.matches().len())
}

#[gpui::test]
fn replaces_and_saves(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, cx);
    window.open_note("a.md", cx);
    window.keys("shift-right shift-right shift-right secondary-alt-f", cx);
    assert_eq!(matches(&editor(&window, cx), cx), 3);
    window.keys("tab", cx);
    window.typed("1", cx);
    window.keys("enter secondary-s", cx);
    assert_eq!(window.on_disk("a.md").as_deref(), Some("1 two one two one"));
}
