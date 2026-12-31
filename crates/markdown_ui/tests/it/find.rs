use crate::support::{parse_selection, style};
use css::ColorScheme;
use editor::{Buffer, Editor};
use gpui::{
    AppContext, Entity, Focusable, KeyUpEvent, Keystroke, OperatingSystem, PlatformInfo,
    PlatformTarget, TestAppContext, VisualTestContext,
};
use markdown_ui::{LivePreview, NoteEditor};
use pretty_assertions::assert_eq;
use theme::Theme;

/// A note in a window, driven with keys.
pub struct NoteTest<'a> {
    pub note: Entity<NoteEditor>,
    pub editor: Entity<Editor>,
    pub cx: &'a mut VisualTestContext,
}

impl<'a> NoteTest<'a> {
    pub fn new(marked: &str, cx: &'a mut TestAppContext) -> Self {
        let (text, selection) = parse_selection(marked);
        cx.set_platform_info(PlatformInfo {
            os: OperatingSystem::Mac,
            target: PlatformTarget::Native,
        });
        cx.update(|cx| {
            ui::init(cx);
            markdown_ui::bind_default_keys(cx);
        });
        let style = style(Theme::builtin(ColorScheme::Light));
        let buffer = cx.new(|_| Buffer::new(&text));
        let look = style.editor_style().clone();
        let (note, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| Editor::new(buffer, look, window, cx));
            let preview = cx.new(|cx| LivePreview::new(editor.clone(), style, |_| None, cx));
            window.activate_window();
            window.focus(&editor.focus_handle(cx), cx);
            NoteEditor::new(editor, Some(preview), window, cx)
        });
        let editor = cx.read(|cx| note.read(cx).editor().clone());
        if let Some(selection) = selection {
            editor.update(cx, |editor, cx| editor.set_selections(selection, cx));
        }
        cx.run_until_parked();
        Self { note, editor, cx }
    }

    pub fn press(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            let keystroke = Keystroke::parse(key).unwrap();
            self.cx.simulate_event(KeyUpEvent { keystroke });
            self.cx.run_until_parked();
        }
    }

    pub fn write(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    pub fn read<R>(&self, f: impl FnOnce(&Editor) -> R) -> R {
        self.cx.read(|cx| f(self.editor.read(cx)))
    }

    pub fn text(&self) -> String {
        self.read(|editor| editor.snapshot().to_string())
    }

    pub fn selected(&self) -> (usize, usize) {
        let range = self.read(|editor| editor.selections().primary().range());
        (range.start, range.end)
    }

    fn match_count(&self) -> usize {
        self.read(|editor| editor.matches().len())
    }
}

#[gpui::test]
fn stepping_goes_around_the_ends(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("‸one two one ones", cx);
    test.press("cmd-f");
    test.write("one");
    for (keys, start) in [
        ("cmd-g", 8),
        ("enter", 12),
        ("cmd-g", 0),
        ("cmd-shift-g", 12),
        ("shift-enter", 8),
    ] {
        test.press(keys);
        assert_eq!(test.selected().0, start, "{keys}");
    }
    test.press("escape cmd-g");
    assert_eq!(test.selected(), (12, 15));
    assert_eq!(test.match_count(), 0);
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn the_selection_is_what_is_searched_for(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("two ‹one‸ two one", cx);
    test.press("cmd-f");
    assert_eq!((test.match_count(), test.selected()), (2, (4, 7)));
    test.press("escape");
    test.editor.update(test.cx, |editor, cx| {
        editor.set_selections(Selection::new(0, 3), cx);
    });
    test.press("cmd-alt-e cmd-g");
    assert_eq!(test.selected(), (8, 11));
    let shared = test.cx.read(|cx| cx.read_from_find_pasteboard());
    assert_eq!(shared.unwrap().text().unwrap(), "two");
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn the_search_of_another_app_goes_on_here(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("‸one two", cx);
    test.cx
        .update(|_, cx| cx.write_to_find_pasteboard(gpui::ClipboardItem::new_string("two".into())));
    test.press("cmd-g");
    assert_eq!(test.selected(), (4, 7));
}

#[gpui::test]
fn a_read_only_note_is_searched_and_not_replaced(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("‸one one", cx);
    test.editor
        .update(test.cx, |editor, _| editor.set_read_only(true));
    test.press("cmd-alt-f");
    test.write("one");
    test.press("enter");
    assert_eq!((test.match_count(), test.selected()), (2, (4, 7)));
    assert_eq!(test.text(), "one one");
}

#[gpui::test]
fn matches_are_replaced_one_by_one(cx: &mut TestAppContext) {
    let source = "one **one**\n- [ ] one\n";
    let mut test = NoteTest::new(&format!("‸{source}"), cx);
    test.press("cmd-alt-f");
    test.write("one");
    test.press("tab");
    test.write("two");
    test.press("enter");
    assert_eq!(test.text(), "two **one**\n- [ ] one\n");
    assert_eq!(test.selected(), (6, 9));
    test.press("enter enter");
    assert_eq!(test.text(), source.replace("one", "two"));
    test.press("escape cmd-z cmd-z cmd-z");
    assert_eq!(test.text(), source);
}

#[gpui::test]
fn what_is_replaced_stays_in_its_cell(cx: &mut TestAppContext) {
    let mut test = NoteTest::new("‸| one | b |\n|--|--|\n| c | one\n\none\n", cx);
    test.press("cmd-alt-f");
    test.write("one");
    test.press("tab");
    test.write("x|y");
    test.press("enter enter enter");
    assert_eq!(test.text(), "| x\\|y | b |\n|--|--|\n| c | x\\|y\n\nx|y\n");
}
