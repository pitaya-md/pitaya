use crate::find::NoteTest;
use gpui::TestAppContext;
use pretty_assertions::assert_eq;

fn folds(test: &NoteTest) -> Vec<(usize, usize)> {
    let folds = test.read(|editor| editor.folded_ranges());
    folds.iter().map(|fold| (fold.start, fold.end)).collect()
}

const NOTE: &str = "# one\n\n- a\n  - b\n- c\n\n# two\nend";

#[gpui::test]
fn commands_fold_the_line_or_what_it_is_in(cx: &mut TestAppContext) {
    let mut test = NoteTest::new(&NOTE.replace("  - b", "  - ‸b"), cx);
    test.press("cmd-alt-[");
    assert_eq!(folds(&test), [(10, 16)]);
    assert_eq!(test.selected(), (10, 10));
    test.press("cmd-alt-[");
    assert_eq!(folds(&test), []);
    test.press("cmd-alt-[ cmd-alt-]");
    assert_eq!(folds(&test), []);
    test.press("cmd-up cmd-alt-[");
    assert_eq!(folds(&test), [(5, 21)]);
    test.press("cmd-alt-]");
    test.cx.dispatch_action(markdown_ui::actions::FoldAll);
    assert_eq!(folds(&test), [(5, 21), (27, 31)]);
    test.cx.dispatch_action(markdown_ui::actions::UnfoldAll);
    assert_eq!(folds(&test), []);
}
