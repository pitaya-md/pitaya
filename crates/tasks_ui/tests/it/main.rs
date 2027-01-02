#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::time::Duration;

use gpui::{App, Entity, SystemNotificationResponse, TestAppContext};
use jiff::{ToSpan, Zoned};
use pretty_assertions::assert_eq;
use tasks_ui::{Reminders, TaskRow, TasksPage, TasksTab, open_tasks};
use test_window::TestWindow;
use workspace::AppStore;

const INBOX: &str = ".pitaya/inbox.md";

fn init(cx: &mut App) {
    live_index::init(cx);
    tasks_ui::init(cx).unwrap();
}

/// The date so many days from today.
fn day(days: i64) -> String {
    let day = Zoned::now().date().checked_add(days.days()).unwrap();
    day.to_string()
}

fn vault(cx: &mut TestAppContext) -> TestWindow {
    let plan = format!(
        "# Plan\n\n- [ ] Late 📅 {}\n- [ ] Now 📅 {} 10:00\n- [ ] Soon 📅 {}\n- [ ] Some day\n",
        day(-2),
        day(0),
        day(3),
    );
    let water = format!("- [ ] Water 📅 {} 🔁 every day\n", day(0));
    let files = [("Plan.md", plan.as_str()), ("Home.md", water.as_str())];
    let window = TestWindow::new(&files, init, cx);
    show(TasksTab::Today, &window, cx);
    window
}

fn show(tab: TasksTab, window: &TestWindow, cx: &mut TestAppContext) {
    window.update(cx, |workspace, window, cx| {
        open_tasks(Some(tab), workspace, window, cx);
    });
}

fn describe(rows: Vec<TaskRow>) -> Vec<String> {
    let rows = rows.into_iter().map(|row| match row {
        TaskRow::Title { title, count } => format!("# {title} {count}"),
        TaskRow::Task { task, .. } => {
            let mark = if task.is_done { "x " } else { "" };
            format!("{mark}{} ({})", task.title(), task.source_name())
        }
    });
    rows.collect()
}

fn tasks_page(window: &TestWindow, cx: &TestAppContext) -> Entity<TasksPage> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let item = workspace.pane().read(cx).active_item().unwrap();
        item.downcast::<TasksPage>().unwrap()
    })
}

fn page(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    let page = tasks_page(window, cx);
    page.read_with(cx, |page, cx| describe(page.rows(cx)))
}

const DUE: [&str; 5] = [
    "# Overdue 1",
    "Late (Plan)",
    "# Today 2",
    "Now (Plan)",
    "Water (Home)",
];

#[gpui::test]
fn a_task_is_completed_in_its_note_and_opened_again(cx: &mut TestAppContext) {
    let window = vault(cx);
    window.keys("down space", cx);
    let line = format!("- [x] Late 📅 {} ✅ {}", day(-2), day(0));
    assert!(window.on_disk("Plan.md").unwrap().contains(&line));
    let done = [
        "# Today 2",
        "Now (Plan)",
        "Water (Home)",
        "# Completed 1",
        "x Late (Plan)",
    ];
    assert_eq!(page(&window, cx), done);

    window.keys("end space", cx);
    let line = format!("- [ ] Late 📅 {}\n", day(-2));
    assert!(window.on_disk("Plan.md").unwrap().contains(&line));
    assert_eq!(page(&window, cx), DUE);
}

#[gpui::test]
fn a_task_that_repeats_goes_to_its_next_day_once(cx: &mut TestAppContext) {
    let window = vault(cx);
    window.keys("down down down", cx);
    cx.simulate_keystrokes(window.shell.into(), "space space");
    cx.run_until_parked();
    let expected = format!("- [ ] Water 📅 {} 🔁 every day\n", day(1));
    assert_eq!(window.on_disk("Home.md").unwrap(), expected);
}

