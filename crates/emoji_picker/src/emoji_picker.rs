//! A popover in which the user picks an emoji: a field that filters, those of the last times, and all
//! of them in groups.

mod drawn;

use std::ops::Range;

use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, Global, InteractiveElement, IntoElement, KeyBinding, ParentElement,
    Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, actions, div, prelude::FluentBuilder, uniform_list,
};
use language::tr;
use ui::{
    Button, ButtonVariant, ControlSize, Icon, IconName, Label, LabelSize, Scrollbar, SelectNext,
    SelectPrevious, TextField, TextFieldEvent, ThemeContext, Tone, Tooltip, rems_from_px, spoken,
};

use drawn::{icon, newest_here, title_name};

language::translations!();

actions!(
    emoji_picker,
    [
        /// Moves to the emoji in the row below.
        NextRow,
        /// Moves to the emoji in the row above.
        PreviousRow,
    ]
);

const CONTEXT: &str = "EmojiPicker";
const IN_FIELD: &str = "EmojiPicker > Editor";
const COLUMNS: usize = 9;
const CELL: f32 = 28.;
const CELL_RADIUS: f32 = 7.;
const EMOJI_SIZE: f32 = 21.;
/// Half a row more says that there are others below.
const ROWS_HEIGHT: f32 = 238.;
/// Keeps the scrollbar clear of the last column.
const SCROLLBAR_ROOM: f32 = 8.;
const RECENT: &str = "Recently Used";

#[derive(Default)]
struct HasKeys(bool);

impl Global for HasKeys {}

