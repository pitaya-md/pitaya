use std::{mem::discriminant, ops::Range, rc::Rc};

use date_picker::{DateEditor, today};
use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    WeakEntity, Window, div,
};
use markdown::{ClockTime, Repeat, RepeatUnit};
use notes_index::Schedule;
use settings::TasksSettings;
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, IconSize, Label, LabelSize, MenuItem,
    ModalKind, Popover, TextField, TextFieldEvent, Toast, ToastKind, Tone, rems_from_px,
};
use workspace::{OpenVault, Workspace};

use crate::{
    days::{RemindMe, ScheduleChange, ScheduleField, describe_repeat, relative_day},
    edit::{self, TaskChange, TaskError},
    quick_add_text::QuickAddText,
    task_lists::TaskItem,
    tasks_page::open_task,
    time_editor::TimeEditor,
};

const WIDTH: f32 = 520.;
const BUTTON_PADDING: f32 = 14.;
const REPEATS: [(RepeatUnit, u32); 5] = [
    (RepeatUnit::Day, 1),
    (RepeatUnit::Week, 1),
    (RepeatUnit::Month, 1),
    (RepeatUnit::Year, 1),
    (RepeatUnit::Day, 3),
];
const REMINDERS: [RemindMe; 4] = [
    RemindMe::MinutesBefore(0),
    RemindMe::MinutesBefore(15),
    RemindMe::MinutesBefore(60),
    RemindMe::MorningOf,
];
const NONE: &str = "None";

/// Asks for a new task of the inbox, or for changes to one that is there. Nothing is written before
/// the user confirms.
pub struct TaskDialog {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    /// `None` for a new one.
    task: Option<TaskItem>,
    title: Entity<TextField>,
    /// What the user chose, in that order. It wins over what the title says and what the task had.
    picked: Vec<ScheduleField>,
    is_saving: bool,
    problem: Option<SharedString>,
    _title_events: Subscription,
}

/// Asks for a new task.
pub(crate) fn add_task(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    ask(None, workspace, window, cx);
}

/// Shows a task to change it.
pub(crate) fn edit_task(
    task: TaskItem,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    ask(Some(task), workspace, window, cx);
}

fn ask(
    task: Option<TaskItem>,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let (vault, handle) = (workspace.vault().clone(), cx.weak_entity());
    let label = heading(task.is_some());
    let dialog = cx.new(|cx| TaskDialog::new(task, vault, handle, window, cx));
    workspace.open_modal(ModalKind::Dialog, label, dialog, window, cx);
}

fn heading(is_known: bool) -> &'static str {
    match is_known {
        true => "Edit Task",
        false => "New Task",
    }
}

fn words_about_time(text: &str) -> Vec<Range<usize>> {
    today().map_or_else(Vec::new, |today| QuickAddText::read(text, today).found)
}

