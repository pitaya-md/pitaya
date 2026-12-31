#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use gpui::{App, AppContext, TestAppContext};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use workspace::Commands;

const SCHEMA: &str = r#"{
	"version": 1,
	"future": true,
	"properties": [
		{
			"id": "11111111-1111-4111-8111-111111111111",
			"key": "status",
			"name": "Status",
			"type": "select",
			"createdAt": "2026-10-11T12:00:00.000Z",
			"options": [
				{ "id": "22222222-2222-4222-8222-222222222222", "label": "Open", "color": "blue" },
				{ "id": "33333333-3333-4333-8333-333333333333", "label": "Done", "color": "green" }
			],
			"optionSort": "manual"
		},
		{
			"id": "44444444-4444-4444-8444-444444444444",
			"key": "rating",
			"name": "Rating",
			"type": "number",
			"createdAt": "2026-10-11T12:00:00.000Z"
		}
	]
}"#;
const OPEN: &str = "22222222-2222-4222-8222-222222222222";
const DONE: &str = "33333333-3333-4333-8333-333333333333";
const SCHEMA_FILE: &str = ".pitaya/schema/properties.json";
const NOTES: &[(&str, &str)] = &[
    (SCHEMA_FILE, SCHEMA),
    ("Plain.md", "only text"),
    ("Broken.md", "---\na: [\n---\ntext"),
    (
        "Book.md",
        "---\nread: false # not yet\nrating: 3\n---\ntext",
    ),
];

fn init(cx: &mut App) {
    properties_panel::init(cx).unwrap();
}

fn run(id: &str, window: &TestWindow, cx: &mut TestAppContext) {
    let action = cx.update(|cx| Commands::get(id, cx).unwrap().action().boxed_clone());
    cx.update_window(window.shell.into(), |_, window, cx| {
        window.dispatch_action(action, cx);
    })
    .unwrap();
    for _ in 0..3 {
        window.shows("note-properties", cx);
        cx.run_until_parked();
    }
}

#[gpui::test]
fn values_change_with_the_keyboard(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("Book.md", cx);

    // The name and the value of the rating, then those of the checkbox.
    run("properties.edit", &window, cx);
    window.keys("tab enter", cx);
    window.typed("4.5", cx);
    window.keys("enter", cx);
    let rated = "---\nread: false # not yet\nrating: 4.5\n---\ntext";
    assert_eq!(window.on_disk("Book.md").unwrap(), rated);

    window.keys("tab tab space", cx);
    let read = "---\nread: true # not yet\nrating: 4.5\n---\ntext";
    assert_eq!(window.on_disk("Book.md").unwrap(), read);

    window.keys("secondary-z", cx);
    assert_eq!(window.text(cx), rated);
    window.keys("escape", cx);
    window.typed("The ", cx);
    assert!(window.text(cx).ends_with("The text"));
}

#[gpui::test]
fn the_text_before_a_changed_value_stays_in_the_history(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("Book.md", cx);
    window.typed("One ", cx);
    window.save(cx);
    window.typed("two ", cx);
    let typed = window.text(cx);

    run("properties.edit", &window, cx);
    window.keys("tab enter", cx);
    window.typed("4.5", cx);
    window.keys("enter", cx);
    assert_ne!(window.on_disk("Book.md").unwrap(), typed);

    let vault = window
        .vault(cx)
        .read_with(cx, |vault, _| vault.vault().clone());
    let note = vault_path("Book.md");
    let latest = vault.versions(&note).unwrap().remove(0);
    assert_eq!(vault.read_version(&note, &latest.id).unwrap(), typed);
}

#[gpui::test]
fn a_typed_value_is_kept_when_the_app_quits(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    window.open_note("Book.md", cx);
    run("properties.edit", &window, cx);
    window.keys("tab enter", cx);
    window.typed("many", cx);
    cx.update(workspace::quit).detach();
    cx.run_until_parked();
    cx.simulate_prompt_answer("Keep Open");
    cx.run_until_parked();

    window.keys("backspace backspace backspace backspace", cx);
    window.typed("4.5", cx);
    cx.update(workspace::quit).detach();
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    let rated = "---\nread: false # not yet\nrating: 4.5\n---\ntext";
    assert_eq!(window.on_disk("Book.md").unwrap(), rated);
}

#[gpui::test]
fn a_typed_value_is_kept_when_its_tab_closes(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("Book.md", cx);
    run("properties.edit", &window, cx);
    window.keys("tab enter", cx);
    window.typed("4.5", cx);
    window.keys("secondary-w", cx);
    cx.run_until_parked();
    let rated = "---\nread: false # not yet\nrating: 4.5\n---\ntext";
    assert_eq!(window.on_disk("Book.md").unwrap(), rated);
}

