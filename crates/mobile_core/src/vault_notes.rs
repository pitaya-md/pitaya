use std::collections::HashMap;

use markdown::{Reminder, Repeat, RepeatUnit, Value};
use notes_index::{Index, IndexError, Snapshot, TagNode};
use rustc_hash::FxHashMap;

use crate::{CoreError, OpenVault, Problem, open_vault::parse};

/// The links, tags, tasks and properties of every note. It is read when first asked.
#[derive(Default)]
pub(crate) struct NotesIndex(Option<Index>);

/// A tag in lower case and without `#`. `work/project` also gives `work`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VaultTag {
    pub tag: String,
    /// How many notes have exactly this tag.
    pub notes: u32,
    /// How many have this tag or one below it.
    pub notes_within: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaggedNote {
    pub path: String,
    pub tags: Vec<String>,
}

/// Another note with links to a note.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Backlink {
    pub path: String,
    pub title: String,
    /// The line of the first link.
    pub passage: String,
}

/// Dates are `2026-10-05` and times are `09:30`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteTask {
    pub path: String,
    /// Counts from zero, from the start of the file.
    pub line: u32,
    /// The whole line.
    pub source: String,
    pub title: String,
    pub is_done: bool,
    pub due: Option<String>,
    pub time: Option<String>,
    pub reminder: Option<TaskReminder>,
    pub repeat: Option<TaskRepeat>,
    pub done: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskReminder {
    /// `None` when it is on the due date.
    pub date: Option<String>,
    pub time: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskRepeat {
    /// `day`, `week`, `month` or `year`.
    pub unit: String,
    pub interval: u32,
    pub day_of_month: Option<u8>,
    /// Counts from the day the task was done instead of from its due date.
    pub when_done: bool,
}

/// How the notes of a vault use a property, also when they spell it in another case.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct PropertyUse {
    pub notes: u32,
    /// How many notes have each text. Every item of a list is one.
    pub values: HashMap<String, u32>,
}

/// Each of these first reads what changed in the vault since the last one.
#[uniffi::export]
impl OpenVault {
    /// Each tag before those below it, the most used first.
    pub fn tags(&self) -> Result<Vec<VaultTag>, CoreError> {
        let notes = self.notes()?;
        let exact: FxHashMap<&str, usize> = notes.tags().into_iter().collect();
        let mut tags = Vec::new();
        for root in &notes.tag_tree().roots {
            add_tags(root, &exact, &mut tags);
        }
        Ok(tags)
    }

    /// The notes with this tag or one below it.
    pub fn tagged_notes(&self, tag: &str) -> Result<Vec<TaggedNote>, CoreError> {
        let notes = self.notes()?;
        let tagged = notes.notes_with_tag(tag).into_iter();
        let tagged = tagged.map(|path| TaggedNote {
            path: path.as_str().to_owned(),
            tags: notes.note(path).map_or_else(Vec::new, |note| {
                note.tags().map(ToOwned::to_owned).collect()
            }),
        });
        Ok(tagged.collect())
    }

    /// The other notes that link to a note.
    pub fn backlinks(&self, path: &str) -> Result<Vec<Backlink>, CoreError> {
        let notes = self.notes()?;
        let found = notes.backlinks(&parse(path)?).into_iter();
        let found = found.map(|found| Backlink {
            path: found.source.as_str().to_owned(),
            title: found.source.split_extension().0.to_owned(),
            passage: (found.links.first()).map_or_else(String::new, |link| link.passage.to_owned()),
        });
        Ok(found.collect())
    }

    /// Every task with a title, those of the inbox of the vault first.
    pub fn tasks(&self) -> Result<Vec<NoteTask>, CoreError> {
        let notes = self.notes()?;
        let tasks = notes.tasks().filter(|found| !found.task.title.is_empty());
        let tasks = tasks.map(|found| {
            let schedule = found.task.schedule;
            NoteTask {
                path: found.path.as_str().to_owned(),
                line: found.task.line as u32,
                source: found.task.source.to_owned(),
                title: found.task.title.to_owned(),
                is_done: found.task.is_done,
                due: schedule.due.map(|date| date.to_string()),
                time: schedule.time.map(|time| time.to_string()),
                reminder: schedule.reminder.map(TaskReminder::from),
                repeat: schedule.repeat.map(TaskRepeat::from),
                done: schedule.done.map(|date| date.to_string()),
            }
        });
        Ok(tasks.collect())
    }

    /// The use of each of these properties.
    pub fn property_uses(&self, keys: Vec<String>) -> Result<Vec<PropertyUse>, CoreError> {
        let notes = self.notes()?;
        let uses = keys.iter().map(|key| {
            let mut used = PropertyUse::default();
            let key = key.to_lowercase();
            let properties = notes.notes().flat_map(|(_, note)| note.properties().iter());
            let values = properties.filter(|(other, _)| other.to_lowercase() == key);
            for (_, value) in values {
                used.notes += 1;
                let items = match value {
                    Value::List(items) => items.as_slice(),
                    value => std::slice::from_ref(value),
                };
                let is_text =
                    |item: &&Value| !matches!(item, Value::Null | Value::Map(_) | Value::List(_));
                for item in items.iter().filter(is_text) {
                    *used.values.entry(item.to_text().into_owned()).or_default() += 1;
                }
            }
            used
        });
        Ok(uses.collect())
    }
}