#[gpui::test]
fn a_task_in_an_open_note_keeps_its_unsaved_text(cx: &mut TestAppContext) {
    let window = vault(cx);
    window.open_note("Plan.md", cx);
    window.typed("New line\n", cx);
    show(TasksTab::Today, &window, cx);
    window.keys("home space", cx);
    window.open_note("Plan.md", cx);
    let text = window.text(cx);
    assert!(text.starts_with("New line\n# Plan\n\n- [x] Late"), "{text}");
    assert_eq!(window.on_disk("Plan.md").unwrap(), text);
}

#[gpui::test]
fn a_new_task_goes_to_the_inbox(cx: &mut TestAppContext) {
    let window = vault(cx);
    window.open_note("Plan.md", cx);
    window.keys("secondary-shift-a", cx);
    window.typed("Call Ana tomorrow at 9am", cx);
    window.keys("enter", cx);
    let first = format!("- [ ] Call Ana 📅 {} 09:00 ⏰ 09:00\n", day(1));
    assert_eq!(window.on_disk(INBOX).unwrap(), first);
    window.keys("secondary-shift-a", cx);
    window.typed("Read", cx);
    window.keys("enter", cx);
    assert_eq!(
        window.on_disk(INBOX).unwrap(),
        format!("{first}- [ ] Read\n")
    );
    show(TasksTab::Inbox, &window, cx);
    assert_eq!(
        page(&window, cx),
        ["# No date 2", "Read (Inbox)", "Some day (Plan)"]
    );
    window.keys("home space", cx);
    let done = format!("{first}- [x] Read ✅ {}\n", day(0));
    assert_eq!(window.on_disk(INBOX).unwrap(), done);
}

#[gpui::test]
fn a_task_gets_another_name_in_its_note(cx: &mut TestAppContext) {
    let window = vault(cx);
    window.keys("end enter", cx);
    window.typed("Feed tomorrow", cx);
    window.keys("escape enter secondary-a", cx);
    let before = format!("- [ ] Water 📅 {} 🔁 every day\n", day(0));
    assert_eq!(window.on_disk("Home.md").unwrap(), before);
    window.typed("Feed tomorrow", cx);
    window.keys("enter", cx);
    let after = format!("- [ ] Feed tomorrow 📅 {} 🔁 every day\n", day(0));
    assert_eq!(window.on_disk("Home.md").unwrap(), after);
}

#[gpui::test]
fn a_reminder_is_shown_once_and_its_buttons_change_the_task(cx: &mut TestAppContext) {
    let note = format!(
        "- [ ] Call Ana 📅 {tomorrow} 10:15 ⏰ 10:00\n- [ ] Other 📅 {tomorrow}\n",
        tomorrow = day(1),
    );
    cx.update(|cx| cx.set_app_identity("test", "Test"));
    let window = TestWindow::new(&[("Plan.md", &note)], init, cx);
    let at = |hour, minute| {
        let tomorrow = Zoned::now().tomorrow().unwrap().date();
        let time = tomorrow.at(hour, minute, 20, 0);
        time.to_zoned(Zoned::now().time_zone().clone()).unwrap()
    };
    let check = |hour, minute, cx: &mut TestAppContext| {
        cx.update(|cx| Reminders::check(&at(hour, minute), cx));
        let shown = cx.shown_system_notifications().into_iter();
        let shown = shown.map(|shown| format!("{}: {}", shown.title, shown.body));
        shown.collect::<Vec<_>>()
    };
    let digest = "Today in Pitaya: 2 tasks today. First up: Call Ana at 10:15.";
    assert_eq!(check(8, 0, cx), Vec::<String>::new());
    assert_eq!(check(9, 59, cx), [digest]);
    let both = [digest, "Call Ana: Due 10:15 · Plan"];
    assert_eq!(check(10, 0, cx), both);
    assert_eq!(check(10, 1, cx), both);

    let tag = cx.shown_system_notifications().pop().unwrap().tag;
    let press = |action: &'static str, cx: &mut TestAppContext| {
        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: tag.clone(),
            action_id: Some(action.into()),
        });
        cx.run_until_parked();
    };
    press("snooze-tomorrow", cx);
    let snoozed = window.on_disk("Plan.md").unwrap();
    assert!(!snoozed.contains("⏰ 10:00"), "{snoozed}");
    assert!(snoozed.contains("09:00"), "{snoozed}");
    assert_eq!(
        cx.dismissed_system_notifications(),
        std::slice::from_ref(&tag)
    );

    press("done", cx);
    assert_eq!(window.on_disk("Plan.md").unwrap(), snoozed);
}

