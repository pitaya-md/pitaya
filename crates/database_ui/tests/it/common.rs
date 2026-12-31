use database_ui::{DatabasePage, Ready};
use gpui::{App, AppContext, Entity, TestAppContext};
use test_window::TestWindow;
use workspace::Commands;

pub const SCHEMA: &str = r#"{
	"version": 1,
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
			"key": "read",
			"name": "Read",
			"type": "checkbox",
			"createdAt": "2026-10-11T12:00:00.000Z"
		},
		{
			"id": "55555555-5555-4555-8555-555555555555",
			"key": "due",
			"name": "Due",
			"type": "date",
			"createdAt": "2026-10-11T12:00:00.000Z"
		}
	]
}"#;
pub const OPEN: &str = "22222222-2222-4222-8222-222222222222";
pub const DONE: &str = "33333333-3333-4333-8333-333333333333";
pub const SCHEMA_FILE: &str = ".pitaya/schema/properties.json";
pub const SETTINGS: &str = "Books/Books.md";

pub fn init(cx: &mut App) {
    live_index::init(cx);
    link_rename::init(cx).unwrap();
    properties_panel::init(cx).unwrap();
    database_ui::init(cx).unwrap();
}

/// Three books, one of them read, and the settings in the folder note.
pub fn books(settings: &str, cx: &mut TestAppContext) -> TestWindow {
    let settings = format!("---\ndatabase:\n  version: 1\n{settings}---\nabout books\n");
    let dune = format!("---\nstatus: {OPEN}\nread: false\n---\nsand");
    let emma = format!("---\nstatus: {DONE}\nread: true\n---\n");
    let window = TestWindow::new(
        &[
            (SCHEMA_FILE, SCHEMA),
            (SETTINGS, &settings),
            ("Books/Dune.md", &dune),
            ("Books/Emma.md", &emma),
            ("Books/Ivanhoe.md", "no properties"),
            ("Books/Old/Iliad.md", "a note of another folder"),
        ],
        init,
        cx,
    );
    window.open_note(SETTINGS, cx);
    draw(&window, cx);
    window
}

pub fn page(window: &TestWindow, cx: &TestAppContext) -> Option<Entity<DatabasePage>> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        workspace.pane().read(cx).active_item()?.downcast()
    })
}

pub fn ready<R>(
    window: &TestWindow,
    cx: &TestAppContext,
    read: impl FnOnce(&Ready) -> R,
) -> Option<R> {
    let page = page(window, cx)?;
    page.read_with(cx, |page, cx| page.ready(cx).map(read))
}

/// The names in the order of the view.
pub fn names(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    let names = ready(window, cx, |ready| {
        let rows = ready
            .evaluation
            .groups()
            .iter()
            .flat_map(|group| &group.rows);
        let rows = rows.filter_map(|id| ready.database.row(*id));
        rows.map(|row| row.title.clone()).collect()
    });
    names.unwrap_or_default()
}

/// Lets what the last change led to come to the window, with the focus.
pub fn draw(window: &TestWindow, cx: &mut TestAppContext) {
    for _ in 0..3 {
        window.shows("database", cx);
        cx.run_until_parked();
    }
}

pub fn keys(keys: &'static str, window: &TestWindow, cx: &mut TestAppContext) {
    window.keys(keys, cx);
    draw(window, cx);
}

pub fn run(id: &str, window: &TestWindow, cx: &mut TestAppContext) {
    let action = cx.update(|cx| Commands::get(id, cx).unwrap().action().boxed_clone());
    cx.update_window(window.shell.into(), |_, window, cx| {
        window.dispatch_action(action, cx);
    })
    .unwrap();
    draw(window, cx);
}
