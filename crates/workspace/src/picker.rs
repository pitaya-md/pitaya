use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyBinding, ListAlignment, ListState,
    ParentElement, Pixels, Render, ScrollStrategy, SharedString, Styled, Subscription, Task,
    UniformListScrollHandle, Window, actions, div, list, prelude::FluentBuilder, px, uniform_list,
};
use language::tr;
use ui::{
    Button, ButtonVariant, ControlSize, FindChips, IconName, KeybindingHint, Label, LabelSize,
    ListRow, ListRowKind, SelectNext, SelectPrevious, TextField, TextFieldEvent, ThemeContext,
    Tone, command_height, rems_from_px, spoken,
};
use vault::VaultPath;

use crate::note_hover::NoteSpot;

const WIDTH: f32 = 680.;
/// The field above the rows and the buttons below them.
const AROUND_ROWS: f32 = 104.;
const FEWEST_ROWS: usize = 3;
/// How many rows high a preview is at least.
const PREVIEW_ROWS: usize = 11;
/// How much further than they show the rows of a sidebar are laid out.
const OVERDRAW: Pixels = px(200.);
const PREVIEW_WIDTH: f32 = 300.;
/// Below this the window has no room for the preview.
const WIDTH_FOR_PREVIEW: f32 = WIDTH + 40.;

/// What a [`Picker`] finds, how that looks, and what choosing it does.
pub trait PickerDelegate: Sized + 'static {
    type Match: 'static;

    fn placeholder(&self) -> SharedString;

    /// What to show in the place of the rows when there are none.
    fn empty_text(&self, query: &str, cx: &App) -> SharedString;

    /// Finds the matches in the background. The task is dropped when the user types on.
    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<Self::Match>>;

    fn row(&self, index: usize, found: &Self::Match) -> ListRow;

    /// The note that a row stands for and the place in it, for a preview beside the row.
    fn note(&self, _: &Self::Match) -> Option<(VaultPath, usize)> {
        None
    }

    /// What a theme knows the rows by.
    fn row_kind(&self) -> ListRowKind {
        ListRowKind::Command
    }

    /// What `enter` does with a row.
    fn verb(&self) -> SharedString {
        tr!("Choose").into()
    }

    /// What [`choose_aside`](Self::choose_aside) does, for the footer.
    fn verb_aside(&self) -> Option<SharedString> {
        None
    }

    /// What the [new row](Self::new_row) does, for the footer.
    fn verb_new(&self) -> Option<SharedString> {
        None
    }

    /// What stands above a match that starts a group.
    fn heading(&self, _: &Self::Match) -> Option<SharedString> {
        None
    }

    /// A picker over the window is closed then, and the focus is back where it was, unless it
    /// [stays open](Self::stays_open).
    fn choose(&mut self, found: &Self::Match, window: &mut Window, cx: &mut App);

    /// The user chose with `cmd-enter`, or with `cmd` and a click.
    fn choose_aside(&mut self, found: &Self::Match, window: &mut Window, cx: &mut App) {
        self.choose(found, window, cx);
    }

    /// The row that makes something new of the query, which `shift-enter` chooses.
    fn new_row(&self, _: &[Self::Match]) -> Option<usize> {
        None
    }

    /// Whether another picker takes this query. This one closes then, and [`leave`](Self::leave)
    /// opens the other.
    fn is_for_another(&self, _: &str) -> bool {
        false
    }

    fn leave(&mut self, _: String, _: &mut Window, _: &mut App) {}

    /// How much was found, when that is not the number of rows.
    fn summary(&self, _: &[Self::Match]) -> Option<String> {
        None
    }

    /// What stands beside the field in a sidebar.
    fn beside_field(&self, _: &App) -> Option<AnyElement> {
        None
    }

    /// Where the shortcuts of the picker work, next to those of every picker.
    fn key_context(&self) -> &'static str {
        CONTEXT
    }

    /// What stands above the rows in a sidebar.
    fn header(&self, _: &[Self::Match], _: &App) -> Option<AnyElement> {
        None
    }

    /// Whether something about the selected row shows next to the rows, where the user can choose
    /// that.
    fn shows_preview(&self) -> Option<bool> {
        None
    }

    fn set_shows_preview(&mut self, _: bool, _: &mut App) {}

    /// Another row is selected, or none. Loads what [`preview`](Self::preview) shows.
    fn selected(&mut self, _: Option<&Self::Match>, _: &mut Context<Picker<Self>>) {}

    fn preview(&self, _: &App) -> Option<AnyElement> {
        None
    }

    /// Whether the user can choose several rows, one after the other. What a choice changes shows
    /// after [`Picker::refresh`].
    fn stays_open(&self) -> bool {
        false
    }

    /// Finds the parts of the query that show as chips in the field.
    fn chips(&self) -> Option<FindChips> {
        None
    }

    /// The user pressed `escape`. A picker over the window closes by itself.
    fn cancel(&mut self, _: &mut Window, _: &mut App) {}
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    OverWindow,
    InSidebar,
}

