//! A list in a sidebar or a page: titles and rows, moved through with the keyboard. Only the rows
//! on the screen are made, so its length does not matter.

mod filtered_list;
mod reorder;

use std::ops::Range;

pub use filtered_list::{FilterChanged, FilteredList};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Global,
    InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement, Pixels, Rems, Render,
    RenderOnce, Role, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, actions, div, prelude::FluentBuilder, uniform_list,
};
use ui::{
    Collapse, Confirm, Expand, IconSize, Label, LabelSize, ListRow, Scrollbar, SelectFirst,
    SelectLast, SelectNext, SelectPrevious, ThemeContext, Tone, TreeArrow, rems_from_px,
};

actions!(
    row_list,
    [
        /// Checks or unchecks the selected row.
        ToggleRow,
        /// Takes the selected row out of its list.
        RemoveRow,
        /// Moves the selected row up in a list that the user orders.
        MoveRowUp,
        /// Moves the selected row down in a list that the user orders.
        MoveRowDown,
        /// Leaves the list for the note.
        LeaveList,
    ]
);

const CONTEXT: &str = "RowList";
const CHEVRON_WIDTH: Rems = rems_from_px(16.);

#[derive(Default)]
struct HasKeys(bool);

impl Global for HasKeys {}

/// Binds the keys of the lists. Every crate with a list calls it.
pub fn init(cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<HasKeys>().0, true) {
        return;
    }
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("home", SelectFirst, context),
        KeyBinding::new("end", SelectLast, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("space", ToggleRow, context),
        KeyBinding::new("backspace", RemoveRow, context),
        KeyBinding::new("delete", RemoveRow, context),
        KeyBinding::new("right", Expand, context),
        KeyBinding::new("left", Collapse, context),
        KeyBinding::new("alt-up", MoveRowUp, context),
        KeyBinding::new("alt-down", MoveRowDown, context),
        KeyBinding::new("escape", LeaveList, context),
        KeyBinding::new("down", SelectNext, Some(filtered_list::IN_FIELD)),
    ]);
}

/// What a [`RowList`] shows at one place.
pub trait Row: Clone + PartialEq + 'static {
    type Key: PartialEq + 'static;

    /// What stays the same while the text of the row changes. `None` for a title, which cannot be
    /// selected.
    fn key(&self) -> Option<Self::Key>;

    fn view(&self, place: RowPlace<Self>, window: &mut Window, cx: &mut App) -> AnyElement;

    /// What follows the pointer while the user drags the row.
    fn label(&self) -> SharedString {
        SharedString::default()
    }
}

/// Where a row is when it draws itself.
pub struct RowPlace<R: Row> {
    pub index: usize,
    pub is_selected: bool,
    pub list: Entity<RowList<R>>,
}

impl<R: Row> RowPlace<R> {
    /// Selects the row, and opens it with a click.
    pub fn list_row(&self, label: impl Into<SharedString>) -> ListRow {
        let (list, index) = (self.list.clone(), self.index);
        ListRow::new(index, label)
            .selected(self.is_selected)
            .on_click(move |_, window, cx| {
                list.update(cx, |list, cx| list.open(index, window, cx));
            })
    }

    /// The arrow of a row that can hold others, which shows or hides them. `None` keeps its place for
    /// one that holds none.
    pub fn chevron(&self, is_expanded: Option<bool>, cx: &App) -> impl IntoElement + use<R> {
        let color = cx.theme().colors.text_muted;
        let icon =
            is_expanded.map(|is_expanded| TreeArrow::new(is_expanded, IconSize::Disclosure, color));
        let (list, index) = (self.list.clone(), self.index);
        div()
            .id("toggle")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(CHEVRON_WIDTH)
            .h_full()
            .children(icon)
            .when(is_expanded.is_some(), |chevron| {
                chevron.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    list.update(cx, |list, cx| {
                        list.emit_row(index, RowListEvent::Toggled, cx)
                    });
                })
            })
    }

    /// Selects the row, for a list that shows more about the selected one.
    pub fn select(&self, window: &mut Window, cx: &mut App) {
        self.list
            .update(cx, |list, cx| list.move_to(Some(self.index), window, cx));
    }

    /// For a control in the row.
    pub fn emit(&self, event: impl Fn(R) -> RowListEvent<R>, cx: &mut App) {
        self.list
            .update(cx, |list, cx| list.emit_row(self.index, event, cx));
    }
}

