#![allow(
    clippy::single_range_in_vec_init,
    reason = "a search gives a list of ranges, often of one"
)]

use crate::support::EditorTest;
use editor::{Buffer, FindOptions, FindQuery, Selection, Snapshot};
use gpui::TestAppContext;
use pretty_assertions::assert_eq;

const CASE: FindOptions = FindOptions {
    matches_case: true,
    whole_words: false,
    is_regex: false,
};
const REGEX: FindOptions = FindOptions {
    matches_case: false,
    whole_words: false,
    is_regex: true,
};

fn snapshot(text: &str) -> Snapshot {
    Buffer::new(text).snapshot()
}

fn query(text: &str, options: FindOptions) -> FindQuery {
    FindQuery::new(text, options).unwrap().unwrap()
}

fn replaced(text: &str, search: &str, options: FindOptions, with: &str) -> String {
    let text = snapshot(text);
    let query = query(search, options);
    let matches = query.find(&text, 0);
    let ending = Buffer::new(&text.to_string()).line_ending();
    let changes = query.replace(&text, &matches, with, ending).unwrap();
    text.apply(&changes).to_string()
}

#[test]
fn a_replacement_uses_the_groups_of_the_match() {
    let dates = |with| replaced("2026-12-24", r"(?<y>\d+)-(\d+)-(\d+)", REGEX, with);
    assert_eq!(dates("$3.$2.$1"), "24.12.2026");
    assert_eq!(dates("${y}a $1a"), "2026a 2026a");
    assert_eq!(dates("$10 $4 $"), "20260 $4 $");
    assert_eq!(dates("[$&] $$1"), "[2026-12-24] $1");
    assert_eq!(dates(r"a\nb\tc\\n\d"), "a\nb\tc\\n\\d");
    assert_eq!(replaced("a\r\nb", "b", REGEX, r"c\nd"), "a\r\nc\r\nd");
    assert_eq!(replaced("a b a", "a", CASE, r"$&\n"), "$&\\n b $&\\n");
    assert_eq!(replaced("foo food", r"\bfoo\b", REGEX, "x"), "x food");
}

#[gpui::test]
fn matches_move_with_the_text(cx: &mut TestAppContext) {
    let mut test = EditorTest::new("one two one|", cx);
    let old = test.read(|editor| editor.snapshot().clone());
    let ranges = |test: &EditorTest| test.read(|editor| editor.matches().to_vec());
    test.edit(|editor, _, cx| editor.set_matches(&old, vec![0..3, 8..11], cx));
    test.edit(|editor, _, cx| {
        editor.set_selections(Selection::caret(0), cx);
        editor.insert("ab", editor::EditKind::Other, cx);
    });
    assert_eq!(ranges(&test), [2..5, 10..13]);
    test.edit(|editor, _, cx| {
        editor.set_selections(Selection::caret(4), cx);
        editor.insert("x", editor::EditKind::Other, cx);
    });
    assert_eq!(ranges(&test), [11..14]);
    test.edit(|editor, _, cx| editor.set_matches(&old, vec![0..3, 8..11], cx));
    assert_eq!(ranges(&test), [11..14]);
}
