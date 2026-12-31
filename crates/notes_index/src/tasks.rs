use std::cmp::Ordering;

use markdown::Date;
use vault::VaultPath;

use crate::{Note, Snapshot, Task};

/// The file for tasks that belong to no note.
pub const INBOX: &str = ".pitaya/inbox.md";

/// A task and the note that has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteTask<'a> {
    pub path: &'a VaultPath,
    pub task: Task<'a>,
}

/// The tasks of a vault as the task list shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskGroups<'a> {
    /// Open, and due before today.
    pub overdue: Vec<NoteTask<'a>>,
    pub today: Vec<NoteTask<'a>>,
    pub completed_today: Vec<NoteTask<'a>>,
    /// Open, and due after today.
    pub upcoming: Vec<NoteTask<'a>>,
    /// Open, without a due date.
    pub undated: Vec<NoteTask<'a>>,
}

impl Snapshot {
    /// Every task, with those of the inbox first and then in no order.
    pub fn tasks(&self) -> impl Iterator<Item = NoteTask<'_>> {
        let inbox = self.inbox.as_ref().map(|inbox| (&inbox.0, &inbox.1));
        let notes = self.with_tasks.iter().filter_map(|id| {
            let file = self.file(*id)?;
            Some((&file.path, &**file.note()?))
        });
        inbox
            .into_iter()
            .chain(notes)
            .flat_map(|(path, note)| note.tasks().map(move |task| NoteTask { path, task }))
    }

    /// How many open tasks are due today and before.
    pub fn due_tasks(&self, today: Date) -> usize {
        let is_due = |found: &NoteTask<'_>| {
            let due = found.task.schedule.due;
            !found.task.is_done && due.is_some_and(|due| due <= today)
        };
        self.tasks().filter(is_due).count()
    }

    /// Sorts the tasks into what is late, due and coming.
    pub fn group_tasks(&self, today: Date) -> TaskGroups<'_> {
        let mut groups = TaskGroups::default();
        for found in self.tasks() {
            let schedule = found.task.schedule;
            let group = match (found.task.is_done, schedule.due) {
                (true, _) if schedule.done == Some(today) => &mut groups.completed_today,
                (true, _) => continue,
                (false, None) => &mut groups.undated,
                (false, Some(due)) => match due.cmp(&today) {
                    Ordering::Less => &mut groups.overdue,
                    Ordering::Equal => &mut groups.today,
                    Ordering::Greater => &mut groups.upcoming,
                },
            };
            group.push(found);
        }
        for group in [&mut groups.overdue, &mut groups.upcoming] {
            group.sort_by(|left, right| {
                (left.task.schedule.due.cmp(&right.task.schedule.due))
                    .then_with(|| self.by_time(left, right))
            });
        }
        for group in [&mut groups.today, &mut groups.completed_today] {
            group.sort_by(|left, right| self.by_time(left, right));
        }
        groups
            .undated
            .sort_by(|left, right| self.by_title(left, right));
        groups
    }

    /// Tasks without a time come last.
    fn by_time(&self, left: &NoteTask<'_>, right: &NoteTask<'_>) -> Ordering {
        let time = |found: &NoteTask<'_>| {
            let time = found.task.schedule.time;
            (time.is_none(), time)
        };
        (time(left).cmp(&time(right))).then_with(|| self.by_title(left, right))
    }

    fn by_title(&self, left: &NoteTask<'_>, right: &NoteTask<'_>) -> Ordering {
        let place = |found: &NoteTask<'_>| (found.path.clone(), found.task.line);
        self.collation
            .compare(left.task.title, right.task.title)
            .then_with(|| place(left).cmp(&place(right)))
    }
}

impl Note {
    /// Finds a task again after the note changed: the same line, or else the same title, nearest
    /// to where it was.
    pub fn find_task(&self, earlier: &Task<'_>) -> Option<Task<'_>> {
        let nearest = |is_same: &dyn Fn(&Task<'_>) -> bool| {
            self.tasks()
                .filter(is_same)
                .min_by_key(|task| task.line.abs_diff(earlier.line))
        };
        nearest(&|task| task.source == earlier.source)
            .or_else(|| nearest(&|task| task.title == earlier.title))
    }
}