pub enum RowListEvent<R> {
    Opened(R),
    Toggled(R),
    Removed(R),
    /// The user wants to see what is below the row, or to hide it.
    Expanded(R),
    Collapsed(R),
    /// The user puts the row at this place, counted without it.
    Reordered(R, usize),
    /// The user pressed `escape`.
    Left,
}

pub struct RowList<R: Row> {
    label: SharedString,
    rows: Vec<R>,
    empty_text: SharedString,
    has_details: bool,
    row_height: Option<Pixels>,
    /// The rows that the last frame made.
    shown: Range<usize>,
    is_beside_content: bool,
    is_ordered: bool,
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl<R: Row> EventEmitter<RowListEvent<R>> for RowList<R> {}

impl<R: Row> RowList<R> {
    /// `label` names the list to assistive technology.
    pub fn new(label: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            label: label.into(),
            rows: Vec::new(),
            empty_text: SharedString::default(),
            has_details: false,
            row_height: None,
            shown: 0..0,
            is_beside_content: false,
            is_ordered: false,
            selected: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Its rows have a second line, [`ListRow::detail`]. Every row then has that height.
    pub fn with_details(mut self) -> Self {
        self.has_details = true;
        self
    }

    /// Its rows are no [`ListRow`] and have this height.
    pub fn with_row_height(mut self, height: Pixels) -> Self {
        self.row_height = Some(height);
        self
    }

    /// Something beside the list shows the selected row, so the row stays marked without the focus.
    pub fn beside_content(mut self) -> Self {
        self.is_beside_content = true;
        self
    }

    /// Whether the user can move rows, with the mouse or with `alt` and an arrow.
    pub fn set_ordered(&mut self, is_ordered: bool, cx: &mut Context<Self>) {
        if self.is_ordered != is_ordered {
            self.is_ordered = is_ordered;
            cx.notify();
        }
    }

    pub fn rows(&self) -> &[R] {
        &self.rows
    }

    /// The rows on the screen, once the list has its place in the frame.
    pub fn shown(&self) -> Range<usize> {
        self.shown.clone()
    }

    /// The selected row stays selected when it is still there. `empty_text` shows when there are
    /// no rows.
    pub fn set_rows(
        &mut self,
        rows: Vec<R>,
        empty_text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let empty_text = empty_text.into();
        if self.rows == rows && self.empty_text == empty_text {
            return;
        }
        let old = self.selected.take();
        let key = old.and_then(|index| self.rows.get(index)?.key());
        self.rows = rows;
        self.empty_text = empty_text;
        self.selected = key.and_then(|key| self.position(&key)).or_else(|| {
            let last = self.rows.len().checked_sub(1)?;
            let old = old?.min(last);
            self.next_row(old..self.rows.len())
                .or_else(|| self.previous_row(old))
        });
        cx.notify();
    }

    pub fn selected(&self) -> Option<&R> {
        self.rows.get(self.selected?)
    }

    pub fn select_key(&mut self, key: &R::Key, cx: &mut Context<Self>) {
        self.select(self.position(key), cx);
    }

    /// Shows a row without selecting it.
    pub fn reveal(&mut self, key: &R::Key) {
        if let Some(index) = self.position(key) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    fn position(&self, key: &R::Key) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|row| row.key().as_ref() == Some(key))
    }

    fn next_row(&self, mut range: Range<usize>) -> Option<usize> {
        range.find(|index| self.rows[*index].key().is_some())
    }

    fn previous_row(&self, end: usize) -> Option<usize> {
        let mut before = (0..end).rev();
        before.find(|index| self.rows[*index].key().is_some())
    }

    fn select(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(index) = index else {
            return;
        };
        self.selected = Some(index);
        let shown = if self.previous_row(index).is_none() {
            0
        } else {
            index
        };
        self.scroll.scroll_to_item(shown, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn move_to(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.select(index, cx);
    }

    fn select_next(&mut self, _: &SelectNext, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.selected.map_or(0, |selected| selected + 1);
        self.move_to(self.next_row(start..self.rows.len()), window, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.selected.unwrap_or(self.rows.len());
        self.move_to(self.previous_row(end), window, cx);
    }

    fn select_first(&mut self, _: &SelectFirst, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.next_row(0..self.rows.len()), window, cx);
    }

    fn select_last(&mut self, _: &SelectLast, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.previous_row(self.rows.len()), window, cx);
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Some(index), window, cx);
        self.emit_selected(RowListEvent::Opened, cx);
    }