/// How many whole rows a picker over this window has room for.
fn room_for_rows(window: &Window, cx: &App) -> usize {
    let around = rems_from_px(AROUND_ROWS).to_pixels(window.rem_size());
    let room = (command_height(window) - around) / ListRow::palette_height(cx);
    (room.max(0.) as usize).max(FEWEST_ROWS)
}

/// How the user chooses a row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Plain,
    Aside,
    New,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchState {
    Searching,
    /// The user pressed `enter` before the matches were there.
    Choosing(How),
    Done,
}

enum Row {
    Heading(SharedString),
    /// The place in the matches.
    Match(usize),
}

/// A text field and the list of what matches it. Its rows are virtualized.
pub struct Picker<D: PickerDelegate> {
    delegate: D,
    place: Place,
    field: Entity<TextField>,
    matches: Rc<Vec<D::Match>>,
    rows: Vec<Row>,
    selected: usize,
    state: SearchState,
    /// What a screen reader says about the rows. The focus stays in the text field, so the reader
    /// does not find them by itself.
    words: SharedString,
    scroll: UniformListScrollHandle,
    /// The rows of a sidebar, which differ in height.
    list: ListState,
    search: Task<()>,
    _field_events: Subscription,
}

actions!(
    picker,
    [
        /// Chooses the row in the other way that the picker has.
        ChooseAside,
        /// Makes something new of the query.
        ChooseNew,
    ]
);

const CONTEXT: &str = "Picker";
const IN_FIELD: Option<&str> = Some("Picker > Editor");

pub(crate) fn bind_keys(cx: &mut App) {
    let aside = if cx.platform_info().is_mac() {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, IN_FIELD),
        KeyBinding::new("down", SelectNext, IN_FIELD),
        KeyBinding::new("ctrl-p", SelectPrevious, IN_FIELD),
        KeyBinding::new("ctrl-n", SelectNext, IN_FIELD),
        KeyBinding::new(aside, ChooseAside, IN_FIELD),
        KeyBinding::new("shift-enter", ChooseNew, IN_FIELD),
    ]);
}

impl<D: PickerDelegate> Picker<D> {
    pub fn new(delegate: D, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::at(Place::OverWindow, delegate, window, cx)
    }

    /// Fills its parent and stays there after a choice.
    pub(crate) fn in_sidebar(delegate: D, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::at(Place::InSidebar, delegate, window, cx)
    }

