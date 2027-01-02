use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use language::{Text, tr};
use markdown::Date;
use row_list::{Row, RowListEvent, RowPlace};
use tasks::{TaskItem, TaskKey, describe_reminder, describe_repeat, relative_day};
use ui::{Checkbox, Icon, IconName, IconSize, Label, LabelSize, ThemeContext, Tone, rems_from_px};
use workspace::NoteSpot;

pub(crate) const OVERDUE: Text = tr!("Overdue");
const RADIUS: f32 = 10.;

/// A row in a list of tasks.
#[derive(Clone, Debug, PartialEq)]
pub enum TaskRow {
    Title { title: SharedString, count: usize },
    Task { task: TaskItem, today: Date },
}

impl Row for TaskRow {
    type Key = TaskKey;

    fn key(&self) -> Option<TaskKey> {
        match self {
            Self::Title { .. } => None,
            Self::Task { task, .. } => Some(task.key.clone()),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        match self {
            Self::Title { title, count } => title_view(title, *count, cx),
            Self::Task { task, today } => task_view(task, *today, place, cx),
        }
    }
}

fn title_view(title: &SharedString, count: usize, cx: &App) -> AnyElement {
    let color = match title.as_ref() == OVERDUE.as_str() {
        true => cx.theme().colors.error_text,
        false => cx.theme().colors.text_secondary,
    };
    let text = Label::new(title.clone()).size(LabelSize::Small);
    div()
        .id(title.clone())
        .size_full()
        .flex()
        .items_end()
        .gap(rems_from_px(8.))
        .pb(rems_from_px(6.))
        .role(Role::Heading)
        .aria_label(title.clone())
        .text_color(color)
        .child(text.weight(FontWeight::SEMIBOLD))
        .child(small(count.to_string()))
        .into_any_element()
}

fn small(text: impl Into<SharedString>) -> Label {
    Label::new(text).size(LabelSize::Small).tone(Tone::Muted)
}

fn task_view(task: &TaskItem, today: Date, place: RowPlace<TaskRow>, cx: &App) -> AnyElement {
    let title = SharedString::from(task.key.title.clone());
    let label = match task.is_done {
        true => tr!("Open “{title}” again"),
        false => tr!("Complete “{title}”"),
    };
    let colors = &cx.theme().colors;
    let facts = facts(task, today);
    let time = task.schedule.time.map(|time| time.to_string());
    let spoken = std::iter::once(title.as_ref()).chain(time.as_deref());
    let spoken = spoken.chain(facts.iter().map(|fact| fact.text.as_ref()));
    let name = spoken.collect::<Vec<_>>().join(", ");
    let (index, is_selected, list) = (place.index, place.is_selected, place.list.clone());
    let clicked = RowPlace {
        index,
        is_selected,
        list,
    };
    let checkbox = Checkbox::new(("done", index), label, task.is_done)
        .round()
        .hide_label()
        .on_toggle(move |_, _, cx| {
            cx.stop_propagation();
            place.emit(RowListEvent::Toggled, cx);
        });
    let title = div()
        .min_w_0()
        .truncate()
        .when(task.is_done, |title| {
            title.line_through().text_color(colors.text_muted)
        })
        .child(title);
    let facts = facts.into_iter().map(|fact| {
        let color = match fact.is_late {
            true => colors.error_text,
            false => colors.text_muted,
        };
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(rems_from_px(4.))
            .text_color(color)
            .child(Icon::new(fact.icon).size(IconSize::XSmall))
            .child(Label::new(fact.text).size(LabelSize::Small))
    });
    let fill = match is_selected {
        true => colors.fill_selected,
        false => gpui::transparent_black(),
    };
    let hover = match is_selected {
        true => fill,
        false => colors.fill_quiet,
    };
    let row = div()
        .id("task")
        .size_full()
        .flex()
        .items_center()
        .gap(rems_from_px(10.))
        .px(rems_from_px(10.))
        .rounded(rems_from_px(RADIUS))
        .bg(fill)
        .hover(move |style| style.bg(hover))
        .role(Role::ListItem)
        .aria_label(name)
        .aria_selected(is_selected)
        .on_click(move |_, window, cx| {
            clicked.select(window, cx);
            clicked.emit(RowListEvent::Opened, cx);
        })
        .child(checkbox)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(title)
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .overflow_hidden()
                        .gap(rems_from_px(10.))
                        .children(facts),
                ),
        )
        .children(time.map(|time| small(time).weight(FontWeight::MEDIUM)));
    let row = match task.is_in_inbox() {
        true => row.into_any_element(),
        false => NoteSpot::row(task.key.note.clone(), task.start, row).into_any_element(),
    };
    div()
        .size_full()
        .py(rems_from_px(1.))
        .child(row)
        .into_any_element()
}

struct Fact {
    icon: IconName,
    text: SharedString,
    is_late: bool,
}

/// When a late task was due, how it repeats, when it reminds and where it is.
fn facts(task: &TaskItem, today: Date) -> Vec<Fact> {
    let fact = |icon, text: String| Fact {
        icon,
        text: text.into(),
        is_late: false,
    };
    let late = task.schedule.due.filter(|_| task.is_late(today));
    let late = late.map(|due| Fact {
        is_late: true,
        ..fact(IconName::Calendar, relative_day(due, today))
    });
    let repeat = task.schedule.repeat.as_ref();
    let repeat = repeat.map(|repeat| fact(IconName::Repeat, describe_repeat(repeat)));
    let reminder = task.schedule.reminder.as_ref();
    let reminder =
        reminder.map(|reminder| fact(IconName::Bell, describe_reminder(reminder, today)));
    let source = fact(IconName::File, task.source_name().to_string());
    let facts = [late, repeat, reminder, Some(source)];
    facts.into_iter().flatten().collect()
}
