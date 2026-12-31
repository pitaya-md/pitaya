#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use gpui::{App, Entity, Focusable, TestAppContext};
use jiff::Zoned;
use pretty_assertions::assert_eq;
use templates::{Library, NewTemplate, Template};
use templates_ui::{TemplateForm, TemplateRow, TemplatesPage};
use test_window::TestWindow;
use workspace::Commands;

fn init(cx: &mut App) {
    live_index::init(cx);
    templates_ui::init(cx).unwrap();
}

fn library(window: &TestWindow, cx: &TestAppContext) -> Library {
    let vault = window.vault(cx);
    Library::new(vault.read_with(cx, |vault, _| vault.vault().clone()))
}

fn add(library: &Library, name: &str, body: &str, ask_name: bool) -> Template {
    let new = NewTemplate {
        name: name.to_owned(),
        body: body.to_owned(),
        target_folder_pattern: "Meetings".to_owned(),
        file_name_pattern: Some("{{ note.title }}".to_owned()),
        ask_name: Some(ask_name),
        ..NewTemplate::default()
    };
    library.create(new, &Zoned::now()).unwrap()
}

fn run(window: &TestWindow, id: &str, cx: &mut TestAppContext) {
    window.update(cx, |_, window, cx| {
        let action = Commands::get(id, cx).unwrap().action().boxed_clone();
        window.dispatch_action(action, cx);
    });
    cx.run_until_parked();
}

fn page(window: &TestWindow, cx: &TestAppContext) -> Entity<TemplatesPage> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let item = workspace.pane().read(cx).active_item().unwrap();
        item.downcast::<TemplatesPage>().unwrap()
    })
}

fn form(window: &TestWindow, cx: &TestAppContext) -> Entity<TemplateForm> {
    page(window, cx).read_with(cx, |page, _| page.form().unwrap().clone())
}

/// The names in the list, with a mark at the one that the form shows.
fn names(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    let rows = page(window, cx).read_with(cx, |page, cx| page.rows(cx));
    let names = rows.into_iter().filter_map(|row| match row {
        TemplateRow::Title(_) => None,
        TemplateRow::Template { name, is_shown, .. } => {
            Some(format!("{name}{}", if is_shown { "*" } else { "" }))
        }
    });
    names.collect()
}

fn today() -> String {
    Zoned::now().date().to_string()
}

#[gpui::test]
fn the_note_of_today_is_made_once_and_then_opened(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "A")], init, cx);
    let path = format!("Daily/{}.md", today());
    window.keys("secondary-d", cx);
    assert!(window.on_disk(&path).unwrap().contains(&today()));
    window.typed("Slept well", cx);
    window.save(cx);
    window.open_note("a.md", cx);
    window.keys("secondary-d", cx);
    assert!(window.text(cx).ends_with("Slept well"));
}

#[gpui::test]
fn a_template_goes_in_at_the_cursor_and_one_undo_takes_it_out(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Here.md", "one\n")], init, cx);
    let body = "---\nstatus: open\n---\n## {{ note.title }}\n";
    add(&library(&window, cx), "Part", body, true);
    window.open_note("Here.md", cx);
    window.keys("cmd-down", cx);
    run(&window, "templates.insert", cx);
    window.keys("enter", cx);
    let text = window.text(cx);
    assert!(text.starts_with("---\nstatus: open\n---\n"), "{text}");
    assert!(text.contains("one\n## Here"), "{text}");
    window.keys("secondary-z", cx);
    assert_eq!(window.text(cx), "one\n");
}

#[gpui::test]
fn a_template_with_properties_goes_in_at_the_start_of_a_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Here.md", "one\n")], init, cx);
    let body = "---\nstatus: open\n---\n## {{ note.title }}\n";
    add(&library(&window, cx), "Part", body, true);
    window.open_note("Here.md", cx);
    run(&window, "templates.insert", cx);
    window.keys("enter", cx);
    let whole = "---\nstatus: open\n---\n## Here\none\n";
    assert_eq!(window.text(cx), whole);
    window.keys("secondary-z", cx);
    assert_eq!(window.text(cx), "one\n");
}

#[gpui::test]
fn typing_in_a_template_saves_it(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "")], init, cx);
    let library = library(&window, cx);
    let first = add(&library, "First", "Start\n", true);
    run(&window, "templates.manage", cx);
    assert_eq!(names(&window, cx), ["First*"]);
    window.click("template-edit", cx);
    let form = form(&window, cx);
    window.save(cx);
    assert!(!form.read_with(cx, |form, _| form.is_unsaved()));
    assert_eq!(library.templates().unwrap(), std::slice::from_ref(&first));

    window.update(cx, |_, window, cx| window.focus(&form.focus_handle(cx), cx));
    window.typed("Words ", cx);
    assert!(form.read_with(cx, |form, _| form.is_unsaved()));
    window.save(cx);
    assert!(library.body(&first).unwrap().contains("Words "));
    assert!(!form.read_with(cx, |form, _| form.is_unsaved()));
    assert_eq!(form, self::form(&window, cx));
}

#[gpui::test]
fn a_value_of_a_template_is_saved_and_filled_in(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "")], init, cx);
    let library = library(&window, cx);
    add(&library, "First", "", false);
    run(&window, "templates.manage", cx);
    window.click("template-edit", cx);
    window.click("template-values", cx);
    window.keys("up enter", cx);
    window.typed("made", cx);
    window.keys("enter", cx);
    window.save(cx);

    let template = library.templates().unwrap().remove(0);
    let values = template.custom_placeholders.clone().unwrap();
    assert_eq!(values["made"], "now | date(\"dd/MM/yyyy\")");
    let request = templates::NoteRequest::default();
    let now = Zoned::now();
    let body = library.body(&template).unwrap();
    let preview = library.preview_body(&template, &body, &request, &now);
    let date = now.strftime("%d/%m/%Y").to_string();
    assert!(preview.unwrap().content.contains(&date));
}
