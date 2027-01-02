//! The tasks of a vault, which stay lines in the notes: what is due and what comes, what a typed
//! text says, changes of their lines, and the messages that remind of them. It draws nothing, so
//! the desktop and the phone share it.

mod change;
mod dated_tasks;
mod days;
mod form;
mod quick_add_text;
mod remind_plan;
mod task_lists;

pub use change::{ChangeError, TaskChange, TaskEdit, change_closed_task, with_task, write_file};
pub use dated_tasks::DatedTasks;
pub use days::{
    RemindMe, ScheduleChange, ScheduleField, describe_reminder, describe_repeat, relative_day,
};
pub use form::TaskForm;
pub use quick_add_text::QuickAddText;
pub use remind_plan::{About, Message, Plan, REMINDER_ACTIONS, TaskMark, date_of, reminder_answer};
pub use task_lists::{TaskItem, TaskKey, TaskLists, tasks_in};

language::translations!();
