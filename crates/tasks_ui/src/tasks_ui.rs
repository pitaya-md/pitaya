//! The tasks of the vault. They stay lines in the notes: a page shows what is due and what comes, a
//! dialog adds or changes a task, and reminders come as notifications of the system.

mod due_badge;
mod edit;
mod reminders;
mod status;
mod task_dialog;
mod task_row;
mod tasks_page;
mod time_editor;
mod todays_tasks;

use gpui::App;
use language::tr;
use native_ui::Notifications;
use settings::Field;
use settings_ui::provide_fields;
use ui::IconName;
use workspace::{
    Command, Commands, IdTaken, ItemKinds, MenuName, SidebarLink, SidebarLinks, StatusItemKinds,
};

pub use reminders::Reminders;
pub use task_row::TaskRow;
pub use tasks_page::{TasksPage, TasksTab, open_tasks};
pub use todays_tasks::TodaysTasks;

language::translations!();

/// The settings that the tasks act on, besides the sound, which not every system lets the app choose.
const FIELDS: [Field; 5] = [
    Field::TaskReminders,
    Field::DefaultReminder,
    Field::UntimedReminder,
    Field::DailyDigest,
    Field::QuietHours,
];

/// Adds the page, its button in the sidebar and the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    reminders::init(cx);
    provide_fields(FIELDS, cx);
    if Notifications::HAVE_SOUND {
        provide_fields([Field::NotificationSound], cx);
    }
    date_picker::init(cx);
    ItemKinds::add(TasksPage::kind(), cx)?;
    StatusItemKinds::add(status::DueToday::kind(), cx)?;
    let (icon, kind) = (TasksPage::ICON, TasksPage::ID);
    let link = SidebarLink::new("tasks", tr!("Tasks"), icon, kind, "view.tasks");
    let link = link.badge(due_badge::due_badge);
    SidebarLinks::add(link, cx)?;
    let show = Command::in_workspace("view.tasks", tr!("Show Tasks"), |workspace, window, cx| {
        open_tasks(None, workspace, window, cx);
    });
    Commands::register(tr!("View"), [show.menu(MenuName::View, 1)], cx)?;
    let commands = [
        Command::in_workspace("tasks.add", tr!("Add Task"), task_dialog::add_task)
            .keys("cmd-shift-a")
            .menu(MenuName::File, 4)
            .icon(IconName::ListChecklist),
        Command::in_workspace(
            "tasks.open-today",
            tr!("Open Today"),
            |workspace, window, cx| {
                open_tasks(Some(TasksTab::Today), workspace, window, cx);
            },
        )
        .keys("cmd-shift-j")
        .menu(MenuName::View, 1)
        .icon(IconName::Calendar),
    ];
    Commands::register(tr!("Tasks"), commands, cx)
}