    fn at(place: Place, delegate: D, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = delegate.placeholder();
        let field = cx.new(|cx| {
            let label = placeholder.clone();
            let field = match place {
                Place::OverWindow => TextField::command(label, window, cx),
                Place::InSidebar => TextField::search(label, window, cx).keeps_text(),
            };
            let field = field.placeholder(placeholder);
            match delegate.chips() {
                Some(find) => field.chips(find, cx),
                None => field,
            }
        });
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Changed => this.search(window, cx),
            TextFieldEvent::Submitted => this.submit(How::Plain, window, cx),
            TextFieldEvent::Cancelled => {
                cx.defer_in(window, |this, window, cx| this.delegate.cancel(window, cx));
            }
            TextFieldEvent::Blurred => {}
        });
        let mut this = Self {
            delegate,
            place,
            field,
            matches: Rc::default(),
            rows: Vec::new(),
            selected: 0,
            state: SearchState::Searching,
            words: SharedString::default(),
            scroll: UniformListScrollHandle::new(),
            list: ListState::new(0, ListAlignment::Top, OVERDRAW),
            search: Task::ready(()),
            _field_events: events,
        };
        this.search(window, cx);
        this
    }

    /// Has the next letters replace the query, and searches again, because the notes may be others.
    pub(crate) fn start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        self.field
            .update(cx, |field, cx| field.select(0..query.len(), cx));
        window.focus(&self.focus_handle(cx), cx);
        self.search(window, cx);
    }

    pub fn delegate(&self) -> &D {
        &self.delegate
    }

    pub fn delegate_mut(&mut self) -> &mut D {
        &mut self.delegate
    }

    pub fn matches(&self) -> &[D::Match] {
        &self.matches
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn query(&self, cx: &App) -> String {
        self.field.read(cx).text(cx)
    }

    /// Replaces the query and has the user type on after it.
    pub(crate) fn continue_query(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_query(query, cx);
        let end = query.len()..query.len();
        self.field.update(cx, |field, cx| field.select(end, cx));
        window.focus(&self.focus_handle(cx), cx);
    }

    pub fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text(query, cx));
    }

    /// Searches again for the same text and leaves the selection in its place.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_and_select(self.selected, window, cx);
    }

    /// Searches again for the same text and selects the first row.
    pub(crate) fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_and_select(0, window, cx);
    }

    /// The rows stay until the new ones are found, so that typing does not make them flicker.
    fn search_and_select(&mut self, selected: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state = SearchState::Searching;
        let query = self.query(cx);
        if self.delegate.is_for_another(&query) {
            cx.emit(DismissEvent);
            cx.defer_in(window, |this, window, cx| {
                this.delegate.leave(query, window, cx);
            });
            return;
        }
        let found = self.delegate.search(query, cx);
        self.search = cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update_in(cx, |this, window, cx| {
                let rows = found.iter().enumerate().flat_map(|(index, found)| {
                    let heading = this.delegate.heading(found).map(Row::Heading);
                    heading.into_iter().chain([Row::Match(index)])
                });
                this.rows = rows.collect();
                this.matches = Rc::new(found);
                this.selected = selected.min(this.matches.len().saturating_sub(1));
                let top = this.list.logical_scroll_top();
                this.list.reset(this.rows.len());
                match selected {
                    0 => this.scroll.scroll_to_item(0, ScrollStrategy::Top),
                    _ => {
                        this.list.scroll_to(top);
                        this.show_selected();
                    }
                }
                this.tell_selected(cx);
                let state = std::mem::replace(&mut this.state, SearchState::Done);
                if let SearchState::Choosing(how) = state {
                    this.submit(how, window, cx);
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn submit(&mut self, how: How, window: &mut Window, cx: &mut Context<Self>) {
        if self.state != SearchState::Done {
            self.state = SearchState::Choosing(how);
            return;
        }
        match how {
            How::Plain | How::Aside => self.choose_how(self.selected, how, window, cx),
            How::New => {
                if let Some(index) = self.delegate.new_row(&self.matches) {
                    self.choose(index, window, cx);
                }
            }
        }
    }

    /// Scrolls to the selected row. The first one brings the heading above it along.
    fn show_selected(&self) {
        let is_it = |row: &Row| matches!(row, Row::Match(index) if *index == self.selected);
        let row = match self.selected {
            0 => Some(0),
            _ => self.rows.iter().position(is_it),
        };
        if let Some(row) = row {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            self.list.scroll_to_reveal_item(row);
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.show_selected();
        self.tell_selected(cx);
        cx.notify();
    }

    fn tell_selected(&mut self, cx: &mut Context<Self>) {
        let matches = Rc::clone(&self.matches);
        self.delegate.selected(matches.get(self.selected), cx);
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if !self.matches.is_empty() {
            self.select((self.selected + 1) % self.matches.len(), cx);
        }
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.matches.len();
        if count > 0 {
            self.select((self.selected + count - 1) % count, cx);
        }
    }

    pub fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_how(index, How::Plain, window, cx);
    }

    fn choose_how(&mut self, index: usize, how: How, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.matches.len() {
            return;
        }
        let matches = Rc::clone(&self.matches);
        if !self.delegate.stays_open() {
            cx.emit(DismissEvent);
        }
        cx.defer_in(window, move |this, window, cx| match how {
            How::Aside => this.delegate.choose_aside(&matches[index], window, cx),
            How::Plain | How::New => this.delegate.choose(&matches[index], window, cx),
        });
    }

    fn words(&self, cx: &App) -> SharedString {
        let Some(found) = self.matches.get(self.selected) else {
            let query = self.query(cx);
            return self.delegate.empty_text(&query, cx);
        };
        let row = self.delegate.row(self.selected, found).name();
        let place = format!("{row}, {} of {}", self.selected + 1, self.matches.len());
        match self.delegate.summary(&self.matches) {
            Some(summary) if self.selected == 0 => format!("{summary}. {place}").into(),
            _ => place.into(),
        }
    }

    fn rows_and_preview(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<D> {
        let line = cx.theme().colors.border;
        let rows = self.rows.len().max(PREVIEW_ROWS);
        let rows = rows.min(room_for_rows(window, cx));
        div()
            .flex()
            .min_h_0()
            .h(ListRow::palette_height(cx) * rows)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(rems_from_px(8.))
                    .child(self.rows(cx)),
            )
            .child(
                div()
                    .flex_none()
                    .w(rems_from_px(PREVIEW_WIDTH))
                    .overflow_hidden()
                    .p(rems_from_px(16.))
                    .border_l_1()
                    .border_color(line)
                    .children(self.delegate.preview(cx)),
            )
    }

    fn rows(&self, cx: &Context<Self>) -> impl IntoElement + use<D> {
        let this = cx.weak_entity();
        uniform_list("rows", self.rows.len(), move |range, _, cx| {
            let Some(this) = this.upgrade() else {
                return Vec::new();
            };
            range.map(|row| Self::row(&this, row, cx)).collect()
        })
        .track_scroll(&self.scroll)
        .size_full()
    }

    fn sidebar_rows(&self, cx: &Context<Self>) -> impl IntoElement + use<D> {
        let this = cx.weak_entity();
        let rows = list(self.list.clone(), move |row, _, cx| {
            let this = this.upgrade();
            this.map_or_else(
                || div().into_any_element(),
                |this| Self::row(&this, row, cx),
            )
        });
        rows.size_full()
    }

    fn row(this: &Entity<Self>, row: usize, cx: &App) -> AnyElement {
        let picker = this.read(cx);
        let index = match picker.rows.get(row) {
            Some(Row::Heading(text)) => return heading(text, cx),
            Some(Row::Match(index)) => *index,
            None => return div().into_any_element(),
        };
        let Some(found) = picker.matches.get(index) else {
            return div().into_any_element();
        };
        let row = picker.delegate.row(index, found);
        let row = match picker.place {
            Place::OverWindow => row.in_palette(),
            Place::InSidebar => row,
        };
        let this = this.clone();
        let row = row
            .kind(picker.delegate.row_kind())
            .selected(index == picker.selected)
            .on_click(move |event, window, cx| {
                let how = if event.modifiers().secondary(cx) {
                    How::Aside
                } else {
                    How::Plain
                };
                this.update(cx, |this, cx| this.choose_how(index, how, window, cx));
            });
        match picker.delegate.note(found) {
            Some((path, place)) => NoteSpot::row(path, place, row).into_any_element(),
            None => row.into_any_element(),
        }
    }

    /// What the keys do with a row, as buttons.
    fn footer(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<D> {
        let theme = cx.theme();
        let verb = |id, verb, how, key: Option<KeybindingHint>| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .child(
                    Button::new(id, verb)
                        .variant(ButtonVariant::Ghost)
                        .size(ControlSize::Small)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.submit(how, window, cx)),
                        ),
                )
                .children(key)
        };
        let keys =
            |action| KeybindingHint::for_action(action, window, cx).map(KeybindingHint::caps);
        let new = self.delegate.verb_new();
        let new = new.filter(|_| self.delegate.new_row(&self.matches).is_some());
        let new = new.map(|text| verb("choose-new", text, How::New, keys(&ChooseNew)));
        let aside = self.delegate.verb_aside();
        let aside = aside.map(|text| verb("choose-aside", text, How::Aside, keys(&ChooseAside)));
        let enter = KeybindingHint::of_key("↵");
        div()
            .flex()
            .flex_none()
            .justify_end()
            .p(rems_from_px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .pl(rems_from_px(4.))
                    .pr(rems_from_px(10.))
                    .h(rems_from_px(34.))
                    .rounded_full()
                    .bg(theme.colors.surface_raised)
                    .border_1()
                    .border_color(theme.colors.border_subtle)
                    .children(new)
                    .children(aside)
                    .child(verb(
                        "choose",
                        self.delegate.verb(),
                        How::Plain,
                        Some(enter),
                    )),
            )
    }
}

fn preview_button<D: PickerDelegate>(
    is_shown: bool,
    cx: &Context<Picker<D>>,
) -> impl IntoElement + use<D> {
    let label = if is_shown {
        tr!("Hide Preview")
    } else {
        tr!("Show Preview")
    };
    Button::icon_only("preview", IconName::PanelRight, label)
        .pressed(is_shown)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.delegate.set_shows_preview(!is_shown, cx);
            window.focus(&this.focus_handle(cx), cx);
            cx.notify();
        }))
}

