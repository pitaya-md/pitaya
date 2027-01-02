use language::tr;
use std::sync::Arc;

use markdown::{Date, Document, Patch, Reminder, TaskFields, patch_task, toggle_task};
use notes_index::Schedule;
use vault::{Error, Vault, VaultPath};

use crate::{
    days::ScheduleChange,
    task_lists::{TaskItem, tasks_in},
};

/// How often to try again when another program changes a note at the same time.
const MOST_TRIES: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error("{}", tr!("{note} does not have this task anymore", note = .0))]
    Gone(VaultPath),
    #[error(transparent)]
    Vault(#[from] Arc<Error>),
}

impl From<Error> for ChangeError {
    fn from(error: Error) -> Self {
        Self::Vault(Arc::new(error))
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
    pub fn plan(&self, text: &str, task: &TaskItem) -> Option<(Patch, Option<TaskEdit>)> {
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

/// The inbox with one more task at its end.
pub fn with_task(inbox: &str, title: &str, schedule: &Schedule) -> String {
    let fields = TaskFields {
        title: title.to_owned(),
        due: schedule.due,
        time: schedule.time,
        reminder: schedule.reminder,
        repeat: schedule.repeat,
        done: schedule.done,
    };
    let mut text = inbox.to_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let start = text.len();
    text.push_str("- [ ] ");
    let line = patch_task(&text, start, false, &fields);
    let mut text = line.map_or_else(|| text.clone(), |line| line.apply(&text));
    text.push('\n');
    text
}

/// Changes a task in a vault that is not open here. Returns what its note has then, or `None` when
/// the task is already another one than `find` looks for. Blocks.
pub fn change_closed_task(
    vault: &Vault,
    note: &VaultPath,
    find: impl Fn(&TaskItem) -> bool,
    change: &TaskChange,
) -> Result<Option<Vec<TaskItem>>, ChangeError> {
    write_file(vault, note, |text| {
        let gone = || ChangeError::Gone(note.clone());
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
pub fn write_file<R>(
    vault: &Vault,
    path: &VaultPath,
    change: impl Fn(&str) -> Result<(String, R), ChangeError>,
) -> Result<R, ChangeError> {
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
