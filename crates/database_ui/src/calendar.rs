use std::{collections::HashMap, ops::RangeInclusive};

use date_picker::{Month, long_date};
use gpui::{
    AnyElement, App, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, list,
    prelude::FluentBuilder,
};
use language::tr;
use markdown::Date;
use properties::{
    PropertyMap, Value, ValueEdit,
    database::{IsoDay, RowId},
    value_list,
};
use property_ui::option_color;
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, ThemeContext, Tone, Tooltip,
    rems_from_px,
};
use vault::VaultPath;

use crate::{
    MoveRowDown, MoveRowUp, MoveToNextGroup, MoveToPreviousGroup,
    across::Across,
    card::{CardList, CardValues},
    cell::Step,
    open_database::{NewRow, Ready},
    page::{DatabasePage, PAGE_PADDING, page_item},
    row_drag::DraggedRow,
};

const LAST_WEEKDAY: u8 = 6;
const WEEK: i64 = 7;
const DAY_HEIGHT: f32 = 96.;
const LEAST_WIDTH: f32 = 480.;
const TRAY_WIDTH: f32 = 220.;
const MOST_ENTRIES: usize = 3;
const MORE_ENTRIES: usize = 20;
/// How many days without a place the keyboard goes over.
const MOST_SKIPPED: i64 = 60;

/// The month that shows, and where the keyboard is.
pub(crate) struct Calendar {
    /// The month that the user went to. Without one, it is the month of today.
    month: Option<Month>,
    /// How many entries the days have where the user asked for more.
    limits: HashMap<Date, usize>,
    undated: CardList,
    across: Across,
    weeks: ScrollHandle,
    target: Option<Place>,
    /// An entry that the keyboard moves to a day. The focus goes with it.
    moved: Option<(VaultPath, Date)>,
}

/// A place for the focus. On a day it is the button for a new note, then come the entries, and
/// then the button that shows more of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    Day(Date, usize),
    Undated(usize),
}

impl Default for Calendar {
    fn default() -> Self {
        Self {
            month: None,
            limits: HashMap::new(),
            undated: CardList::new(),
            across: Across::default(),
            weeks: ScrollHandle::new(),
            target: None,
            moved: None,
        }
    }
}

fn entries(ready: &Ready, day: Date) -> &[RowId] {
    let entries = ready.evaluation.days().get(&IsoDay::from(day));
    entries.map_or(&[], Vec::as_slice)
}

fn can_change_date(ready: &Ready) -> bool {
    let key = ready.database.date_key(ready.view());
    key.is_some_and(|key| !ready.database.is_read_only(key))
}

/// The color of the option that a note has, so that a month shows what is done.
fn accent(row: RowId, ready: &Ready, cx: &App) -> Option<Hsla> {
    let property = ready.database.accent(ready.view())?;
    let row = ready.database.row(row)?;
    let value = value_list(row.properties.get(property.key())).first()?;
    let option = property.definition()?.option(&value.to_text())?;
    Some(option_color(option.color, cx.theme()))
}

impl Calendar {
    fn month(&self, ready: &Ready) -> Month {
        let today = ready.database.environment().today;
        self.month.unwrap_or_else(|| Month::of(today))
    }

    fn has(&self, day: Date, ready: &Ready) -> bool {
        self.month(ready)
            .weeks()
            .iter()
            .any(|week| week.contains(&day))
    }

    fn shown_entries(&self, day: Date, ready: &Ready) -> usize {
        let limit = self.limits.get(&day).copied().unwrap_or(MOST_ENTRIES);
        entries(ready, day).len().min(limit)
    }

    /// The places of a day, if it has one.
    fn stops(&self, day: Date, ready: &Ready) -> Option<RangeInclusive<usize>> {
        let shown = self.shown_entries(day, ready);
        let has_more = entries(ready, day).len() > shown;
        let first = usize::from(!can_change_date(ready));
        let last = shown + usize::from(has_more);
        (first <= last).then_some(first..=last)
    }