/// As high as a row of a palette, since all in the list are.
fn heading(text: &SharedString, cx: &App) -> AnyElement {
    let label = Label::new(text.clone()).size(LabelSize::Small);
    div()
        .flex()
        .items_end()
        .h(ListRow::palette_height(cx))
        .px(rems_from_px(10.))
        .pb(rems_from_px(6.))
        .child(label.tone(Tone::Muted))
        .into_any_element()
}

impl<D: PickerDelegate> EventEmitter<DismissEvent> for Picker<D> {}

impl<D: PickerDelegate> Focusable for Picker<D> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl<D: PickerDelegate> Render for Picker<D> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.matches.is_empty();
        if self.state == SearchState::Done {
            self.words = self.words(cx);
        }
        let is_focused = self.field.focus_handle(cx).is_focused(window);
        let has_room =
            window.viewport_size().width >= cx.theme().metrics.scaled(px(WIDTH_FOR_PREVIEW));
        let preview = self.delegate.shows_preview().filter(|_| has_room);
        let has_preview = preview == Some(true);
        let shown_rows = self.rows.len().min(room_for_rows(window, cx));
        let empty_text = (is_empty && self.state == SearchState::Done).then(|| {
            let query = self.query(cx);
            self.delegate.empty_text(&query, cx)
        });
        div()
            .key_context(self.delegate.key_context())
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(|this, _: &ChooseAside, window, cx| {
                this.submit(How::Aside, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseNew, window, cx| {
                this.submit(How::New, window, cx);
            }))
            .flex()
            .flex_col()
            .map(|picker| match self.place {
                Place::OverWindow => picker
                    .w(rems_from_px(WIDTH))
                    .max_w_full()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(rems_from_px(8.))
                            .px(rems_from_px(18.))
                            .py(rems_from_px(12.))
                            .child(div().flex_1().min_w_0().child(self.field.clone()))
                            .children(preview.map(|is_shown| preview_button(is_shown, cx))),
                    )
                    .map(|picker| match (is_empty, has_preview) {
                        (true, _) => picker,
                        (false, true) => picker.child(self.rows_and_preview(window, cx)),
                        (false, false) => picker.child(
                            div()
                                .min_h_0()
                                .h(ListRow::palette_height(cx) * shown_rows)
                                .px(rems_from_px(8.))
                                .child(self.rows(cx)),
                        ),
                    })
                    .when(!is_empty, |picker| picker.child(self.footer(window, cx))),
                Place::InSidebar => picker
                    .size_full()
                    .pt(rems_from_px(6.))
                    .gap(rems_from_px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(rems_from_px(4.))
                            .child(div().flex_1().min_w_0().child(self.field.clone()))
                            .children(self.delegate.beside_field(cx)),
                    )
                    .children(self.delegate.header(&self.matches, cx))
                    .when(!is_empty, |picker| {
                        picker.child(div().flex_1().min_h_0().child(self.sidebar_rows(cx)))
                    }),
            })
            .children(is_focused.then(|| spoken("words", self.words.clone())))
            .children(empty_text.map(|text| {
                let theme = cx.theme();
                div()
                    .map(|area| match self.place {
                        Place::OverWindow => area.px(rems_from_px(18.)).pb(rems_from_px(18.)),
                        Place::InSidebar => area.px(rems_from_px(10.)),
                    })
                    .text_size(theme.metrics.font_size)
                    .text_color(Tone::Muted.color(theme))
                    .child(text)
            }))
    }
}
