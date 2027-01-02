use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div,
};
use language::{Text, tr};
use live_index::{Answered, LiveIndex};
use row_list::{RowList, RowListEvent};
use serde_json::{Value, json};
use settings_ui::LanguageInUse;
use tasks::{TaskItem, TaskLists, relative_day};
use ui::{Button, IconName, Label, LabelSize, SegmentedControl, Tone, rems_from_px};
use workspace::{Commands, Item, ItemEvent, ItemKind, Location, OpenItem, OpenVault, Workspace};

use crate::{
    edit,
    task_dialog::edit_task,
    task_row::{OVERDUE, TaskRow},
    todays_tasks::TodaysTasks,
};

const PAGE_WIDTH: f32 = 720.;
const PAGE_PADDING: f32 = 40.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TasksTab {
    #[default]
    Today,
    Upcoming,
    Inbox,
}

impl TasksTab {
    const ALL: [Self; 3] = [Self::Today, Self::Upcoming, Self::Inbox];

    fn title(self) -> Text {
        match self {
            Self::Today => tr!("Today"),
            Self::Upcoming => tr!("Upcoming"),
            Self::Inbox => tr!("Inbox"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Upcoming => "upcoming",
            Self::Inbox => "inbox",
        }
    }

    /// What the page says when the tab has no tasks.
    fn empty_text(self) -> (Text, Text) {
        match self {
            Self::Today => (
                tr!("Nothing for today"),
                tr!("What is due today shows here."),
            ),
            Self::Upcoming => (tr!("Nothing planned"), tr!("What is due later shows here.")),
            Self::Inbox => (
                tr!("Every task has a date"),
                tr!("Tasks without a date show here."),
            ),
        }
    }
}

/// Shows the page, with this tab or the one that it showed last.
pub fn open_tasks(
    tab: Option<TasksTab>,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Entity<TasksPage>> {
    let state = tab.map_or(Value::Null, |tab| json!({ "tab": tab.name() }));
    workspace.open(Location::new(TasksPage::ID, None, state), window, cx);
    let page = workspace
        .pane()
        .read(cx)
        .active_item()?
        .downcast::<TasksPage>()?;
    if let Some(tab) = tab {
        page.update(cx, |page, cx| page.show(tab, cx));
    }
    Some(page)
}

/// Opens the note of a task with the cursor there, or the page for a task of the inbox.
pub(crate) fn open_task(
    task: &TaskItem,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if !task.is_in_inbox() {
        let range = task.start..task.start + task.source.len();
        workspace.open_path(task.key.note.clone(), Some(range), window, cx);
        return;
    }
    let page = open_tasks(None, workspace, window, cx);
    if let Some(page) = page {
        page.update(cx, |page, cx| page.show_task(task, cx));
    }
}

/// Every open task, by when it is due. A task opens in a dialog.
pub struct TasksPage {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    tasks: Entity<TodaysTasks<TaskLists>>,
    tab: TasksTab,
    /// A task to select as soon as the list has it.
    wanted: Option<TaskItem>,
    list: Entity<RowList<TaskRow>>,
    _subscriptions: [Subscription; 4],
}

impl TasksPage {
    pub const ID: &'static str = "tasks-today";
    pub(crate) const ICON: IconName = IconName::ListChecklist;

    pub(crate) fn kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(request, window, cx))))
        };
        ItemKind::new(Self::ID, tr!("Tasks"), open).icon(Self::ICON)
    }

    fn new(request: OpenItem, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let index = LiveIndex::of(&vault, cx);
        let tasks = cx.new(|cx| TodaysTasks::new(&index, TaskLists::read, cx));
        let list = cx.new(|cx| RowList::new(tr!("Tasks"), cx).with_details());
        let tab = location.state["tab"].as_str();
        let tab = TasksTab::ALL
            .into_iter()
            .find(|known| tab == Some(known.name()));
        Self {
            _subscriptions: [
                cx.observe(&tasks, |_, _, cx| cx.notify()),
                cx.subscribe(&tasks, |this, _, _: &Answered, cx| this.show_rows(cx)),
                cx.observe_global::<LanguageInUse>(Self::show_rows),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    this.handle(event, window, cx);
                }),
            ],
            vault,
            workspace,
            tasks,
            tab: tab.unwrap_or_default(),
            wanted: None,
            list,
        }
    }

    pub fn show(&mut self, tab: TasksTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.show_rows(cx);
            cx.emit(ItemEvent::Moved);
            cx.notify();
        }
    }

    /// Goes to the tab that has the task and selects it.
    pub(crate) fn show_task(&mut self, task: &TaskItem, cx: &mut Context<Self>) {
        self.wanted = Some(task.clone());
        self.show_rows(cx);
    }

    /// How many tasks are due today and before.
    pub(crate) fn due(&self, cx: &App) -> usize {
        let lists = self.tasks.read(cx).latest(cx);
        lists.map_or(0, |lists| lists.overdue.len() + lists.today.len())
    }

    pub fn rows(&self, cx: &App) -> Vec<TaskRow> {
        self.list.read(cx).rows().to_vec()
    }

    fn show_rows(&mut self, cx: &mut Context<Self>) {
        let Some(lists) = self.tasks.read(cx).latest(cx) else {
            return;
        };
        let wanted = self.wanted.take();
        if let Some(task) = &wanted {
            self.tab = match task.schedule.due {
                None => TasksTab::Inbox,
                Some(due) if due > lists.today_is => TasksTab::Upcoming,
                Some(_) => TasksTab::Today,
            };
        }
        let rows = rows(lists, self.tab);
        self.list.update(cx, |list, cx| {
            list.set_rows(rows, "", cx);
            if let Some(task) = wanted {
                list.select_key(&task.key, cx);
            }
        });
        cx.notify();
    }

    fn handle(
        &mut self,
        event: &RowListEvent<TaskRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RowListEvent::Toggled(TaskRow::Task { task, .. }) => {
                edit::toggle(task, &self.vault, &self.workspace, cx);
            }
            RowListEvent::Opened(TaskRow::Task { task, .. }) => {
                let task = task.clone();
                self.workspace
                    .update(cx, |workspace, cx| edit_task(task, workspace, window, cx))
                    .ok();
            }
            _ => {}
        }
    }
}