    /// The next day with a place, so many days on or back each time.
    fn next_day(&self, day: Date, days: i64, ready: &Ready) -> Option<Date> {
        let mut later = (1..=MOST_SKIPPED).filter_map(|count| day.add_days(count * days));
        later.find(|day| self.stops(*day, ready).is_some())
    }

    /// Where the keyboard starts: today, or the first day of the month that has a place.
    fn first_place(&self, ready: &Ready) -> Option<Place> {
        let month = self.month(ready);
        let today = Some(ready.database.environment().today).filter(|today| month.has(*today));
        let days = month.weeks().into_iter().flatten();
        let days = days.filter(|day| month.has(*day));
        let day = today
            .into_iter()
            .chain(days)
            .find(|day| self.stops(*day, ready).is_some());
        match day {
            Some(day) => Some(Place::Day(day, 1)),
            None => (!self.undated.cards.is_empty()).then_some(Place::Undated(0)),
        }
    }

    /// The target, if it is on the screen, or the first place.
    fn target(&self, ready: &Ready) -> Option<Place> {
        let target = match self.target {
            Some(Place::Undated(line)) if line < self.undated.cards.len() => {
                return Some(Place::Undated(self.undated.in_sight(line)));
            }
            Some(place @ Place::Day(day, _)) if self.has(day, ready) => Some(place),
            _ => None,
        };
        let target = target.and_then(|place| self.within_day(place, ready));
        target.or_else(|| self.within_day(self.first_place(ready)?, ready))
    }

    fn within_day(&self, place: Place, ready: &Ready) -> Option<Place> {
        match place {
            Place::Day(day, index) => {
                let stops = self.stops(day, ready)?;
                Some(Place::Day(day, index.clamp(*stops.start(), *stops.end())))
            }
            Place::Undated(_) => Some(place),
        }
    }

    fn step(&self, place: Place, step: Step, ready: &Ready) -> Option<Place> {
        let (day, index) = match (place, step) {
            (Place::Day(day, index), _) => (day, index),
            (Place::Undated(line), Step::Up) => return Some(Place::Undated(line.checked_sub(1)?)),
            (Place::Undated(line), Step::Down) => {
                let is_there = line + 1 < self.undated.cards.len();
                return is_there.then_some(Place::Undated(line + 1));
            }
            (Place::Undated(_), Step::Left) => return self.first_place(ready),
            (Place::Undated(_), Step::Right) => return None,
        };
        let stops = self.stops(day, ready)?;
        match step {
            Step::Up if index > *stops.start() => Some(Place::Day(day, index - 1)),
            Step::Down if index < *stops.end() => Some(Place::Day(day, index + 1)),
            Step::Up => Some(Place::Day(self.next_day(day, -WEEK, ready)?, usize::MAX)),
            Step::Down => Some(Place::Day(self.next_day(day, WEEK, ready)?, 1)),
            Step::Left if day.weekday() == 0 => None,
            Step::Left => Some(Place::Day(self.next_day(day, -1, ready)?, index)),
            Step::Right if day.weekday() == LAST_WEEKDAY => {
                (!self.undated.cards.is_empty()).then_some(Place::Undated(0))
            }
            Step::Right => Some(Place::Day(self.next_day(day, 1, ready)?, index)),
        }
    }

    fn place_of(&self, row: RowId, ready: &Ready) -> Option<Place> {
        let days = ready.evaluation.days().iter();
        let mut places = days.filter_map(|(day, rows)| {
            let index = rows.iter().position(|other| *other == row)?;
            Some(Place::Day(day.date()?, index + 1))
        });
        places.next().or_else(|| {
            let line = self.undated.cards.iter().position(|other| *other == row)?;
            Some(Place::Undated(line))
        })
    }

    /// Goes to the month of the place and shows the entry, also when the day has many.
    fn show(&mut self, place: Place, ready: &Ready) {
        match place {
            Place::Undated(line) => {
                let line = line.min(self.undated.cards.len().saturating_sub(1));
                self.undated.show(line);
                self.target = Some(Place::Undated(line));
            }
            Place::Day(day, index) => {
                if !self.has(day, ready) {
                    self.month = Some(Month::of(day));
                }
                let weeks = self.month(ready).weeks();
                if let Some(week) = weeks.iter().position(|week| week.contains(&day)) {
                    self.weeks.scroll_to_item(week);
                }
                self.target = self.within_day(Place::Day(day, index), ready);
            }
        }
    }

