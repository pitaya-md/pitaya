use crate::support::EditorTest;
use editor::{ChangeSet, EditKind, Selection};
use gpui::TestAppContext;
use pretty_assertions::{assert_eq, assert_ne};
use std::ops::Range;

const TEXT: &str = "# one\na\nb\n# two";

fn fold(test: &mut EditorTest, range: Range<usize>) {
    test.edit(|editor, _, cx| editor.fold([range], cx)).unwrap();
}

fn folds(test: &EditorTest) -> Vec<(usize, usize)> {
    let folds = test.read(|editor| editor.folded_ranges());
    folds.iter().map(|fold| (fold.start, fold.end)).collect()
}

#[gpui::test]
fn a_deletion_opens_a_fold_before_it_takes_from_it(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("", cx);
    for (caret, keys) in [
        (9, "backspace"),
        (9, "alt-backspace"),
        (5, "delete"),
        (2, "ctrl-k"),
        (9, "cmd-backspace"),
    ] {
        test.edit(|editor, _, cx| {
            editor.select_all(cx);
            editor.insert(TEXT, EditKind::Other, cx);
            editor.set_selections(Selection::caret(caret), cx);
        });
        fold(&mut test, 5..9);
        test.press(keys);
        assert_eq!(test.text(), TEXT, "{keys}");
        assert!(folds(&test).is_empty(), "{keys}");
        test.press(keys);
        assert_ne!(test.text(), TEXT, "{keys}");
    }
}

#[gpui::test]
fn undo_gives_back_the_text_around_and_in_a_fold(cx: &mut TestAppContext) {
    let mut test = EditorTest::new(TEXT, cx);
    fold(&mut test, 5..9);
    for (range, new, left) in [(0..0, "x", vec![(6, 10)]), (7..8, "\nab", vec![(6, 12)])] {
        test.edit(|editor, _, cx| {
            let changes = ChangeSet::new(editor.snapshot(), [(range, new)]).unwrap();
            editor.apply(changes, Selection::caret(0), cx).unwrap();
        });
        assert_eq!(folds(&test), left);
    }
    test.edit(|editor, _, cx| editor.undo(cx));
    test.edit(|editor, _, cx| editor.undo(cx));
    assert_eq!(test.text(), TEXT);
}