fn rows(lists: &TaskLists, tab: TasksTab) -> Vec<TaskRow> {
    let today = lists.today_is;
    let groups: Vec<(String, &[TaskItem])> = match tab {
        TasksTab::Today => vec![
            (OVERDUE.to_string(), &lists.overdue),
            (tr!("Today").to_string(), &lists.today),
            (tr!("Completed").to_string(), &lists.completed_today),
        ],
        TasksTab::Upcoming => {
            let days = lists
                .upcoming
                .chunk_by(|left, right| left.schedule.due == right.schedule.due);
            let days = days.filter_map(|day| {
                let due = day.first()?.schedule.due?;
                Some((relative_day(due, today), day))
            });
            days.collect()
        }
        TasksTab::Inbox => vec![(tr!("No date").to_string(), &lists.undated)],
    };
    let groups = groups.into_iter().filter(|(_, tasks)| !tasks.is_empty());
    let rows = groups.flat_map(|(title, tasks)| {
        let title = TaskRow::Title {
            title: title.into(),
            count: tasks.len(),
        };
        let tasks = tasks.iter().map(move |task| TaskRow::Task {
            task: task.clone(),
            today,
        });
        std::iter::once(title).chain(tasks)
    });
    rows.collect()
}

impl EventEmitter<ItemEvent> for TasksPage {}

impl Focusable for TasksPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Item for TasksPage {
    fn title(&self, _: &App) -> SharedString {
        tr!("Tasks").into()
    }

    fn state(&self, _: &App) -> Value {
        json!({ "tab": self.tab.name() })
    }
}

impl Render for TasksPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tasks.update(cx, |tasks, cx| tasks.refresh(cx));
        let lists = self.tasks.read(cx).latest(cx);
        let labels = TasksTab::ALL.map(|tab| {
            let count = lists.as_ref().map(|lists| match tab {
                TasksTab::Today => lists.overdue.len() + lists.today.len(),
                TasksTab::Upcoming => lists.upcoming.len(),
                TasksTab::Inbox => lists.undated.len(),
            });
            match count {
                Some(count @ 1..) => format!("{} {count}", tab.title()),
                _ => tab.title().to_string(),
            }
        });
        let selected = TasksTab::ALL.iter().position(|tab| *tab == self.tab);
        let page = cx.weak_entity();
        let tabs = SegmentedControl::new("tabs", tr!("Which tasks"), labels, selected.unwrap_or(0));
        let tabs = tabs.on_select(move |index, _, cx| {
            if let Some(tab) = TasksTab::ALL.get(index) {
                page.update(cx, |page, cx| page.show(*tab, cx)).ok();
            }
        });
        let heading = div()
            .text_size(rems_from_px(26.))
            .line_height(rems_from_px(32.))
            .font_weight(FontWeight::MEDIUM)
            .child(tr!("Tasks").as_str());
        let date = date_picker::today().map(|today| {
            let date = date_picker::day_title(today);
            Label::new(date).tone(Tone::Secondary)
        });
        let add = Commands::get("tasks.add", cx).map(|command| {
            Button::new("new-task", tr!("New Task"))
                .icon(IconName::Plus)
                .action(command.action().boxed_clone())
        });
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .child(heading)
            .children(add);
        let is_empty = self.list.read(cx).rows().is_empty();
        let nothing = (is_empty && lists.is_some()).then(|| {
            let (title, text) = self.tab.empty_text();
            let title = Label::new(title).size(LabelSize::Large);
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(rems_from_px(6.))
                .pt(rems_from_px(72.))
                .child(title.weight(FontWeight::MEDIUM))
                .child(Label::new(text).tone(Tone::Secondary))
        });
        // The list stays without rows too, because it has the focus.
        let content = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.list.clone())
            .children(nothing);
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(rems_from_px(PAGE_WIDTH))
            .h_full()
            .child(heading)
            .children(date)
            .child(
                div()
                    .flex()
                    .pt(rems_from_px(16.))
                    .pb(rems_from_px(14.))
                    .child(tabs),
            )
            .child(content);
        div()
            .size_full()
            .flex()
            .justify_center()
            .px(rems_from_px(PAGE_PADDING))
            .pt(rems_from_px(28.))
            .child(column)
    }
}
