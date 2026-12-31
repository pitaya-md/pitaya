use crate::{
    support::{preview, shown_in},
    window::PreviewTest,
};
use editor::{DecorationKind, Replacement};
use gpui::{TestAppContext, point, px};
use pretty_assertions::assert_eq;

#[gpui::test]
fn a_check_box_changes_the_note_and_leaves_the_caret(cx: &mut TestAppContext) {
    let mut test = PreviewTest::new("- [ ] one\n- [x] two\n\nend‸", cx);
    let done = format!(" ✅ {}", date_picker::today().unwrap());
    let caret = |test: &PreviewTest| test.read(|editor| editor.selections().primary().head);
    let inside = point(px(4.), px(0.));
    test.click(test.position(2) + inside);
    assert_eq!(test.text(), format!("- [x] one{done}\n- [x] two\n\nend"));

    let shown = format!("{{done}} one{done}\n{{done}} two\n\nend");
    assert_eq!(test.shown(), shown);
    test.click(test.position(12 + done.len()) + inside);
    assert_eq!(test.text(), format!("- [x] one{done}\n- [ ] two\n\nend"));
    assert_eq!(caret(&test), test.text().len());
    test.cx.simulate_keystrokes("cmd-z");
    assert_eq!(test.text(), format!("- [x] one{done}\n- [x] two\n\nend"));
    test.edit(|editor, _| editor.set_read_only(true));
    test.click(test.position(2) + inside);
    assert_eq!(test.text(), format!("- [x] one{done}\n- [x] two\n\nend"));
}

#[gpui::test]
fn frontmatter_cannot_be_reached(cx: &mut TestAppContext) {
    let test = PreviewTest::new("---\na: b\n---\ntext‸", cx);
    test.cx.simulate_keystrokes("cmd-a backspace");
    assert_eq!(test.text(), "---\na: b\n---\n");
    test.cx.simulate_input("new");
    assert_eq!(test.text(), "---\na: b\n---\nnew");
}

#[gpui::test(iterations = 5)]
fn a_large_note_never_shows_a_decoration_on_the_wrong_text(cx: &mut TestAppContext) {
    let mut note = "one **two** three\n\n".repeat(8_000);
    note.push_str("last ‸line");
    let test = PreviewTest::new(&note, cx);
    for key in ["a", "backspace", "enter", "*", "b", "*", "cmd-z"] {
        test.cx.update(|window, cx| {
            window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx)
        });
        let text = test.text();
        for decoration in test.decorations().iter() {
            if matches!(
                decoration.kind(),
                DecorationKind::Replace(Replacement::Hidden)
            ) {
                let hidden = &text[decoration.range()];
                assert!(matches!(hidden, "**" | "*"), "{hidden:?} is hidden");
            }
        }
    }
    test.cx.run_until_parked();
    let text = test.text();
    let fresh = preview(&text);
    assert_eq!(
        shown_in(&text, &test.decorations(), None),
        shown_in(&text, fresh.decorations(), None)
    );
}