/// Opens a vault in an app that knows what the one before knew.
fn after_restart(before: &TestWindow, now: &Zoned, cx: &mut TestAppContext) -> TestWindow {
    let state = std::fs::read_to_string(before.data.path().join("state.json")).unwrap();
    // A field that the app had before.
    let state = state.replace(r#""reminders": {"#, r#""remindedUntil": 1, "reminders": {"#);
    assert!(state.contains("remindedUntil"));
    let known = tempfile::tempdir().unwrap();
    let file = known.path().join("state.json");
    std::fs::write(&file, state).unwrap();
    let start = |cx: &mut App| {
        cx.set_app_identity("test", "Test");
        cx.set_global(AppStore::load(file));
        init(cx);
        Reminders::check(now, cx);
        // The state is written there from now on.
        cx.set_global(Known(known));
    };
    TestWindow::new(&[("Other.md", "Other")], start, cx)
}

struct Known(#[allow(dead_code, reason = "it only has to stay")] tempfile::TempDir);

impl gpui::Global for Known {}

fn shown(cx: &TestAppContext) -> Vec<String> {
    let shown = cx.shown_system_notifications().into_iter();
    shown.map(|shown| shown.title.to_string()).collect()
}

fn tomorrow_at(hour: i8, minute: i8) -> Zoned {
    let tomorrow = Zoned::now().tomorrow().unwrap().date();
    let time = tomorrow.at(hour, minute, 20, 0);
    time.to_zoned(Zoned::now().time_zone().clone()).unwrap()
}

#[gpui::test]
fn a_vault_that_is_not_open_reminds_and_changes_without_a_window(
    before: &mut TestAppContext,
    cx: &mut TestAppContext,
) {
    let task = |time: &str| format!("- [ ] Call Ana 📅 {} 10:15 ⏰ {time}\n", day(1));
    let closed = TestWindow::new(&[("Plan.md", &task("10:00"))], init, before);
    let open = after_restart(&closed, &Zoned::now(), cx);
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    let check = |hour, minute, cx: &mut TestAppContext| {
        cx.update(|cx| Reminders::check(&tomorrow_at(hour, minute), cx));
        cx.run_until_parked();
    };
    check(9, 59, cx);
    assert_eq!(shown(cx), ["Today in Pitaya"]);
    check(10, 0, cx);
    assert_eq!(shown(cx), ["Today in Pitaya", "Call Ana"]);

    let root = closed.folder.path().canonicalize().unwrap();
    let tag = cx.shown_system_notifications().pop().unwrap().tag;
    let press = |action: &'static str, cx: &mut TestAppContext| {
        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: tag.clone(),
            action_id: Some(action.into()),
        });
        cx.run_until_parked();
    };
    cx.update(|cx| AppStore::set_full_access(&root, true, cx));
    press("snooze-tomorrow", cx);
    assert_eq!(closed.on_disk("Plan.md").unwrap(), task("09:00"));
    press("done", cx);
    assert_eq!(closed.on_disk("Plan.md").unwrap(), task("09:00"));
    std::fs::remove_file(root.join("Plan.md")).unwrap();
    press("done", cx);
    assert_eq!(closed.on_disk("Plan.md"), None);
    assert_eq!(cx.windows().len(), 1);

    // The user takes the vault off the list.
    let forgotten = open.data.path().join("empty.json");
    cx.update(|cx| cx.set_global(AppStore::load(forgotten)));
    let count = shown(cx).len();
    check(9, 0, cx);
    assert_eq!(shown(cx).len(), count);
    // Whoever may have limits there answers in the vault itself.
    press("done", cx);
    assert_eq!(cx.windows().len(), 2);
}
