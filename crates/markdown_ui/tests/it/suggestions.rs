use crate::find::NoteTest;
use editor::actions::InsertTab;
use gpui::{KeyBinding, TestAppContext};
use markdown_ui::{SlashCommands, SuggestionSource};
use pretty_assertions::assert_eq;
use std::rc::Rc;

fn with_commands<'a>(
    marked: &str,
    cx: &'a mut TestAppContext,
) -> (NoteTest<'a>, Rc<dyn SuggestionSource>) {
    let mut test = NoteTest::new(marked, cx);
    let source: Rc<dyn SuggestionSource> = Rc::new(SlashCommands::default());
    add(&mut test, &source);
    (test, source)
}

fn add(test: &mut NoteTest, source: &Rc<dyn SuggestionSource>) {
    test.cx.update(|_, cx| {
        cx.bind_keys([KeyBinding::new("tab", InsertTab, Some("Editor"))]);
    });
    test.note
        .update(test.cx, |note, cx| note.add_suggestions(source, cx));
}

fn labels(test: &NoteTest) -> Vec<String> {
    test.cx.read(|cx| {
        let open = test.note.read(cx).suggestions(cx);
        let items = open.into_iter().flat_map(|open| &open.items);
        items.map(|item| item.label.to_string()).collect()
    })
}

#[gpui::test]
fn a_slash_lists_commands_and_enter_does_the_first(cx: &mut TestAppContext) {
    let (mut test, _source) = with_commands("‸", cx);
    test.write("/");
    assert_eq!(labels(&test).len(), 9);
    assert_eq!(labels(&test)[0], "Heading 1");
    test.write("num");
    assert_eq!(labels(&test), ["Numbered List"]);
    test.press("enter");
    assert_eq!(test.text(), "1. ");
    assert!(labels(&test).is_empty());
    test.press("cmd-z");
    assert_eq!(test.text(), "/num");
}
