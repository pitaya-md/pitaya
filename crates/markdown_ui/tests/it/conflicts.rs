use crate::window::PreviewTest;
use gpui::TestAppContext;
use pretty_assertions::assert_eq;

fn keep_each(before: &str, after: &str, cx: &mut TestAppContext) {
    let conflict = "<<<<<<< LOCAL\na: 1\n=======\na: 2\n>>>>>>> REMOTE\n";
    let mut test = PreviewTest::new(&format!("{before}{conflict}{after}‸"), cx);
    let whole = test.text();
    for (button, kept) in [
        ("keep-this Local", "a: 1\n"),
        ("keep-this Remote", "a: 2\n"),
        ("keep-both Local", "a: 1\na: 2\n"),
    ] {
        let place = test.cx.debug_bounds(button).unwrap().center();
        test.click(place);
        assert_eq!(test.text(), format!("{before}{kept}{after}"), "{button}");
        test.edit(|editor, cx| editor.undo(cx));
        assert_eq!(test.text(), whole);
    }
}

#[gpui::test]
fn a_person_keeps_one_version_or_both(cx: &mut TestAppContext) {
    keep_each("one\n", "end", cx);
}

#[gpui::test]
fn a_person_keeps_one_version_of_the_properties(cx: &mut TestAppContext) {
    keep_each("---\n", "---\nend", cx);
}

/// Sync writes the marker lines with `\n`, also between lines that end with `\r\n`.
#[gpui::test]
fn a_person_keeps_one_version_of_windows_lines(cx: &mut TestAppContext) {
    let text = "one\r\n<<<<<<< LOCAL\na\r\n=======\nb\r\n>>>>>>> REMOTE\nend\r\n";
    for (text, kept) in [
        (text.to_owned(), "one\r\nb\r\nend\r\n"),
        (
            text.replace("\r\n", "\n").replace('\n', "\r\n"),
            "one\r\nb\r\nend\r\n",
        ),
    ] {
        let mut test = PreviewTest::new(&format!("{text}‸"), cx);
        assert!(!test.shown().contains("==="), "{}", test.shown());
        let place = test.cx.debug_bounds("keep-this Remote").unwrap().center();
        test.click(place);
        assert_eq!(test.text(), kept);
    }
}