impl TaskDialog {
    fn new(
        task: Option<TaskItem>,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            let field = TextField::new("Task", window, cx);
            match &task {
                Some(task) => {
                    let mut field = field.placeholder("Task");
                    let title = task.title();
                    field.set_text(&title, cx);
                    // The caret goes to the end, so that a key does not replace the name.
                    field.select(title.len()..title.len(), cx);
                    field
                }
                None => field
                    .placeholder("Pay rent every month on the 5th")
                    .chips(words_about_time, cx),
            }
        });
        Self {
            _title_events: cx.subscribe(&title, |this, _, event, cx| match event {
                TextFieldEvent::Changed => {
                    this.problem = None;
                    cx.notify();
                }
                TextFieldEvent::Submitted => this.submit(cx),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            }),
            vault,
            workspace,
            task,
            title,
            picked: Vec::new(),
            is_saving: false,
            problem: None,
        }
    }

    fn settings(&self, cx: &App) -> TasksSettings {
        self.vault.read(cx).settings(cx).tasks.clone()
    }

    /// What the title of a new task says. The title of a known one is only its name.
    fn read(&self, cx: &App) -> QuickAddText {
        let text = self.title.read(cx).text(cx);
        match today().filter(|_| self.task.is_none()) {
            Some(today) => QuickAddText::read(&text, today),
            None => QuickAddText {
                title: text.trim().to_owned(),
                ..QuickAddText::default()
            },
        }
    }

    fn change(&self, cx: &App) -> Option<ScheduleChange> {
        Some(ScheduleChange {
            fields: self.picked.clone(),
            today: today()?,
            morning: self.settings(cx).untimed_reminder,
        })
    }

    fn schedule(&self, cx: &App) -> Schedule {
        let old = match &self.task {
            Some(task) => task.schedule,
            None => {
                let read = self.read(cx);
                Schedule {
                    due: read.due,
                    time: read.time,
                    repeat: read.repeat,
                    ..Schedule::default()
                }
            }
        };
        let mut schedule = self.change(cx).map_or(old, |change| change.apply(old));
        let mut picked = self.picked.iter();
        if self.task.is_none() && !picked.any(|field| matches!(field, ScheduleField::Remind(_))) {
            let settings = self.settings(cx);
            let choice = RemindMe::from(settings.default_reminder);
            schedule.reminder = schedule
                .due
                .zip(schedule.time)
                .map(|(due, time)| choice.reminder(due, Some(time), settings.untimed_reminder));
        }
        schedule
    }

    fn pick(&mut self, field: ScheduleField, cx: &mut Context<Self>) {
        let fields = match field {
            // Nothing else can be said about a task without a day.
            ScheduleField::Due(None) => vec![
                field,
                ScheduleField::Time(None),
                ScheduleField::Repeat(None),
                ScheduleField::Remind(None),
            ],
            _ => vec![field],
        };
        for field in fields {
            self.picked
                .retain(|picked| discriminant(picked) != discriminant(&field));
            self.picked.push(field);
        }
        self.problem = None;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let title = self.read(cx).title;
        let Some(change) = self
            .change(cx)
            .filter(|_| !self.is_saving && !title.is_empty())
        else {
            return;
        };
        self.is_saving = true;
        cx.notify();
        let (vault, workspace) = (self.vault.clone(), self.workspace.clone());
        let (task, schedule) = (self.task.clone(), self.schedule(cx));
        let is_changed = task
            .as_ref()
            .is_none_or(|task| task.schedule != schedule || *task.key.title != *title);
        cx.spawn(async move |this, cx| {
            let added = task.is_none().then(|| outcome(&title, &schedule));
            let saved: Result<(), TaskError> = match task {
                Some(_) if !is_changed => Ok(()),
                Some(task) => {
                    let change = TaskChange::Set {
                        title,
                        schedule: change,
                    };
                    edit::change_task(&vault, task, change, cx).await.map(drop)
                }
                None => edit::add_task(&vault, title, schedule, cx).await,
            };
            let is_saved = saved.is_ok();
            this.update(cx, |this, cx| match saved {
                Ok(()) => cx.emit(DismissEvent),
                Err(error) => {
                    this.is_saving = false;
                    this.problem = Some(error.to_string().into());
                    cx.notify();
                }
            })
            .ok();
            if let Some(added) = added.filter(|_| is_saved) {
                let toast = Toast::new(ToastKind::Success, added);
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.show_toast(toast, cx);
                    })
                    .ok();
            }
        })
        .detach();
    }

    fn open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task.clone() else {
            return;
        };
        cx.emit(DismissEvent);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| open_task(&task, workspace, window, cx))
                .ok();
        });
    }

    fn date(&self, schedule: &Schedule, cx: &Context<Self>) -> Option<Popover> {
        let today = today()?;
        let due = schedule.due;
        let label = due.map(|due| relative_day(due, today));
        let dialog = cx.weak_entity();
        let button = choice("date", IconName::Calendar, "Date", label);
        Some(Popover::new(button, move |_, cx| {
            let dialog = dialog.clone();
            let commit = move |due, cx: &mut App| pick(&dialog, ScheduleField::Due(due), cx);
            cx.new(|cx| DateEditor::new(due, today, commit, cx))
        }))
    }

    fn time(schedule: &Schedule, cx: &Context<Self>) -> Popover {
        let time = schedule.time;
        let label = time.map(|time| time.to_string());
        let dialog = cx.weak_entity();
        let button = choice("time", IconName::Clock4, "Time", label);
        Popover::new(button, move |window, cx| {
            let dialog = dialog.clone();
            let commit = move |time: Option<ClockTime>, cx: &mut App| {
                pick(&dialog, ScheduleField::Time(time), cx);
            };
            cx.new(|cx| TimeEditor::new(time, commit, window, cx))
        })
    }

    fn repeat(schedule: &Schedule, cx: &Context<Self>) -> Popover {
        let known = REPEATS.map(|(unit, interval)| Repeat {
            unit,
            interval,
            day_of_month: None,
            when_done: false,
        });
        let choices = with_current(known, schedule.repeat);
        let choices = choices.into_iter().map(|repeat| {
            let label = repeat.as_ref().map(describe_repeat);
            (
                label,
                ScheduleField::Repeat(repeat),
                repeat == schedule.repeat,
            )
        });
        let label = schedule.repeat.as_ref().map(describe_repeat);
        let button = choice("repeat", IconName::Repeat, "Repeat", label);
        menu(button, choices.collect(), cx)
    }

    /// A reminder that was written by hand names the button and is none of the choices.
    fn reminder(&self, schedule: &Schedule, cx: &Context<Self>) -> Popover {
        let has_time = schedule.time.is_some();
        let known = REMINDERS
            .into_iter()
            .filter(|choice| has_time || *choice == RemindMe::MorningOf);
        let current = RemindMe::of(schedule, self.settings(cx).untimed_reminder);
        let is_by_hand = schedule.reminder.is_some() && current.is_none();
        let choices = with_current(known, current).into_iter().map(|remind| {
            let label = remind.map(RemindMe::label);
            let is_chosen = remind == current && !is_by_hand;
            (label, ScheduleField::Remind(remind), is_chosen)
        });
        let label = schedule.reminder.map(|reminder| match current {
            Some(current) => current.label(),
            None => match reminder.date.zip(today()) {
                Some((date, today)) => format!("{} {}", relative_day(date, today), reminder.time),
                None => reminder.time.to_string(),
            },
        });
        let button = choice("reminder", IconName::Bell, "Remind Me", label);
        menu(button, choices.collect(), cx)
    }

    /// Where the task is, or goes.
    fn place(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let known = self.task.as_ref().filter(|task| !task.is_in_inbox());
        match known {
            Some(task) => {
                let button = Button::new("open-note", task.source_name())
                    .variant(ButtonVariant::Ghost)
                    .icon(IconName::File)
                    .on_click(cx.listener(|this, _, window, cx| this.open_note(window, cx)));
                // The icon starts where the field above does.
                let line = div().ml(rems_from_px(-BUTTON_PADDING)).child(button);
                line.into_any_element()
            }
            None => {
                let name = Label::new("Inbox").size(LabelSize::Small);
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(6.))
                    .child(Icon::new(IconName::File).size(IconSize::XSmall))
                    .child(name.tone(Tone::Muted))
                    .into_any_element()
            }
        }
    }
}