    fn show_all_until(&mut self, place: Place) {
        if let Place::Day(day, index) = place
            && index > self.limits.get(&day).copied().unwrap_or(MOST_ENTRIES)
        {
            self.limits.insert(day, index);
        }
    }
}

impl DatabasePage {
    /// The calendar with the rows that it shows.
    fn with_calendar<R>(
        &mut self,
        cx: &App,
        act: impl FnOnce(&mut Calendar, &Ready) -> R,
    ) -> Option<R> {
        let ready = self.rows.read(cx).ready()?;
        Some(act(&mut self.calendar, ready))
    }

    pub(crate) fn lay_out_calendar(&mut self, cx: &App) {
        self.with_calendar(cx, |calendar, ready| {
            calendar.undated.follow(ready.evaluation.undated());
        });
    }

    pub(crate) fn has_days(&self, cx: &App) -> bool {
        self.ready(cx).is_some_and(|ready| {
            let has_date = ready.database.date_key(ready.view()).is_some();
            has_date && self.calendar.target(ready).is_some()
        })
    }

    fn go_to_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.with_calendar(cx, |calendar, ready| calendar.show(place, ready));
        self.calendar.moved = None;
        window.focus(&self.entry, cx);
        cx.notify();
    }

    pub(crate) fn enter_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.with_calendar(cx, |calendar, ready| calendar.first_place(ready));
        if let Some(place) = place.flatten() {
            self.go_to_place(place, window, cx);
        }
    }

    /// Goes to the month of a row. Says whether the view has it.
    pub(crate) fn show_entry(&mut self, row: &VaultPath, cx: &App) -> bool {
        let shown = self.with_calendar(cx, |calendar, ready| {
            let place = calendar.place_of(ready.database.id(row.as_str())?, ready)?;
            calendar.show_all_until(place);
            calendar.show(place, ready);
            Some(())
        });
        shown.flatten().is_some()
    }

    pub(crate) fn focus_entry(
        &mut self,
        row: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_entry(row, cx);
        window.focus(&self.entry, cx);
        cx.notify();
    }

    /// The new date comes back from the note, and with it the place of the entry.
    pub(crate) fn follow_moved_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, day)) = self.calendar.moved.take() else {
            return;
        };
        let is_there = self.ready(cx).is_some_and(|ready| {
            let row = ready.database.id(row.as_str());
            row.is_some_and(|row| entries(ready, day).contains(&row))
        });
        match is_there {
            true => self.focus_entry(&row, window, cx),
            false => self.calendar.moved = Some((row, day)),
        }
    }

    fn move_by_days(&mut self, row: &VaultPath, day: Date, days: i64, cx: &mut Context<Self>) {
        if let Some(day) = day.add_days(days) {
            self.calendar.moved = Some((row.clone(), day));
            self.move_to_day(row, Some(day), cx);
        }
    }

    /// Changes the date of a note, or takes it away.
    fn move_to_day(&self, row: &VaultPath, day: Option<Date>, cx: &mut App) {
        let edit = self.ready(cx).and_then(|ready| {
            let key = ready.database.date_key(ready.view())?;
            let id = ready.database.id(row.as_str())?;
            let property = ready.database.property(key)?.clone();
            let value = day.map(|day| ready.database.value_on_day(id, key, day));
            Some((property, value.unwrap_or(Value::Null)))
        });
        if let Some((property, value)) = edit {
            self.change_value(row.clone(), property, ValueEdit::Set(value), cx);
        }
    }

    fn show_month(&mut self, month: Option<Month>, cx: &mut Context<Self>) {
        self.calendar.month = month;
        self.calendar.target = None;
        cx.notify();
    }

    pub(crate) fn calendar_view(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let target = self.with_calendar(cx, |calendar, ready| calendar.target(ready))?;
        self.calendar.target = target;
        let ready = self.ready(cx)?;
        if ready.database.date_key(ready.view()).is_none() {
            let title = tr!("Calendar needs a date property");
            let text = tr!("Add a date property such as Due to a note of this folder.");
            return Some(self.missing_property(title, text).into_any_element());
        }
        let month = self.calendar.month(ready);
        let weeks = month.weeks().into_iter().map(|week| {
            let days = week.into_iter();
            let days = days.map(|day| self.day(day, month.has(day), ready, window, cx));
            div()
                .flex()
                .flex_none()
                .min_h(rems_from_px(DAY_HEIGHT))
                .children(days.collect::<Vec<_>>())
        });
        let weeks: Vec<_> = weeks.collect();
        let theme = cx.theme();
        let weekdays = (1..=7).map(|day| {
            let name = Label::new(language::short_weekday(day))
                .size(LabelSize::Small)
                .tone(Tone::Muted);
            div()
                .flex_1()
                .px(rems_from_px(10.))
                .py(rems_from_px(6.))
                .child(name)
        });
        let grid = div()
            .min_h_0()
            .flex()
            .flex_col()
            .border_1()
            .border_color(theme.colors.border_subtle)
            .rounded(rems_from_px(14.))
            .overflow_hidden()
            .child(div().flex().flex_none().children(weekdays))
            .child(
                div()
                    .id("weeks")
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.calendar.weeks)
                    .children(weeks),
            );
        let main = div()
            .flex_1()
            .min_w(rems_from_px(LEAST_WIDTH))
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(self.month_bar(month, cx))
            .child(grid);
        let across = &self.calendar.across;
        let area = across
            .area("calendar")
            .flex()
            .gap(rems_from_px(16.))
            .px(rems_from_px(PAGE_PADDING))
            .pt(rems_from_px(4.))
            .pb(rems_from_px(16.))
            .child(main)
            .children(self.tray(ready, cx));
        Some(across.view(area).into_any_element())
    }

    fn month_bar(&self, month: Month, cx: &Context<Self>) -> impl IntoElement + use<> {
        let step = |id, icon, label, months| {
            Button::icon_only(id, icon, label)
                .size(ControlSize::Small)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(month) = month.after(months) {
                        this.show_month(Some(month), cx);
                    }
                }))
        };
        let today = Button::new("today", tr!("Today"))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, _, cx| this.show_month(None, cx)));
        let title = div()
            .debug_selector(|| "month".to_owned())
            .text_size(rems_from_px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .mr(rems_from_px(6.))
            .child(month.title());
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(rems_from_px(28.))
            .gap(rems_from_px(4.))
            .child(title)
            .child(step(
                "previous-month",
                IconName::ChevronLeft,
                tr!("Previous Month"),
                -1,
            ))
            .child(step(
                "next-month",
                IconName::ChevronRight,
                tr!("Next Month"),
                1,
            ))
            .child(today)
    }

    fn day(
        &self,
        day: Date,
        is_in_month: bool,
        ready: &Ready,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (accent, border) = (theme.colors.accent, theme.colors.border_subtle);
        let can_change = can_change_date(ready);
        let group = SharedString::from(format!("day-{day}"));
        let all = entries(ready, day);
        let shown = self.calendar.shown_entries(day, ready);
        let rows = all.iter().take(shown).enumerate();
        let rows = rows.filter_map(|(index, row)| self.entry_line(day, index + 1, *row, ready, cx));
        let rows: Vec<_> = rows.collect();
        let more = (all.len() > shown).then(|| self.more_line(day, shown, all.len(), cx));
        let is_today = day == ready.database.environment().today;
        let number = div()
            .flex()
            .items_center()
            .justify_center()
            .min_w(rems_from_px(22.))
            .h(rems_from_px(22.))
            .px(rems_from_px(4.))
            .rounded(rems_from_px(11.))
            .text_size(rems_from_px(12.))
            .text_color(match is_in_month {
                true => theme.colors.text_secondary,
                false => theme.colors.text_disabled,
            })
            .when(is_today, |number| {
                number.bg(accent).text_color(theme.colors.text_on_accent)
            })
            .child(day.day().to_string());
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .h(rems_from_px(24.))
            .child(number)
            .children(can_change.then(|| self.new_on_day(day, group.clone(), window, cx)));
        div()
            .id(group.clone())
            .group(group)
            .aria_label(long_date(day))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(rems_from_px(2.))
            .px(rems_from_px(4.))
            .py(rems_from_px(4.))
            .border_t_1()
            .border_color(border)
            .when(day.weekday() != LAST_WEEKDAY, Styled::border_r_1)
            .can_drop(move |_, _, _| can_change)
            .drag_over::<DraggedRow>(move |style, _, _, _| style.bg(accent.opacity(0.12)))
            .on_drop(cx.listener(move |this, dragged: &DraggedRow, _, cx| {
                this.move_to_day(&dragged.path, Some(day), cx);
            }))
            .child(head)
            .children(rows)
            .children(more)
    }

    fn place(&self, place: Place, cx: &Context<Self>) -> gpui::Div {
        let go = move |page: &mut Self, step, window: &mut Window, cx: &mut Context<Self>| {
            let next = page.with_calendar(cx, |calendar, ready| calendar.step(place, step, ready));
            if let Some(next) = next.flatten() {
                page.go_to_place(next, window, cx);
            }
        };
        self.cell(self.calendar.target == Some(place), go, cx)
    }

    /// The button shows when the mouse is over the day or the keyboard is on it.
    fn new_on_day(
        &self,
        day: Date,
        group: SharedString,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let place = Place::Day(day, 0);
        let is_here = self.calendar.target == Some(place) && self.has_focus(window, cx);
        let label = tr!("New Note on {day}", day = long_date(day));
        let button = Button::icon_only(
            SharedString::from(format!("new-{day}")),
            IconName::Plus,
            label,
        )
        .size(ControlSize::Mini)
        .tooltip(Tooltip::new(tr!("New")))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.add_on_day(day, window, cx);
        }));
        let button = div()
            .when(!is_here, |button| {
                button
                    .opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
            })
            .child(button);
        self.place(place, cx).child(button)
    }

    fn add_on_day(&mut self, day: Date, window: &Window, cx: &mut Context<Self>) {
        let key = self.ready(cx).and_then(|ready| {
            let key = ready.database.date_key(ready.view())?;
            Some(key.to_owned())
        });
        if let Some(key) = key {
            let mut properties = PropertyMap::default();
            properties.set(key.as_str(), Value::String(day.to_string()));
            let new = NewRow {
                properties,
                ..NewRow::default()
            };
            self.add_row(new, window, cx);
        }
    }

    fn entry_line(
        &self,
        day: Date,
        index: usize,
        row: RowId,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let path = ready.path(row)?;
        if let Some(field) = self.name_field(&path) {
            return Some(div().child(field));
        }
        let title = SharedString::from(live_index::title(&path).to_owned());
        let color = accent(row, ready, cx).unwrap_or(cx.theme().colors.text_disabled);
        let bar = div()
            .flex_none()
            .w(rems_from_px(3.))
            .h(rems_from_px(12.))
            .rounded(rems_from_px(2.))
            .bg(color);
        let text = div()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().colors.text)
            .child(title.clone());
        let face = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .child(bar)
            .child(text);
        let id = SharedString::from(format!("{day}/{path}"));
        let opened = path.clone();
        let button = Button::content(id.clone(), title, face)
            .size(ControlSize::Mini)
            .on_click(cx.listener(move |this, click, window, cx| {
                this.click_row(&opened, click, window, cx);
            }));
        let can_change = can_change_date(ready);
        let undated = path.clone();
        let more = move |menu: ui::Menu, page: &gpui::WeakEntity<Self>| {
            let row = undated.clone();
            let clear = page_item(tr!("Remove Date"), page, move |page, _, cx| {
                page.move_to_day(&row, None, cx);
            });
            match can_change {
                true => menu.separator().item(clear),
                false => menu,
            }
        };
        let colors = &cx.theme().colors;
        let outline = match self.is_peeked(&path) {
            true => colors.accent,
            false => gpui::transparent_black(),
        };
        let entry = div()
            .rounded(rems_from_px(8.))
            .border_1()
            .border_color(outline)
            .bg(colors.fill_quiet)
            .child(button);
        let line = self.note_place(id, &path, can_change.then_some(None), entry, more, cx);
        let place = self.place(Place::Day(day, index), cx).w_full().min_w_0();
        if !can_change {
            return Some(place.child(line));
        }
        let [up, down, back, on] = [(); 4].map(|()| path.clone());
        let line = line
            .on_action(cx.listener(move |this, _: &MoveRowUp, _, cx| {
                this.move_by_days(&up, day, -WEEK, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveRowDown, _, cx| {
                this.move_by_days(&down, day, WEEK, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveToPreviousGroup, _, cx| {
                this.move_by_days(&back, day, -1, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveToNextGroup, _, cx| {
                this.move_by_days(&on, day, 1, cx);
            }));
        Some(place.child(line))
    }

    fn more_line(
        &self,
        day: Date,
        shown: usize,
        all: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let label = tr!("{count} more", count = all - shown);
        let button = Button::new(SharedString::from(format!("more-{day}")), label)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.calendar.limits.insert(day, shown + MORE_ENTRIES);
                this.go_to_place(Place::Day(day, shown + 1), window, cx);
            }));
        self.place(Place::Day(day, shown + 1), cx)
            .flex()
            .child(button)
    }

    /// The notes without a date, from where they can go to a day.
    fn tray(&self, ready: &Ready, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let count = self.calendar.undated.cards.len();
        if count == 0 {
            return None;
        }
        let can_change = can_change_date(ready);
        let accent = cx.theme().colors.accent;
        let title = Label::new(tr!("No date · {count}")).tone(Tone::Secondary);
        let lines = cx.processor(|page: &mut Self, line, _, cx| page.undated_line(line, cx));
        let list = list(self.calendar.undated.list.clone(), lines);
        Some(
            div()
                .id("undated")
                .aria_label(tr!("Notes without a date"))
                .flex_none()
                .w(rems_from_px(TRAY_WIDTH))
                .flex()
                .flex_col()
                .gap(rems_from_px(8.))
                .rounded(rems_from_px(12.))
                .can_drop(move |_, _, _| can_change)
                .drag_over::<DraggedRow>(move |style, _, _, _| style.bg(accent.opacity(0.12)))
                .on_drop(cx.listener(|this, dragged: &DraggedRow, _, cx| {
                    this.move_to_day(&dragged.path, None, cx);
                }))
                .child(
                    div()
                        .h(rems_from_px(24.))
                        .flex()
                        .items_center()
                        .child(title),
                )
                .child(list.flex_1().min_h_0()),
        )
    }

    fn undated_line(&self, line: usize, cx: &Context<Self>) -> AnyElement {
        let place = self
            .place(Place::Undated(line), cx)
            .w_full()
            .pb(rems_from_px(8.));
        let card = self.ready(cx).and_then(|ready| {
            let path = ready.path(*self.calendar.undated.cards.get(line)?)?;
            let id = SharedString::from(format!("undated/{path}"));
            let values = CardValues {
                hidden: ready.database.date_key(ready.view()),
                most: 2,
            };
            let card = self.note_card(id.clone(), &path, values, ready, cx);
            let can_change = can_change_date(ready);
            let (today, dated) = (ready.database.environment().today, path.clone());
            let more = move |menu: ui::Menu, page: &gpui::WeakEntity<Self>| {
                let row = dated.clone();
                let set = page_item(tr!("Set Date to Today"), page, move |page, _, cx| {
                    page.move_to_day(&row, Some(today), cx);
                });
                match can_change {
                    true => menu.separator().item(set),
                    false => menu,
                }
            };
            Some(self.note_place(id, &path, can_change.then_some(None), card, more, cx))
        });
        place.children(card).into_any_element()
    }
}