/// Binds the keys of the picker. Every crate with a picker calls it.
pub fn init(cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<HasKeys>().0, true) {
        return;
    }
    let context = Some(IN_FIELD);
    cx.bind_keys([
        KeyBinding::new("down", NextRow, context),
        KeyBinding::new("up", PreviousRow, context),
        KeyBinding::new("right", SelectNext, context),
        KeyBinding::new("left", SelectPrevious, context),
    ]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmojiPickerEvent {
    /// The user picked this one, and the popover closes.
    Picked(SharedString),
    /// One by chance. The popover stays open for another.
    Shuffled(SharedString),
    /// The user wants none.
    Removed,
}

#[derive(Clone)]
struct Cell {
    emoji: SharedString,
    name: SharedString,
}

#[derive(Clone)]
enum Row {
    Title(&'static str),
    Cells(Range<usize>),
}

/// A group, and the row of its title.
struct Section {
    title: &'static str,
    row: usize,
}

/// For a [`ui::Popover`], or [padded](Self::padded) for a dialog.
pub struct EmojiPicker {
    newest: emoji::Version,
    recent: Vec<SharedString>,
    has_emoji: bool,
    is_padded: bool,
    field: Entity<TextField>,
    /// What the cells are for. The field tells of a change only after it.
    query: String,
    cells: Vec<Cell>,
    rows: Vec<Row>,
    sections: Vec<Section>,
    selected: Option<usize>,
    /// Whether the arrow keys are in the grid, and no longer in the text of the field.
    is_in_grid: bool,
    scroll: UniformListScrollHandle,
    _field_events: Subscription,
}

impl EventEmitter<EmojiPickerEvent> for EmojiPicker {}
impl EventEmitter<DismissEvent> for EmojiPicker {}

impl EmojiPicker {
    /// `recent` are the emoji of the last times, the latest first. `has_emoji` offers to take away
    /// the one that is there.
    pub fn new(
        recent: Vec<SharedString>,
        has_emoji: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| {
            TextField::search(tr!("Filter emoji"), window, cx).placeholder(tr!("Filter…"))
        });
        let field_events = cx.subscribe(&field, |this, _, event, cx| match event {
            TextFieldEvent::Changed => this.filter(cx),
            TextFieldEvent::Submitted => this.pick_selected(cx),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        let mut picker = Self {
            newest: newest_here(window, cx),
            recent,
            has_emoji,
            is_padded: false,
            field,
            query: String::new(),
            cells: Vec::new(),
            rows: Vec::new(),
            sections: Vec::new(),
            selected: None,
            is_in_grid: false,
            scroll: UniformListScrollHandle::new(),
            _field_events: field_events,
        };
        picker.show_all();
        picker
    }

    /// Keeps it clear of the edges of a surface that has no padding.
    pub fn padded(mut self) -> Self {
        self.is_padded = true;
        self
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.field.read(cx).text(cx);
        if self.query == query {
            return;
        }
        self.is_in_grid = false;
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        if query.trim().is_empty() {
            self.show_all();
        } else {
            self.clear();
            let typed = emoji::parse_emoji(&query).map(|emoji| cell(emoji.to_owned().into()));
            match typed {
                Some(typed) => self.add_cells([typed]),
                None => self.add_cells(emoji::search(&query, self.newest).into_iter().map(cell_of)),
            }
            self.selected = (!self.cells.is_empty()).then_some(0);
        }
        self.query = query;
        cx.notify();
    }

    fn clear(&mut self) {
        self.cells.clear();
        self.rows.clear();
        self.sections.clear();
        self.selected = None;
    }

    fn show_all(&mut self) {
        self.clear();
        if !self.recent.is_empty() {
            let recent: Vec<_> = self.recent.iter().cloned().map(cell).collect();
            self.add_section(RECENT, recent);
        }
        for (title, emoji) in emoji::groups(self.newest) {
            self.add_section(title, emoji.into_iter().map(cell_of));
        }
    }

    fn add_section(&mut self, title: &'static str, cells: impl IntoIterator<Item = Cell>) {
        self.sections.push(Section {
            title,
            row: self.rows.len(),
        });
        self.rows.push(Row::Title(title));
        self.add_cells(cells);
    }

    fn add_cells(&mut self, cells: impl IntoIterator<Item = Cell>) {
        let start = self.cells.len();
        self.cells.extend(cells);
        let end = self.cells.len();
        let rows = (start..end).step_by(COLUMNS);
        self.rows
            .extend(rows.map(|first| Row::Cells(first..end.min(first + COLUMNS))));
    }

    fn row_of(&self, cell: usize) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|row| matches!(row, Row::Cells(cells) if cells.contains(&cell)))
    }

    fn select(&mut self, cell: usize, cx: &mut Context<Self>) {
        let Some(row) = self.row_of(cell) else {
            return;
        };
        self.selected = Some(cell);
        self.is_in_grid = true;
        // The first row of a group shows with its title.
        let title = row.checked_sub(1).filter(|above| self.is_title(*above));
        self.scroll
            .scroll_to_item(title.unwrap_or(row), ScrollStrategy::Nearest);
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn is_title(&self, row: usize) -> bool {
        matches!(self.rows.get(row), Some(Row::Title(_)))
    }

    /// Moves by one emoji, unless the keys are still in the text of the field.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let next = self.selected.filter(|_| self.is_in_grid);
        let Some(next) = next.and_then(|cell| cell.checked_add_signed(by)) else {
            if !self.is_in_grid {
                cx.propagate();
            }
            return;
        };
        self.select(next, cx);
    }

    fn step_row(&mut self, is_down: bool, cx: &mut Context<Self>) {
        let place = self.selected.and_then(|cell| {
            let row = self.row_of(cell)?;
            let Row::Cells(cells) = &self.rows[row] else {
                return None;
            };
            Some((row, cell - cells.start))
        });
        let Some((row, column)) = place else {
            if is_down && !self.cells.is_empty() {
                self.select(0, cx);
            }
            return;
        };
        let cells = |row: &Row| match row {
            Row::Cells(cells) => Some(cells.clone()),
            Row::Title(_) => None,
        };
        let next = if is_down {
            self.rows[row + 1..].iter().find_map(cells)
        } else {
            self.rows[..row].iter().rev().find_map(cells)
        };
        match next {
            Some(next) => self.select((next.start + column).min(next.end - 1), cx),
            None if !is_down => {
                self.is_in_grid = false;
                cx.notify();
            }
            None => {}
        }
    }

    fn pick_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(cell) = self.selected.and_then(|cell| self.cells.get(cell)) {
            Self::finish(EmojiPickerEvent::Picked(cell.emoji.clone()), cx);
        }
    }

    fn finish(event: EmojiPickerEvent, cx: &mut Context<Self>) {
        cx.emit(event);
        cx.emit(DismissEvent);
    }

    fn shuffle(&mut self, cx: &mut Context<Self>) {
        let all = emoji::all(self.newest);
        if let Some(emoji) = all.get(rand::random_range(0..all.len().max(1))) {
            self.has_emoji = true;
            cx.emit(EmojiPickerEvent::Shuffled(emoji.text.into()));
            cx.notify();
        }
    }

    fn go_to(&mut self, title: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.field.focus_handle(cx), cx);
        self.query.clear();
        self.field.update(cx, |field, cx| field.set_text("", cx));
        self.show_all();
        let mut sections = self.sections.iter();
        if let Some(section) = sections.find(|section| section.title == title) {
            self.scroll
                .scroll_to_item_strict(section.row, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn cell(&self, index: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let cell = self.cells.get(index)?;
        let colors = &cx.theme().colors;
        let hover = colors.fill_quiet;
        let is_selected = self.selected == Some(index);
        let picked = cell.emoji.clone();
        let element = div()
            .id(index)
            .size(rems_from_px(CELL))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(rems_from_px(CELL_RADIUS))
            .role(Role::Button)
            .aria_label(cell.name.clone())
            .hover(move |cell| cell.bg(hover))
            .when(is_selected, |cell| cell.bg(colors.fill_selected))
            .tooltip(Tooltip::new(cell.name.clone()).build())
            .on_click(cx.listener(move |_, _, _, cx| {
                Self::finish(EmojiPickerEvent::Picked(picked.clone()), cx);
            }))
            .child(Icon::emoji(cell.emoji.clone()).size(rems_from_px(EMOJI_SIZE)));
        Some(element.into_any_element())
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let row = div().h(rems_from_px(CELL)).flex();
        Some(match self.rows.get(index)? {
            Row::Title(title) => row
                .items_center()
                .pl(rems_from_px(6.))
                .child(
                    Label::new(title_name(title))
                        .size(LabelSize::Small)
                        .weight(FontWeight::MEDIUM)
                        .tone(Tone::Muted),
                )
                .into_any_element(),
            Row::Cells(cells) => row
                .children(cells.clone().filter_map(|index| self.cell(index, cx)))
                .into_any_element(),
        })
    }

    fn grid(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_empty = self.cells.is_empty();
        let rows = uniform_list(
            "emoji",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.filter_map(|index| this.row(index, cx)).collect()
            }),
        );
        let handle = self.scroll.0.borrow().base_handle.clone();
        div()
            .relative()
            .w(rems_from_px(CELL * COLUMNS as f32 + SCROLLBAR_ROOM))
            .h(rems_from_px(ROWS_HEIGHT))
            .child(rows.track_scroll(&self.scroll).size_full())
            .child(Scrollbar::new("emoji-scrollbar", handle))
            .when(is_empty, |grid| {
                let text = Label::new(tr!("No emoji found"))
                    .size(LabelSize::Small)
                    .tone(Tone::Muted);
                grid.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(text),
                )
            })
    }

    /// The group whose emoji are at the top.
    fn shown_section(&self, window: &Window) -> Option<&'static str> {
        let top = match self.scroll.0.borrow().deferred_scroll_to_item {
            Some(next) => next.item_index,
            None => {
                let offset = self.scroll.0.borrow().base_handle.offset().y;
                (-offset / rems_from_px(CELL).to_pixels(window.rem_size())).round() as usize
            }
        };
        let sections = self.sections.iter();
        let shown = sections.take_while(|section| section.row <= top).last();
        shown.map(|section| section.title)
    }

    fn bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let shown = self.shown_section(window);
        let recent = (!self.recent.is_empty()).then_some((RECENT, IconName::Clock));
        let groups = emoji::groups(self.newest).map(|(title, _)| (title, icon(title)));
        let button = |(title, icon): (&'static str, IconName)| {
            Button::icon_only(title, icon, title_name(title))
                .size(ControlSize::Mini)
                .pressed(shown == Some(title))
                .on_click(cx.listener(move |this, _, window, cx| this.go_to(title, window, cx)))
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .pt(rems_from_px(6.))
            .border_t_1()
            .border_color(cx.theme().colors.border)
            .children(recent.into_iter().chain(groups).map(button))
            .child(
                Button::icon_only("shuffle", IconName::Shuffle, tr!("Random Emoji"))
                    .size(ControlSize::Mini)
                    .on_click(cx.listener(|this, _, _, cx| this.shuffle(cx))),
            )
    }
}