fn pick(dialog: &WeakEntity<TaskDialog>, field: ScheduleField, cx: &mut App) {
    dialog.update(cx, |dialog, cx| dialog.pick(field, cx)).ok();
}

/// The button of one answer, which stands out once there is one.
fn choice(
    id: &'static str,
    icon: IconName,
    question: &'static str,
    answer: Option<String>,
) -> Button {
    let variant = match answer {
        Some(_) => ButtonVariant::Secondary,
        None => ButtonVariant::Ghost,
    };
    Button::new(id, answer.unwrap_or_else(|| question.to_owned()))
        .variant(variant)
        .size(ControlSize::Small)
        .icon(icon)
}

type MenuChoice = (Option<String>, ScheduleField, bool);

fn menu(button: Button, choices: Vec<MenuChoice>, cx: &Context<TaskDialog>) -> Popover {
    let dialog = cx.weak_entity();
    let choices = Rc::new(choices);
    Popover::menu(button, move |menu, _, _| {
        choices
            .iter()
            .fold(menu, |menu, (label, field, is_chosen)| {
                let (dialog, field) = (dialog.clone(), *field);
                let label = label.clone().unwrap_or_else(|| NONE.to_owned());
                let item = MenuItem::new(label, move |_, cx| pick(&dialog, field, cx));
                menu.item(item.checked(*is_chosen))
            })
    })
    .without_arrow()
}

/// "None", the known choices, and the one of the task when it is another one.
fn with_current<T: PartialEq>(
    known: impl IntoIterator<Item = T>,
    current: Option<T>,
) -> Vec<Option<T>> {
    let known = known.into_iter().map(Some);
    let mut choices: Vec<_> = std::iter::once(None).chain(known).collect();
    if !choices.contains(&current) {
        choices.push(current);
    }
    choices
}

fn outcome(title: &str, schedule: &Schedule) -> String {
    match schedule.due.zip(today()) {
        Some((due, today)) => format!("“{title}” added, due {}", relative_day(due, today)),
        None => format!("“{title}” added to the inbox"),
    }
}

impl EventEmitter<DismissEvent> for TaskDialog {}

impl Focusable for TaskDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.title.focus_handle(cx)
    }
}

impl Render for TaskDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let schedule = self.schedule(cx);
        let is_known = self.task.is_some();
        let choices = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(6.))
            .children(self.date(&schedule, cx))
            .child(Self::time(&schedule, cx))
            .child(Self::repeat(&schedule, cx))
            .child(self.reminder(&schedule, cx));
        let problem = self.problem.clone();
        let problem =
            problem.map(|problem| Label::new(problem).size(LabelSize::Small).tone(Tone::Error));
        let cancel = Button::new("cancel", "Cancel")
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let save = match is_known {
            true => "Save",
            false => "Add Task",
        };
        let save = Button::new("save", save)
            .disabled(self.is_saving || self.read(cx).title.is_empty())
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        let footer = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(div().flex_1().min_w_0().flex().child(self.place(cx)))
            .child(cancel)
            .child(save);
        div()
            .debug_selector(|| "task-dialog".into())
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .child(Label::new(heading(is_known)).size(LabelSize::Large))
            .child(self.title.clone())
            .child(choices)
            .children(problem)
            .child(footer.pt(rems_from_px(6.)))
    }
}
