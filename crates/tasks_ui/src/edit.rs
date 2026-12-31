use std::sync::Arc;

use date_picker::today;
use gpui::{App, AppContext, AsyncApp, Entity, SharedString, WeakEntity};
use live_index::LiveIndex;
use markdown::{Date, Document, Patch, Reminder, TaskFields, patch_task, toggle_task};
use note_edit::{EditError, MOST_TRIES, edit_note};
use notes_index::{INBOX, Schedule};
use ui::{Toast, ToastKind};
use vault::{Error, Vault, VaultPath};
use workspace::{OpenVault, Workspace};

use crate::{
    days::{ScheduleChange, relative_day},
    task_lists::{TaskItem, tasks_in},
};

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("{0} does not have this task anymore")]
    Gone(VaultPath),
    #[error("{0} changed at the same time. Open it to choose which text to keep")]
    Unsaved(VaultPath),
    #[error("the vault is closed")]
    Closed,
    #[error(transparent)]
    Vault(#[from] Arc<Error>),
}

impl From<Error> for TaskError {
    fn from(error: Error) -> Self {
        Self::Vault(Arc::new(error))
    }
}

impl From<EditError<TaskError>> for TaskError {
    fn from(error: EditError<TaskError>) -> Self {
        match error {
            EditError::Vault(error) => Self::Vault(error),
            EditError::Unsaved(note) => Self::Unsaved(note),
            EditError::Refused(error) => error,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TaskChange {
    /// Completes the task on this day, or opens it again. A task that repeats goes to its next day.
    Toggle(Date),
    /// Gives it another name and other dates.
    Set {
        title: String,
        schedule: ScheduleChange,
    },
    /// Reminds at another time.
    Snooze(Reminder),
    /// Puts back the line from before a change, when nothing changed it since.
    Restore(Arc<str>),
}

/// What a [`TaskChange`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskEdit {
    /// The task with its new line.
    pub task: TaskItem,
    pub before: Arc<str>,
    pub next_due: Option<Date>,
}

impl TaskChange {
    /// `None` when the task is gone. The edit is empty when the task is already another one than the
    /// user saw, for example after a second click.
    fn plan(&self, text: &str, task: &TaskItem) -> Option<(Patch, Option<TaskEdit>)> {
        let document = Document::parse(text).ok()?;
        let tasks = document.tasks().map(|found| {
            let range = found.resolve(found.span);
            (range, found.line(), found.checked, found.fields.clone())
        });
        let tasks: Vec<_> = tasks.collect();
        let nearest = |is_same: &dyn Fn(&str, &TaskFields) -> bool| {
            let same = tasks
                .iter()
                .filter(|(range, _, _, fields)| is_same(&text[range.clone()], fields));
            same.min_by_key(|(_, line, ..)| line.abs_diff(task.line))
        };
        let same_line = nearest(&|line, _| *line == *task.source);
        let found = match self {
            Self::Restore(_) => same_line,
            _ => same_line.or_else(|| nearest(&|_, fields| *fields.title == *task.key.title)),
        };
        let (range, line, is_done, fields) = found?;
        let has_changed = *is_done != task.is_done || fields.due != task.schedule.due;
        if has_changed && matches!(self, Self::Toggle(_) | Self::Snooze(_)) {
            return Some((Patch::default(), None));
        }
        let (patch, next_due) = match self {
            Self::Toggle(today) => {
                let toggled = toggle_task(text, range.start, *today)?;
                (toggled.patch, toggled.next_due)
            }
            Self::Set { title, schedule } => {
                let schedule = schedule.apply(Schedule {
                    due: fields.due,
                    time: fields.time,
                    reminder: fields.reminder,
                    repeat: fields.repeat,
                    done: fields.done,
                });
                let fields = TaskFields {
                    title: title.clone(),
                    due: schedule.due,
                    time: schedule.time,
                    reminder: schedule.reminder,
                    repeat: schedule.repeat,
                    done: schedule.done,
                };
                (patch_task(text, range.start, *is_done, &fields)?, None)
            }
            Self::Snooze(reminder) => {
                let fields = TaskFields {
                    reminder: Some(*reminder),
                    ..fields.clone()
                };
                (patch_task(text, range.start, *is_done, &fields)?, None)
            }
            Self::Restore(line) => {
                let replacement = markdown::Replacement {
                    range: range.clone(),
                    text: line.to_string(),
                };
                (Patch::new([replacement])?, None)
            }
        };
        let after = patch.apply(text);
        let length = (after.len() + range.len()).checked_sub(text.len())?;
        let task = TaskItem {
            source: after.get(range.start..range.start + length)?.into(),
            line: *line,
            ..task.clone()
        };
        let before = text[range.clone()].into();
        let edit = TaskEdit {
            task,
            before,
            next_due,
        };
        Some((patch, Some(edit)))
    }
}

/// Changes a task in its note. An open note changes in its editor, where the user can undo it.
pub async fn change_task(
    vault: &Entity<OpenVault>,
    task: TaskItem,
    change: TaskChange,
    cx: &mut AsyncApp,
) -> Result<Option<TaskEdit>, TaskError> {
    if task.is_in_inbox() {
        return change_inbox(
            vault,
            move |text| {
                let planned = change.plan(text, &task);
                let gone = || TaskError::Gone(task.key.note.clone());
                let (patch, edit) = planned.ok_or_else(gone)?;
                Ok((patch.apply(text), edit))
            },
            cx,
        )
        .await;
    }
    let note = task.key.note.clone();
    let plan = move |text: &str| {
        let planned = change.plan(text, &task);
        planned.ok_or_else(|| TaskError::Gone(task.key.note.clone()))
    };
    Ok(edit_note(vault, &note, plan, cx).await?)
}

/// Changes the inbox, which no editor shows.
async fn change_inbox<R: Send + 'static>(
    vault: &Entity<OpenVault>,
    change: impl Fn(&str) -> Result<(String, R), TaskError> + Send + 'static,
    cx: &mut AsyncApp,
) -> Result<R, TaskError> {
    let files = vault.read_with(cx, |vault, _| vault.vault().clone());
    let changed = cx
        .background_spawn(async move {
            let inbox = VaultPath::parse(INBOX).map_err(|_| TaskError::Closed)?;
            write_file(&files, &inbox, change)
        })
        .await?;
    cx.update(|cx| {
        LiveIndex::of(vault, cx).update(cx, |index, _| index.inbox_changed());
    });
    Ok(changed)
}

/// Changes a task in a vault that is not open here. Returns what its note has then, or `None` when
/// the task is already another one than `find` looks for. Blocks.
pub fn change_closed_task(
    vault: &Vault,
    note: &VaultPath,
    find: impl Fn(&TaskItem) -> bool,
    change: &TaskChange,
) -> Result<Option<Vec<TaskItem>>, TaskError> {
    write_file(vault, note, |text| {
        let gone = || TaskError::Gone(note.clone());
        let task = tasks_in(note, text).into_iter().find(&find);
        let (patch, edit) = change
            .plan(text, &task.ok_or_else(gone)?)
            .ok_or_else(gone)?;
        let after = patch.apply(text);
        let tasks = edit.map(|_| tasks_in(note, &after));
        Ok((after, tasks))
    })
}

/// A file that is not there is empty, and comes to be with the first text.
fn write_file<R>(
    vault: &Vault,
    path: &VaultPath,
    change: impl Fn(&str) -> Result<(String, R), TaskError>,
) -> Result<R, TaskError> {
    let mut tries = 0;
    loop {
        let (written, result) = match vault.read(path) {
            Ok(note) => {
                let (text, result) = change(&note.text)?;
                (vault.edit(path, note.revision, &text), result)
            }
            Err(Error::NotFound(_)) => {
                let (text, result) = change("")?;
                (vault.create(path, text), result)
            }
            Err(error) => return Err(error.into()),
        };
        tries += 1;
        match written {
            Ok(_) => return Ok(result),
            Err(Error::Conflict { .. } | Error::AlreadyExists(_)) if tries < MOST_TRIES => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// Adds a task at the end of the inbox.
pub async fn add_task(
    vault: &Entity<OpenVault>,
    title: String,
    schedule: Schedule,
    cx: &mut AsyncApp,
) -> Result<(), TaskError> {
    let fields = TaskFields {
        title,
        due: schedule.due,
        time: schedule.time,
        reminder: schedule.reminder,
        repeat: schedule.repeat,
        done: schedule.done,
    };
    change_inbox(
        vault,
        move |text| {
            let mut text = text.to_owned();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            let start = text.len();
            text.push_str("- [ ] ");
            let line = patch_task(&text, start, false, &fields);
            let mut text = line.map_or_else(|| text.clone(), |line| line.apply(&text));
            text.push('\n');
            Ok((text, ()))
        },
        cx,
    )
    .await
}

/// Completes a task or opens it again, and offers to undo that.
pub fn toggle(
    task: &TaskItem,
    vault: &Entity<OpenVault>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut App,
) {
    if let Some(today) = today() {
        let change = TaskChange::Toggle(today);
        run(task.clone(), change, vault, workspace.clone(), cx);
    }
}

/// Changes a task and tells the user when that fails.
pub fn run(
    task: TaskItem,
    change: TaskChange,
    vault: &Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    cx: &mut App,
) {
    let vault = vault.clone();
    let was_toggled = matches!(change, TaskChange::Toggle(_)) && !task.is_done;
    cx.spawn(async move |cx| {
        let changed = change_task(&vault, task, change, cx).await;
        let shown = workspace.update(cx, |workspace, cx| match changed {
            Ok(Some(edit)) if was_toggled => {
                let toast = Toast::new(ToastKind::Success, outcome(&edit));
                let handle = cx.weak_entity();
                let toast = toast.action("Undo", move |_, cx| {
                    let change = TaskChange::Restore(edit.before.clone());
                    run(edit.task.clone(), change, &vault, handle.clone(), cx);
                });
                workspace.show_toast(toast, cx);
            }
            Ok(_) => {}
            Err(error) => workspace.report("The task was not changed", &error, cx),
        });
        if shown.is_err() {
            log::info!("the window closed before a task was changed");
        }
    })
    .detach();
}

fn outcome(edit: &TaskEdit) -> SharedString {
    let title = edit.task.title();
    match edit.next_due.zip(today()) {
        Some((next, today)) => format!("“{title}” done, next {}", relative_day(next, today)),
        None => format!("“{title}” done"),
    }
    .into()
}
