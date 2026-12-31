use std::{collections::HashMap, sync::Arc, time::Duration};

use gpui::{App, AppContext, Context, Entity, EventEmitter, SharedString, Subscription, Task};
use live_index::{Answered, IndexQuery, LiveIndex, title};
use markdown::{Date, Document};
use notes_index::{INBOX, NoteTask, Schedule, Snapshot};
use vault::VaultPath;

const DAY_CHECK: Duration = Duration::from_secs(30);

/// A task in a note, or in the inbox.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskItem {
    pub key: TaskKey,
    pub is_done: bool,
    pub schedule: Schedule,
    /// The whole line, which finds the task again before an edit.
    pub source: Arc<str>,
    pub line: usize,
    /// Where the line was in the note.
    pub start: usize,
}

/// Which task it is, also after another line of its note or its dates changed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TaskKey {
    pub note: VaultPath,
    pub title: SharedString,
    /// How many tasks with this title are before it in the note.
    pub(crate) copy: usize,
}

impl TaskItem {
    /// `copy` is how many tasks with its title are before it in the note.
    pub(crate) fn new(NoteTask { path, task }: &NoteTask<'_>, copy: usize) -> Self {
        Self {
            key: TaskKey {
                note: (*path).clone(),
                title: task.title.to_owned().into(),
                copy,
            },
            is_done: task.is_done,
            schedule: task.schedule,
            source: task.source.into(),
            line: task.line,
            start: task.range.start,
        }
    }

    pub fn title(&self) -> SharedString {
        self.key.title.clone()
    }

    pub fn is_in_inbox(&self) -> bool {
        self.key.note.as_str() == INBOX
    }

    /// The name of the note that has it.
    pub fn source_name(&self) -> SharedString {
        match self.is_in_inbox() {
            true => "Inbox".into(),
            false => title(&self.key.note).to_owned().into(),
        }
    }

    pub fn is_late(&self, today: Date) -> bool {
        !self.is_done && self.schedule.due.is_some_and(|due| due < today)
    }
}

/// The tasks of the vault, sorted by when they are due.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskLists {
    pub today_is: Date,
    pub overdue: Vec<TaskItem>,
    pub today: Vec<TaskItem>,
    pub completed_today: Vec<TaskItem>,
    pub upcoming: Vec<TaskItem>,
    pub undated: Vec<TaskItem>,
}

/// The lines of the tasks with the same title in the same note.
struct SameTitles<'a>(HashMap<(&'a VaultPath, &'a str), Vec<usize>>);

impl<'a> SameTitles<'a> {
    fn read(notes: &'a Snapshot) -> Self {
        let mut lines: HashMap<_, Vec<usize>> = HashMap::new();
        for NoteTask { path, task } in notes.tasks() {
            lines.entry((path, task.title)).or_default().push(task.line);
        }
        Self(lines)
    }

    fn item(&self, found: &NoteTask<'_>) -> TaskItem {
        let NoteTask { path, task } = found;
        let same = self.0.get(&(*path, task.title)).into_iter().flatten();
        TaskItem::new(found, same.filter(|line| **line < task.line).count())
    }
}

/// The tasks in the text of a note.
pub(crate) fn tasks_in(note: &VaultPath, text: &str) -> Vec<TaskItem> {
    let Ok(document) = Document::parse(text) else {
        return Vec::new();
    };
    let mut copies = HashMap::new();
    let tasks = document.tasks().map(|found| {
        let fields = &found.fields;
        let copies = copies.entry(fields.title.clone()).or_insert(0);
        *copies += 1;
        let range = found.resolve(found.span);
        TaskItem {
            key: TaskKey {
                note: note.clone(),
                title: fields.title.clone().into(),
                copy: *copies - 1,
            },
            is_done: found.checked,
            schedule: Schedule {
                due: fields.due,
                time: fields.time,
                reminder: fields.reminder,
                repeat: fields.repeat,
                done: fields.done,
            },
            source: text[range.clone()].into(),
            line: found.line(),
            start: range.start,
        }
    });
    tasks.collect()
}

impl TaskLists {
    pub fn read(notes: &Snapshot, today: Date) -> Self {
        let titles = SameTitles::read(notes);
        let items = |tasks: Vec<NoteTask<'_>>| {
            let items = tasks.iter().map(|found| titles.item(found));
            items.collect()
        };
        let groups = notes.group_tasks(today);
        Self {
            today_is: today,
            overdue: items(groups.overdue),
            today: items(groups.today),
            completed_today: items(groups.completed_today),
            upcoming: items(groups.upcoming),
            undated: items(groups.undated),
        }
    }
}

/// What the index says about the tasks of today, which is something else after midnight.
pub struct TodaysTasks<T> {
    query: Entity<IndexQuery<Option<T>>>,
    read: fn(&Snapshot, Date) -> T,
    today: Option<Date>,
    _subscriptions: [Subscription; 2],
    _midnight: Task<()>,
}

impl<T: 'static> EventEmitter<Answered> for TodaysTasks<T> {}

impl<T: PartialEq + Send + 'static> TodaysTasks<T> {
    pub fn new(
        index: &Entity<LiveIndex>,
        read: fn(&Snapshot, Date) -> T,
        cx: &mut Context<Self>,
    ) -> Self {
        let today = date_picker::today();
        let query = cx.new(|cx| IndexQuery::new(index, Self::question(read, today), cx));
        Self {
            _subscriptions: [
                cx.observe(&query, |_, _, cx| cx.notify()),
                cx.subscribe(&query, |_, _, _: &Answered, cx| cx.emit(Answered)),
            ],
            query,
            read,
            today,
            _midnight: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(DAY_CHECK).await;
                    let checked = this.update(cx, |this, cx| {
                        if this.today != date_picker::today() {
                            cx.notify();
                        }
                    });
                    if checked.is_err() {
                        return;
                    }
                }
            }),
        }
    }

    fn question(
        read: fn(&Snapshot, Date) -> T,
        today: Option<Date>,
    ) -> impl Fn(&Snapshot) -> Option<T> + Send + Sync + use<T> {
        move |notes| Some(read(notes, today?))
    }

    pub fn latest<'a>(&self, cx: &'a App) -> Option<&'a T> {
        self.query.read(cx).latest()?.as_ref()
    }

    /// Call it from `render`, as [`IndexQuery::refresh`].
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let today = date_picker::today();
        self.query.update(cx, |query, cx| {
            if self.today != today {
                self.today = today;
                query.ask(Self::question(self.read, today), cx);
            }
            query.refresh(cx);
        });
    }
}
