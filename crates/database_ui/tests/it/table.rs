use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use properties::ResolvedProperty;
use property_ui::ValueEdit;
use vault::VaultPath;

use crate::common::{books, draw, keys, page, ready};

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

#[gpui::test]
fn a_list_stays_a_list_when_a_value_joins_it(cx: &mut TestAppContext) {
    let window = books("", cx);
    let note = "---\nProject:\n  - \"[[Emma]]\"\n---\n";
    window.write_outside("Books/Dune.md", note, cx);
    draw(&window, cx);
    let property = ready(&window, cx, |ready| {
        ready.database.property("Project").cloned()
    });
    let property = property.flatten().unwrap();
    assert!(matches!(property, ResolvedProperty::List { .. }));

    let rows = page(&window, cx).unwrap();
    let rows = rows.read_with(cx, |page, _| page.database().clone());
    let row = VaultPath::parse("Books/Dune.md").unwrap();
    let edit = ValueEdit::Choose("[[Ivanhoe]]".to_owned());
    let changed = rows.update(cx, |rows, cx| rows.change_value(row, property, edit, cx));
    changed.detach();
    cx.run_until_parked();
    assert_eq!(
        window.on_disk("Books/Dune.md").unwrap(),
        "---\nProject:\n  - \"[[Emma]]\"\n  - \"[[Ivanhoe]]\"\n---\n"
    );
}