impl OpenVault {
    /// The index with what the files have now.
    fn notes(&self) -> Result<Snapshot, CoreError> {
        let mut notes = self.notes.lock();
        let files = self.vault.snapshot();
        let index = match &mut notes.0 {
            Some(index) => {
                index.reconcile(&files);
                index
            }
            none => none.insert(Index::open(self.vault.clone(), &files)?),
        };
        while index.read_batch() {}
        if let Err(error) = index.save() {
            log::warn!("the next start reads every note again: {error}");
        }
        Ok(index.snapshot())
    }
}

fn add_tags(node: &TagNode, exact: &FxHashMap<&str, usize>, tags: &mut Vec<VaultTag>) {
    tags.push(VaultTag {
        tag: node.tag.clone(),
        notes: exact.get(&*node.tag).map_or(0, |notes| *notes as u32),
        notes_within: node.count as u32,
    });
    for child in &node.children {
        add_tags(child, exact, tags);
    }
}

impl From<Reminder> for TaskReminder {
    fn from(reminder: Reminder) -> Self {
        Self {
            date: reminder.date.map(|date| date.to_string()),
            time: reminder.time.to_string(),
        }
    }
}

impl From<Repeat> for TaskRepeat {
    fn from(repeat: Repeat) -> Self {
        Self {
            unit: match repeat.unit {
                RepeatUnit::Day => "day",
                RepeatUnit::Week => "week",
                RepeatUnit::Month => "month",
                RepeatUnit::Year => "year",
            }
            .to_owned(),
            interval: repeat.interval,
            day_of_month: repeat.day_of_month,
            when_done: repeat.when_done,
        }
    }
}

impl From<IndexError> for CoreError {
    fn from(error: IndexError) -> Self {
        Self::new(Problem::Other, &error)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn tells_what_the_notes_have_now() {
        let folder = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let file = folder.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write(
            "Plans/Trip.md",
            "---\nStatus: open\ntags: [work/trip]\n---\n- [ ] Pack 📅 2026-10-05 09:30",
        );
        write("Week.md", "See [[Trip|the trip]] today #work\nstatus");
        write("List.md", "---\nstatus: [open, 2]\n---\n");
        write(".pitaya/inbox.md", "- [x] Call ✅ 2026-10-01\n");
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let tags = || -> Vec<_> {
            let tags = vault.tags().unwrap().into_iter();
            tags.map(|tag| (tag.tag, tag.notes, tag.notes_within))
                .collect()
        };
        let backlinks = || vault.backlinks("Plans/Trip.md").unwrap();
        let tasks = || -> Vec<_> {
            let tasks = vault.tasks().unwrap().into_iter();
            tasks
                .map(|task| (task.path, task.title, task.line))
                .collect()
        };

        assert_eq!(tags(), [("work".into(), 1, 2), ("work/trip".into(), 1, 1)]);
        let tagged = vault.tagged_notes("work").unwrap();
        assert_eq!(
            (&*tagged[0].path, &*tagged[1].path),
            ("Plans/Trip.md", "Week.md")
        );
        assert_eq!(tagged[0].tags, ["work/trip"]);
        assert_eq!(
            (&*backlinks()[0].path, &*backlinks()[0].title),
            ("Week.md", "Week")
        );
        assert_eq!(
            tasks(),
            [
                (".pitaya/inbox.md".into(), "Call".into(), 0),
                ("Plans/Trip.md".into(), "Pack".into(), 4)
            ]
        );
        let pack = vault.tasks().unwrap().remove(1);
        assert_eq!(
            (pack.due.unwrap(), pack.time.unwrap()),
            ("2026-10-05".into(), "09:30".into())
        );
        let used = vault
            .property_uses(vec!["status".into()])
            .unwrap()
            .remove(0);
        assert_eq!(
            (used.notes, used.values["open"], used.values["2"]),
            (2, 2, 1)
        );

        vault.rename("Plans/Trip.md", "Plans/Travel.md").unwrap();
        vault.write_text("Week.md", "no links", false).unwrap();
        vault
            .write_text(".pitaya/inbox.md", "- [ ] Buy milk", false)
            .unwrap();
        assert_eq!(tags(), [("work".into(), 0, 1), ("work/trip".into(), 1, 1)]);
        assert_eq!(vault.backlinks("Plans/Travel.md").unwrap(), []);
        assert_eq!(
            tasks(),
            [
                (".pitaya/inbox.md".into(), "Buy milk".into(), 0),
                ("Plans/Travel.md".into(), "Pack".into(), 4)
            ]
        );
        vault.delete("Plans").unwrap();
        assert_eq!(tags(), []);
    }
}
