use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use workspace::actions::CloseTab;

use crate::common::{DONE, books, keys, page, run};

#[gpui::test]
fn closing_the_tab_saves_the_note_in_the_peek(cx: &mut TestAppContext) {
    let window = books("", cx);
    keys("down down enter enter", &window, cx);
    window.typed("still ", cx);
    window.act(CloseTab, cx);
    cx.run_until_parked();
    assert!(page(&window, cx).is_none());
    let ivanhoe = window.on_disk("Books/Ivanhoe.md");
    assert_eq!(ivanhoe.unwrap(), "still no properties");
}

#[gpui::test]
fn the_note_in_the_peek_gets_values_for_the_properties_of_its_database(cx: &mut TestAppContext) {
    let window = books("", cx);
    // Ivanhoe has no properties, and Dune and Emma have a status.
    keys("down down enter", &window, cx);
    run("properties.edit", &window, cx);
    assert!(window.shows("note-properties", cx));
    keys("tab enter down enter", &window, cx);
    let ivanhoe = window.on_disk("Books/Ivanhoe.md").unwrap();
    assert_eq!(ivanhoe, format!("---\nstatus: {DONE}\n---\nno properties"));
}

#[gpui::test]
fn a_property_is_added_to_the_note_in_the_peek(cx: &mut TestAppContext) {
    let window = books("", cx);
    keys("down down enter", &window, cx);
    run("properties.add", &window, cx);
    window.typed("due", cx);
    keys("enter", &window, cx);
    keys("enter enter", &window, cx);
    let ivanhoe = window.on_disk("Books/Ivanhoe.md").unwrap();
    assert!(ivanhoe.starts_with("---\ndue: "), "{ivanhoe}");
}