    fn emit_selected(&self, event: impl Fn(R) -> RowListEvent<R>, cx: &mut Context<Self>) {
        if let Some(selected) = self.selected {
            self.emit_row(selected, event, cx);
        }
    }

    fn emit_row(&self, index: usize, event: impl Fn(R) -> RowListEvent<R>, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(index) {
            cx.emit(event(row.clone()));
        }
    }

    /// Selects the first row and takes the focus.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_first(&SelectFirst, window, cx);
    }

    fn open_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(first) = self.next_row(0..self.rows.len()) {
            self.open(first, window, cx);
        }
    }

    fn views(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.shown = range.clone();
        let height = self
            .row_height
            .unwrap_or_else(|| ListRow::height(self.has_details, cx));
        let shows_selection = self.is_beside_content || self.focus.contains_focused(window, cx);
        let list = cx.entity();
        let rows = range.filter_map(|index| {
            let row = self.rows.get(index)?.clone();
            let place = RowPlace {
                index,
                is_selected: shows_selection && self.selected == Some(index),
                list: list.clone(),
            };
            Some((row, place))
        });
        let rows: Vec<_> = rows.collect();
        let views = rows.into_iter().map(|(row, place)| {
            let index = place.index;
            let is_ordered = self.is_ordered && row.key().is_some();
            let label = row.label();
            let view = row.view(place, window, cx);
            let area = div()
                .id(("row", index))
                .h(height)
                .w_full()
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        if this.rows.get(index).is_some_and(|row| row.key().is_some()) {
                            this.move_to(Some(index), window, cx);
                        }
                    }),
                )
                .child(view);
            match is_ordered {
                true => Self::movable(area, index, label, cx).into_any_element(),
                false => area.into_any_element(),
            }
        });
        views.collect()
    }
}

impl<R: Row> Focusable for RowList<R> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<R: Row> Render for RowList<R> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = self.scroll.0.borrow().base_handle.clone();
        let is_empty = self.rows.is_empty();
        div()
            .id("row-list")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .role(Role::List)
            .aria_label(self.label.clone())
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                this.emit_selected(RowListEvent::Opened, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleRow, _, cx| {
                this.emit_selected(RowListEvent::Toggled, cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveRow, _, cx| {
                this.emit_selected(RowListEvent::Removed, cx);
            }))
            .on_action(cx.listener(|this, _: &Expand, _, cx| {
                this.emit_selected(RowListEvent::Expanded, cx);
            }))
            .on_action(cx.listener(|this, _: &Collapse, _, cx| {
                this.emit_selected(RowListEvent::Collapsed, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveRowUp, _, cx| this.shift(-1, cx)))
            .on_action(cx.listener(|this, _: &MoveRowDown, _, cx| this.shift(1, cx)))
            .on_action(cx.listener(|_, _: &LeaveList, _, cx| cx.emit(RowListEvent::Left)))
            .relative()
            .size_full()
            .when(is_empty, |list| {
                list.child(EmptyText(self.empty_text.clone()))
            })
            .when(!is_empty, |list| {
                list.child(
                    uniform_list("rows", self.rows.len(), cx.processor(Self::views))
                        .track_scroll(&self.scroll)
                        .size_full(),
                )
                .child(Scrollbar::new("scrollbar", scroll))
            })
    }
}

/// What stands where a list has nothing to show.
#[derive(IntoElement)]
pub struct EmptyText(pub SharedString);

impl RenderOnce for EmptyText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .px(rems_from_px(10.))
            .py(rems_from_px(6.))
            .text_size(cx.theme().metrics.font_size)
            .text_color(Tone::Muted.color(cx.theme()))
            .child(self.0)
    }
}

/// The title of a part of a list, with a count at its end.
#[derive(IntoElement)]
pub struct RowTitle {
    title: SharedString,
    count: Option<usize>,
}

impl RowTitle {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            count: None,
        }
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }
}

const SPACE_BELOW_TITLE: Rems = rems_from_px(4.);

impl RenderOnce for RowTitle {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let quiet = |text: SharedString| Label::new(text).size(LabelSize::Small).tone(Tone::Muted);
        div()
            .id(self.title.clone())
            .size_full()
            .flex()
            .items_end()
            .gap(rems_from_px(8.))
            .px(rems_from_px(10.))
            .pb(SPACE_BELOW_TITLE)
            .role(Role::Heading)
            .aria_label(self.title.clone())
            .child(quiet(self.title).weight(FontWeight::MEDIUM))
            .children(self.count.map(|count| quiet(count.to_string().into())))
    }
}
