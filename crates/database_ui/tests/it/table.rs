use gpui::TestAppContext;
use pretty_assertions::assert_eq;

use crate::common::{books, keys};

#[gpui::test]
fn a_value_changes_in_its_cell(cx: &mut TestAppContext) {
    let window = books("", cx);
    let before = window.on_disk("Books/Dune.md").unwrap();
    assert!(before.contains("read: false"));

    // From the name over the status to the checkbox.
    keys("right right space", &window, cx);
    let after = window.on_disk("Books/Dune.md").unwrap();
    assert_eq!(after, before.replace("read: false", "read: true"));
}
