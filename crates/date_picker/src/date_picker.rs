//! A month in which the user picks a day, with the mouse or the arrow keys.

mod date_editor;
mod month;

use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, Global, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, Role, StatefulInteractiveElement, Styled,
    Window, actions, div, prelude::FluentBuilder,
};
use language::tr;
use markdown::Date;
use ui::{
    Button, ButtonVariant, Confirm, ControlSize, IconName, Label, LabelSize, SelectNext,
    SelectPrevious, ThemeContext, Tone, rems_from_px,
};

pub use date_editor::DateEditor;
pub use month::{Month, day_title, long_date, today};

language::translations!();

actions!(
    date_picker,
    [
        /// Moves to the same day of the next week.
        NextWeek,
        /// Moves to the same day of the week before.
        PreviousWeek,
        /// Moves to the same day of the next month.
        NextMonth,
        /// Moves to the same day of the month before.
        PreviousMonth,
    ]
);

const CONTEXT: &str = "DatePicker";
const DAY_SIZE: f32 = 28.;
const DAY_RADIUS: f32 = 8.;
const BLOCK_RADIUS: f32 = 14.;

#[derive(Default)]
struct HasKeys(bool);

impl Global for HasKeys {}

/// Binds the keys of the picker. Every crate with a picker calls it.
pub fn init(cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<HasKeys>().0, true) {
        return;
    }
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("right", SelectNext, context),
        KeyBinding::new("left", SelectPrevious, context),
        KeyBinding::new("down", NextWeek, context),
        KeyBinding::new("up", PreviousWeek, context),
        KeyBinding::new("pagedown", NextMonth, context),
        KeyBinding::new("pageup", PreviousMonth, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("space", Confirm, context),
    ]);
}

/// The user picked this day. The popover around the picker closes.
pub struct DatePicked(pub Date);

/// One month, for a [`ui::Popover`] or as a part of a page.
pub struct DatePicker {
    selected: Option<Date>,
    today: Date,
    /// The day that the arrow keys are at. Its month shows.
    current: Date,
    is_inline: bool,
    focus: FocusHandle,
}

impl EventEmitter<DatePicked> for DatePicker {}
impl EventEmitter<DismissEvent> for DatePicker {}

impl DatePicker {
    /// Shows the month of the selected day, or this month.
    pub fn new(selected: Option<Date>, today: Date, cx: &mut Context<Self>) -> Self {
        Self {
            selected,
            today,
            current: selected.unwrap_or(today),
            is_inline: false,
            focus: cx.focus_handle(),
        }
    }

    /// Makes the month as wide as its place in a page, with the days on a block.
    pub fn inline(mut self) -> Self {
        self.is_inline = true;
        self
    }

    /// Shows another day as the selected one, in its month.
    pub fn select(&mut self, selected: Option<Date>, today: Date, cx: &mut Context<Self>) {
        self.selected = selected;
        self.today = today;
        self.current = selected.unwrap_or(today);
        cx.notify();
    }

    pub fn month(&self) -> Month {
        Month::of(self.current)
    }

    fn move_to(&mut self, day: Option<Date>, cx: &mut Context<Self>) {
        if let Some(day) = day {
            self.current = day;
            cx.notify();
        }
    }

    fn move_by_days(&mut self, days: i64, cx: &mut Context<Self>) {
        self.move_to(self.current.add_days(days), cx);
    }

    fn move_by_months(&mut self, months: i64, cx: &mut Context<Self>) {
        self.move_to(self.current.add_months(months, self.current.day()), cx);
    }

    fn pick(day: Date, cx: &mut Context<Self>) {
        cx.emit(DatePicked(day));
        cx.emit(DismissEvent);
    }

    fn render_title(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let step = |id, label, icon, months| {
            Button::icon_only(id, icon, label)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .on_click(cx.listener(move |this, _, _, cx| this.move_by_months(months, cx)))
        };
        let title = Label::new(self.month().title());
        div()
            .flex()
            .items_center()
            .when(!self.is_inline, |title| title.pl(rems_from_px(6.)))
            .child(div().flex_1().child(match self.is_inline {
                true => title.size(LabelSize::Small).tone(Tone::Muted),
                false => title,
            }))
            .child(step(
                "previous-month",
                tr!("Previous Month"),
                IconName::ChevronLeft,
                -1,
            ))
            .child(step(
                "next-month",
                tr!("Next Month"),
                IconName::ChevronRight,
                1,
            ))
    }

    fn render_day(
        &self,
        day: Date,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = &cx.theme().colors;
        let is_selected = self.selected == Some(day);
        let is_current = self.current == day
            && self.focus.is_focused(window)
            && window.last_input_was_keyboard();
        let text = match () {
            () if is_selected => colors.text_on_accent,
            () if !self.month().has(day) => colors.text_disabled,
            () if self.today == day => colors.accent_text,
            () => colors.text,
        };
        let hover = colors.fill_quiet;
        div()
            .id(day.to_string())
            .debug_selector(|| format!("day-{day}"))
            .flex()
            .items_center()
            .justify_center()
            .flex_1()
            .min_w(rems_from_px(DAY_SIZE))
            .h(rems_from_px(DAY_SIZE))
            .rounded(rems_from_px(DAY_RADIUS))
            .border_2()
            .border_color(gpui::transparent_black())
            .text_color(text)
            .role(Role::Button)
            .aria_label(long_date(day))
            .aria_selected(is_selected)
            .when(is_selected, |element| element.bg(colors.accent))
            .when(!is_selected, |element| {
                element.hover(move |style| style.bg(hover))
            })
            .when(is_current, |element| {
                element.border_color(colors.border_focus)
            })
            .on_click(cx.listener(move |_, _, _, cx| Self::pick(day, cx)))
            .child(day.day().to_string())
    }
}

impl Focusable for DatePicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DatePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = || div().flex();
        let weekdays = row().gap(rems_from_px(2.)).children((1..=7).map(|day| {
            let name = language::weekday(day).as_str();
            let name = Label::new(name.chars().take(1).collect::<String>())
                .size(LabelSize::Small)
                .tone(Tone::Muted);
            div()
                .flex()
                .justify_center()
                .flex_1()
                .min_w(rems_from_px(DAY_SIZE))
                .py(rems_from_px(4.))
                .child(name)
        }));
        let weeks = self.month().weeks().into_iter().map(|week| {
            let days = week.into_iter().map(|day| self.render_day(day, window, cx));
            row().gap(rems_from_px(2.)).children(days)
        });
        let weeks: Vec<_> = weeks.collect();
        let days = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(2.))
            .child(weekdays)
            .children(weeks);
        let days = match self.is_inline {
            false => days,
            true => days
                .p(rems_from_px(8.))
                .rounded(rems_from_px(BLOCK_RADIUS))
                .bg(cx.theme().colors.background_secondary),
        };
        div()
            .id("date-picker")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .role(Role::Group)
            .aria_label(self.month().title())
            .flex()
            .flex_col()
            .gap(rems_from_px(4.))
            .when(!self.is_inline, |picker| picker.p(rems_from_px(8.)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by_days(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_by_days(-1, cx)))
            .on_action(cx.listener(|this, _: &NextWeek, _, cx| this.move_by_days(7, cx)))
            .on_action(cx.listener(|this, _: &PreviousWeek, _, cx| this.move_by_days(-7, cx)))
            .on_action(cx.listener(|this, _: &NextMonth, _, cx| this.move_by_months(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousMonth, _, cx| this.move_by_months(-1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| Self::pick(this.current, cx)))
            .child(self.render_title(cx))
            .child(days)
    }
}