#[gpui::test]
fn a_text_that_is_no_number_stays_in_the_field(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("Book.md", cx);
    run("properties.edit", &window, cx);
    window.keys("tab enter", cx);
    window.typed("many", cx);
    window.keys("enter", cx);
    assert!(window.text(cx).contains("rating: 3"));
    window.keys("secondary-a", cx);
    window.typed("5", cx);
    window.keys("enter", cx);
    assert!(window.text(cx).contains("rating: 5"));
}

#[gpui::test]
fn a_note_gets_its_first_property(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("Plain.md", cx);

    run("properties.add", &window, cx);
    window.typed("status", cx);
    window.keys("enter", cx);
    assert!(window.shows("note-properties", cx));
    assert_eq!(window.text(cx), "only text");

    cx.run_until_parked();
    window.shows("note-properties", cx);
    window.keys("enter down enter", cx);
    let done = format!("---\nstatus: {DONE}\n---\nonly text");
    assert_eq!(window.on_disk("Plain.md").unwrap(), done);

    window.keys("enter", cx);
    window.typed("Later", cx);
    window.keys("enter", cx);
    let schema = window.on_disk(SCHEMA_FILE).unwrap();
    assert!(schema.contains("\"Later\"") && schema.contains("\"future\": true"));
    let text = window.on_disk("Plain.md").unwrap();
    assert!(text.starts_with("---\nstatus: ") && !text.contains(DONE) && !text.contains(OPEN));
}

#[gpui::test]
fn the_app_keeps_when_a_note_was_made_and_edited(cx: &mut TestAppContext) {
    let schema = SCHEMA
        .replace("\"status\"", "\"created\"")
        .replace("\"select\"", "\"created_time\"")
        .replace("\"rating\"", "\"edited\"")
        .replace("\"number\"", "\"last_edited_time\"");
    let old = "---\ncreated: old\nedited: old\n---\ntext";
    let notes: &[(&str, &str)] = &[(SCHEMA_FILE, &schema), ("Book.md", old)];
    let window = TestWindow::new(notes, init, cx);
    let created = |note: &str| {
        let note = window.on_disk(note).unwrap();
        let (time, rest) = note
            .strip_prefix("---\ncreated: ")
            .unwrap()
            .split_once('\n')
            .unwrap();
        assert!(time.starts_with("20"), "{note}");
        rest.to_owned()
    };

    window.open_note("Book.md", cx);
    run("file.duplicate", &window, cx);
    assert_eq!(created("Book (copy).md"), "edited: old\n---\ntext");
    window.typed("My ", cx);
    cx.executor().advance_clock(workspace::SAVE_DELAY);
    cx.run_until_parked();
    let edited = window.on_disk("Book.md").unwrap();
    assert!(
        edited.starts_with("---\ncreated: old\nedited: 20"),
        "{edited}"
    );
    assert!(edited.ends_with("---\nMy text"), "{edited}");

    run("file.new", &window, cx);
    assert_eq!(created("Untitled.md"), "---\n");
    window.keys("enter", cx);
    window.typed("Hello", cx);
    cx.executor().advance_clock(workspace::SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(created("Untitled.md"), "---\nHello");
}

#[gpui::test]
fn the_values_of_a_list_come_and_go(cx: &mut TestAppContext) {
    let note =
        "---\ncategories: # mine\n  - \"[[Frontend]]\"\n  - 7 # days\nread: false\n---\ntext";
    let window = TestWindow::new(&[("Course.md", note)], init, cx);
    window.open_note("Course.md", cx);

    run("properties.edit", &window, cx);
    // From the link past the buttons that take out each value, to the one that adds.
    window.keys("tab tab tab enter", cx);
    window.typed("Front", cx);
    window.keys("enter escape", cx);
    let added = note.replace("days\n", "days\n  - Front\n");
    assert_eq!(window.on_disk("Course.md").unwrap(), added);

    window.keys("shift-tab shift-tab shift-tab enter", cx);
    let left = added.replace("  - \"[[Frontend]]\"\n", "");
    assert_eq!(window.on_disk("Course.md").unwrap(), left);
}

#[gpui::test]
fn a_property_that_only_notes_have_gets_another_name(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    window.open_note("Book.md", cx);
    let before = window.on_disk("Book.md").unwrap();

    run("properties.edit", &window, cx);
    window.keys("tab tab enter", cx);
    window.typed("Finished", cx);
    window.keys("enter escape", cx);
    let schema = window.on_disk(SCHEMA_FILE).unwrap();
    assert!(schema.contains("\"read\"") && schema.contains("\"Finished\""));
    assert_eq!(schema.matches("\"key\"").count(), 3);
    assert_eq!(window.on_disk("Book.md").unwrap(), before);
}