fn cell(emoji: SharedString) -> Cell {
    let name = emoji::name(&emoji).map_or_else(|| emoji.clone(), SharedString::from);
    Cell { emoji, name }
}

fn cell_of(emoji: &emoji::Emoji) -> Cell {
    Cell {
        emoji: emoji.text.into(),
        name: emoji.name.into(),
    }
}

impl Focusable for EmojiPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for EmojiPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = self.selected.and_then(|cell| self.cells.get(cell));
        let words = words.map(|cell| cell.name.clone()).unwrap_or_default();
        let remove = self.has_emoji.then(|| {
            Button::new("remove", tr!("Remove"))
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|_, _, _, cx| {
                    Self::finish(EmojiPickerEvent::Removed, cx);
                }))
        });
        div()
            .id("emoji-picker")
            .key_context(CONTEXT)
            .role(Role::Group)
            .aria_label(tr!("Emoji"))
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .when(self.is_padded, |picker| {
                picker.px(rems_from_px(30.)).py(rems_from_px(20.))
            })
            .on_action(cx.listener(|this, _: &NextRow, _, cx| this.step_row(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousRow, _, cx| this.step_row(false, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(-1, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .child(div().flex_1().min_w_0().child(self.field.clone()))
                    .children(remove),
            )
            .child(self.grid(cx))
            .child(self.bar(window, cx))
            .child(spoken("words", words))
    }
}
