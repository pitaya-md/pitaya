use std::collections::HashMap;

use markdown::Date;
use notes_index::{NoteTask, Schedule, Snapshot};
use vault::VaultPath;

use crate::task_lists::TaskItem;

/// The open tasks that have a date, in the order of the notes. A vault can have a great many of them,
/// so only those that a message can name keep their text.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DatedTasks {
    /// The ones with a reminder, or due at a time.
    pub named: Vec<TaskItem>,
    /// The other ones, with the note that has them.
    due: Vec<(VaultPath, Date)>,
}

impl DatedTasks {
    pub fn read(notes: &Snapshot) -> Self {
        let mut dated = Self::default();
        let mut note = None;
        let mut copies: HashMap<&str, usize> = HashMap::new();
        for found in notes.tasks() {
            if note != Some(found.path) {
                note = Some(found.path);
                copies.clear();
            }
            let copy = copies.entry(found.task.title).or_default();
            let NoteTask { path, task } = &found;
            if !task.is_done {
                dated.add(path, &task.schedule, || TaskItem::new(&found, *copy));
            }
            *copy += 1;
        }
        dated
    }

    /// Takes in the tasks that a note has now.
    pub fn change_note(&mut self, note: &VaultPath, tasks: &[TaskItem]) {
        self.named.retain(|task| task.key.note != *note);
        self.due.retain(|(path, _)| path != note);
        for task in tasks.iter().filter(|task| !task.is_done) {
            self.add(note, &task.schedule, || task.clone());
        }
    }

    fn add(&mut self, note: &VaultPath, schedule: &Schedule, item: impl FnOnce() -> TaskItem) {
        match schedule.due {
            _ if schedule.reminder.is_some() => self.named.push(item()),
            Some(_) if schedule.time.is_some() => self.named.push(item()),
            Some(due) => self.due.push((note.clone(), due)),
            None => {}
        }
    }

    /// The day of each task that is due.
    pub fn due_days(&self) -> impl Iterator<Item = Date> {
        let named = self.named.iter().filter_map(|task| task.schedule.due);
        named.chain(self.due.iter().map(|(_, due)| *due))
    }
}
