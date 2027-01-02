use std::{ops::Range, rc::Rc, sync::Arc};

use editor::actions::{Copy, SelectAll};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Corners, CursorStyle, Entity, EventEmitter,
    FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, IsZero, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PinchEvent, Pixels,
    Point, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, canvas, div, fill, point, prelude::FluentBuilder, px, size,
};
use language::{Text, tr};
use markdown_ui::actions::{Find, FindNext, FindPrevious};
use pdf::{LinkTarget, PageText, Rect};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ui::{
    Button, ButtonVariant, ContextMenu, ControlSize, IconName, Label, LabelSize, MenuItem,
    PasswordField, Popover, Scrollbar, Spinner, TextField, TextFieldEvent, ThemeContext, Tone,
    Tooltip, spoken,
};
use workspace::{
    Item, ItemEvent,
    actions::{DecreaseFontSize, IncreaseFontSize, ResetFontSize},
};

use crate::{
    KEY_CONTEXT, accessible,
    document::{PdfDocument, State, Wants},
    find::Search,
    layout::{PageLayout, Place, Zoom},
    sidebar::{Sidebar, SidebarEvent},
};

const ZOOM_STEP: f32 = 1.25;
/// The color of matches. Pages are white in every theme.
const FOUND: Hsla = Hsla {
    h: 0.14,
    s: 1.,
    l: 0.5,
    a: 1.,
};
const BAR_PADDING: Pixels = px(6.);
/// Pages next to those on the screen are drawn too, unless their pictures are larger than this.
const MAX_PIXELS_AHEAD: usize = 8_000_000;

/// The file in a tab.
pub struct PdfView {
    document: Entity<PdfDocument>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    viewport: Bounds<Pixels>,
    zoom: Zoom,
    place: Place,
    layout: Rc<PageLayout>,
    /// Whether the place decides where the view is, and not the other way around.
    goes_to_place: bool,
    selection: Option<Selection>,
    is_selecting: bool,
    /// Whether the text of the selection goes to the clipboard once all of it is there.
    is_copying: bool,
    is_over_text: bool,
    page_field: Entity<TextField>,
    password: Entity<PasswordField>,
    find_field: Entity<TextField>,
    shows_find: bool,
    search: Option<Search>,
    searching: Option<Task<()>>,
    sidebar: Entity<Sidebar>,
    shows_sidebar: bool,
    _subscriptions: Vec<Subscription>,
}

/// What the session file keeps.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    #[serde(flatten)]
    place: Place,
    zoom: Zoom,
}

/// A place in the text: the page, and the offset in its text.
type TextPlace = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Selection {
    anchor: TextPlace,
    head: TextPlace,
    unit: Unit,
}

/// What a drag selects at least, after so many clicks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Character,
    Word,
    Line,
}

impl Unit {
    fn around(self, text: &PageText, offset: usize) -> Range<usize> {
        match self {
            Self::Character => offset..offset,
            Self::Word => text.word_at(offset),
            Self::Line => {
                let start = text.text[..offset].rfind('\n').map_or(0, |end| end + 1);
                let end = text.text[offset..].find('\n');
                start..end.map_or(text.text.len(), |end| offset + end)
            }
        }
    }
}

impl EventEmitter<ItemEvent> for PdfView {}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for PdfView {
    fn title(&self, cx: &App) -> SharedString {
        self.document.read(cx).path().name().to_owned().into()
    }

    fn state(&self, _: &App) -> Value {
        let stored = Stored {
            place: self.place,
            zoom: self.zoom,
        };
        serde_json::to_value(stored).unwrap_or_default()
    }

    /// `page=3`, as in the addresses of files on the web.
    fn show_subpath(&mut self, subpath: &str, cx: &mut Context<Self>) {
        if let Some(page) = page_in(subpath) {
            self.go_to(Place { page, top: 0. }, cx);
        }
    }

    fn has_problem(&self, cx: &App) -> bool {
        matches!(self.document.read(cx).state(), State::Failed(_))
    }
}

/// The page that `page=3` means, counted from 0.
pub(crate) fn page_in(subpath: &str) -> Option<usize> {
    let mut parts = subpath.split('&');
    let page = parts.find_map(|part| part.trim().strip_prefix("page="))?;
    page.parse::<usize>().ok()?.checked_sub(1)
}

fn round_zoom(zoom: f32) -> SharedString {
    format!("{}%", (zoom * 100.).round()).into()
}

impl PdfView {
    pub const KIND: &str = "pdf";

    pub fn new(
        document: Entity<PdfDocument>,
        state: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let stored: Stored = serde_json::from_value(state.clone()).unwrap_or_default();
        let page_field = cx.new(|cx| TextField::new(tr!("Page"), window, cx));
        let password = cx.new(|cx| PasswordField::new(tr!("Password"), window, cx));
        let find_field =
            cx.new(|cx| TextField::search(tr!("Find"), window, cx).placeholder(tr!("Find")));
        let sidebar = cx.new(|cx| Sidebar::new(document.clone(), cx));
        let view = cx.entity_id();
        let subscriptions = vec![
            cx.observe_in(&document, window, |this, document, window, cx| {
                let is_locked = matches!(document.read(cx).state(), State::NeedsPassword { .. });
                if is_locked && this.focus.is_focused(window) {
                    this.password.focus_handle(cx).focus(window, cx);
                }
                this.search_new_pages(cx);
                this.finish_copying(cx);
                cx.emit(ItemEvent::Changed);
                cx.notify();
            }),
            cx.on_release(move |this, cx| {
                this.document.update(cx, |document, _| document.leave(view));
            }),
            cx.subscribe_in(&page_field, window, Self::on_page_field),
            cx.subscribe_in(&sidebar, window, |this, _, event, window, cx| match event {
                SidebarEvent::Follow(target) => this.follow(target, cx),
                SidebarEvent::Left => this.focus.focus(window, cx),
            }),
            cx.subscribe_in(&password, window, |this, field, event, window, cx| {
                if *event == TextFieldEvent::Submitted {
                    this.enter_password(field, window, cx);
                }
            }),
            cx.subscribe_in(
                &find_field,
                window,
                |this, _, event, window, cx| match event {
                    TextFieldEvent::Changed => this.search(cx),
                    TextFieldEvent::Submitted => this.step(true, cx),
                    TextFieldEvent::Cancelled => this.close_find(window, cx),
                    TextFieldEvent::Blurred => {}
                },
            ),
        ];
        Self {
            document,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            viewport: Bounds::default(),
            zoom: match stored.zoom {
                Zoom::Scale(scale) => Zoom::scale(scale),
                Zoom::FitWidth => Zoom::FitWidth,
            },
            place: stored.place,
            layout: Rc::default(),
            goes_to_place: true,
            selection: None,
            is_selecting: false,
            is_copying: false,
            is_over_text: false,
            page_field,
            password,
            find_field,
            shows_find: false,
            search: None,
            searching: None,
            sidebar,
            shows_sidebar: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn document(&self) -> &Entity<PdfDocument> {
        &self.document
    }

    pub fn place(&self) -> Place {
        self.place
    }

    pub fn layout(&self) -> &PageLayout {
        &self.layout
    }

    pub fn go_to(&mut self, place: Place, cx: &mut Context<Self>) {
        self.place = place;
        self.goes_to_place = true;
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    fn enter_password(
        &mut self,
        field: &Entity<PasswordField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let password = field.read(cx).text();
        field.update(cx, PasswordField::clear);
        self.document
            .update(cx, |document, cx| document.set_password(password, cx));
        self.focus.focus(window, cx);
    }

    fn on_page_field(
        &mut self,
        field: &Entity<TextField>,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Submitted => {
                let count = self.document.read(cx).pages().len();
                let page = field.read(cx).text(cx).trim().parse::<usize>();
                if let Ok(page) = page {
                    let page = page.clamp(1, count.max(1)) - 1;
                    self.go_to(Place { page, top: 0. }, cx);
                }
                self.focus.focus(window, cx);
            }
            TextFieldEvent::Cancelled => self.focus.focus(window, cx),
            TextFieldEvent::Blurred => cx.notify(),
            TextFieldEvent::Changed => {}
        }
    }

    /// Changes the size and keeps what is at `fixed`, a position in the window, where it is. Without
    /// one the top stays.
    pub fn set_zoom(&mut self, zoom: Zoom, fixed: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        let pages = self.document.read(cx).pages();
        if !pages.is_empty() && !self.viewport.size.width.is_zero() {
            let layout = PageLayout::new(&pages, zoom, self.viewport.size);
            let fixed = fixed.map_or_else(
                || point(self.viewport.size.width / 2., Pixels::ZERO),
                |fixed| fixed - self.viewport.origin,
            );
            let position = fixed - self.scroll.offset();
            let page = self.layout.page_at(position.y);
            let on_page = self.layout.on_page(page, position);
            let origin = layout.page(page).unwrap_or_default().origin;
            let position = origin + on_page.map(|distance| px(distance * layout.scale()));
            let hidden = layout.size() - self.viewport.size;
            let offset = |position: Pixels, fixed: Pixels, hidden: Pixels| {
                -(position - fixed).clamp(Pixels::ZERO, hidden.max(Pixels::ZERO))
            };
            let offset = point(
                offset(position.x, fixed.x, hidden.width),
                offset(position.y, fixed.y, hidden.height),
            );
            self.scroll.set_offset(offset);
            self.place = layout.place_at(-offset.y);
            self.layout = Rc::new(layout);
        }
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::scale(self.layout.zoom() * factor), None, cx);
    }

    fn step_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let page = match forward {
            true => self.place.page + 1,
            false if self.place.top > 1. => self.place.page,
            false => self.place.page.saturating_sub(1),
        };
        if page < self.document.read(cx).pages().len() {
            self.go_to(Place { page, top: 0. }, cx);
        }
    }

    pub fn sidebar(&self) -> &Entity<Sidebar> {
        &self.sidebar
    }

    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_sidebar = !self.shows_sidebar;
        if !self.shows_sidebar {
            if self.sidebar.focus_handle(cx).contains_focused(window, cx) {
                self.focus.focus(window, cx);
            }
            let sidebar = self.sidebar.entity_id();
            self.document
                .update(cx, |document, _| document.leave(sidebar));
        }
        cx.notify();
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_find = true;
        self.find_field.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_find = false;
        self.search = None;
        self.searching = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.search = Search::new(&self.find_field.read(cx).text(cx), self.place.page);
        self.searching = None;
        self.search_new_pages(cx);
        cx.notify();
    }

    /// Looks for matches in the pages whose text has come since the last time.
    fn search_new_pages(&mut self, cx: &mut Context<Self>) {
        if self.searching.is_some() {
            return;
        }
        let Some(search) = &self.search else {
            return;
        };
        let document = self.document.read(cx);
        let pages = 0..document.pages().len();
        let new = pages.filter(|page| !search.has_searched(*page));
        let new = new.filter_map(|page| Some((page, document.text(page)?.clone())));
        let new: Vec<_> = new.collect();
        if new.is_empty() {
            return;
        }
        let query = search.query().clone();
        self.searching = Some(cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move {
                let found = new.iter();
                let found = found.map(|(page, text)| (*page, Search::matches_of(&query, text)));
                found.collect::<Vec<_>>()
            });
            let found = found.await;
            this.update(cx, |this, cx| {
                this.searching = None;
                let is_first = this.search.as_mut().is_some_and(|search| search.add(found));
                if is_first {
                    this.show_match(cx);
                }
                this.search_new_pages(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn find_status(&self, cx: &App) -> Option<String> {
        let search = self.search.as_ref()?;
        let document = self.document.read(cx);
        let mut pages = 0..document.pages().len();
        let is_done = pages.all(|page| search.has_searched(page) || document.is_broken(page));
        Some(search.status(is_done))
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.step(forward);
            self.show_match(cx);
        }
    }

    fn show_match(&mut self, cx: &mut Context<Self>) {
        let Some((page, range)) = self.search.as_ref().and_then(Search::current) else {
            return;
        };
        let text = self.document.read(cx).text(page);
        let Some(bounds) = text.and_then(|text| text.bounds_of(&range).first().copied()) else {
            return;
        };
        let top = self.layout.top_of(Place {
            page,
            top: bounds.top,
        });
        let shown = -self.scroll.offset().y;
        let height = self.viewport.size.height;
        if top < shown || top > shown + height - px(40.) {
            let above = f32::from(height) / 3. / self.layout.scale().max(f32::EPSILON);
            let top = bounds.top - above;
            self.go_to(Place { page, top }, cx);
        }
        cx.notify();
    }

    /// The place in the text that is nearest to a position in the window.
    fn text_place(&self, position: Point<Pixels>, cx: &App) -> Option<TextPlace> {
        let position = position - self.viewport.origin - self.scroll.offset();
        let page = self.layout.page_at(position.y);
        let text = self.document.read(cx).text(page)?;
        let place = self.layout.on_page(page, position);
        Some((page, text.offset_at(place.x, place.y)))
    }

    fn is_text_at(&self, position: Point<Pixels>, cx: &App) -> bool {
        let position = position - self.viewport.origin - self.scroll.offset();
        let page = self.layout.page_at(position.y);
        let place = self.layout.on_page(page, position);
        let text = self.document.read(cx).text(page);
        text.is_some_and(|text| {
            let mut chars = text.chars.iter();
            chars.any(|char| char.bounds.contains(place.x, place.y))
        })
    }

    fn start_selection(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        let place = self.text_place(event.position, cx);
        self.is_selecting = place.is_some();
        self.selection = place.map(|place| Selection {
            anchor: match self.selection {
                Some(selection) if event.modifiers.shift => selection.anchor,
                _ => place,
            },
            head: place,
            unit: match event.click_count {
                0 | 1 => Unit::Character,
                2 => Unit::Word,
                _ => Unit::Line,
            },
        });
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.is_selecting {
            let is_over_text = self.is_text_at(event.position, cx);
            if is_over_text != self.is_over_text {
                self.is_over_text = is_over_text;
                cx.notify();
            }
            return;
        }
        let above = (self.viewport.top() - event.position.y).max(Pixels::ZERO);
        let below = (event.position.y - self.viewport.bottom()).max(Pixels::ZERO);
        let hidden = self.scroll.max_offset().y;
        let mut offset = self.scroll.offset();
        offset.y = (offset.y + above - below).clamp(-hidden, Pixels::ZERO);
        self.scroll.set_offset(offset);
        let place = self.text_place(event.position, cx);
        if let Some((selection, place)) = self.selection.as_mut().zip(place) {
            selection.head = place;
        }
        cx.notify();
    }

    /// The selected part of the text of a page.
    fn selected_on(&self, page: usize, cx: &App) -> Option<Range<usize>> {
        let Selection { anchor, head, unit } = self.selection?;
        let (first, last) = (anchor.min(head), anchor.max(head));
        if !(first.0..=last.0).contains(&page) {
            return None;
        }
        let text = self.document.read(cx).text(page)?;
        let start = match first.0 == page {
            true => unit.around(text, first.1.min(text.text.len())).start,
            false => 0,
        };
        let end = match last.0 == page {
            true => unit.around(text, last.1.min(text.text.len())).end,
            false => text.text.len(),
        };
        (start < end).then_some(start..end)
    }

    /// `None` while the text of a page is not there yet.
    pub fn selected_text(&self, cx: &App) -> Option<String> {
        let Selection { anchor, head, .. } = self.selection?;
        let document = self.document.read(cx);
        let mut selected = Vec::new();
        for page in anchor.0.min(head.0)..=anchor.0.max(head.0) {
            if document.is_broken(page) {
                continue;
            }
            let text = document.text(page)?;
            if let Some(range) = self.selected_on(page, cx) {
                selected.push(&text.text[range]);
            }
        }
        Some(selected.join("\n"))
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        let last = self.document.read(cx).pages().len().saturating_sub(1);
        self.selection = Some(Selection {
            anchor: (0, 0),
            head: (last, usize::MAX),
            unit: Unit::Character,
        });
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        self.is_copying = self.selection.is_some();
        self.finish_copying(cx);
        cx.notify();
    }

    fn finish_copying(&mut self, cx: &mut Context<Self>) {
        if !self.is_copying {
            return;
        }
        if let Some(text) = self.selected_text(cx) {
            self.is_copying = false;
            if !text.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }
    }

    fn follow(&mut self, target: &LinkTarget, cx: &mut Context<Self>) {
        match target {
            LinkTarget::Web(address) => cx.open_url(address.as_str()),
            LinkTarget::Page { index, top } => {
                let place = Place {
                    page: *index,
                    top: top.unwrap_or_default(),
                };
                self.go_to(place, cx);
            }
        }
    }

    /// Brings the layout, the place and the scroll position together, and says what is needed.
    fn follow_layout(&mut self, window: &Window, cx: &mut Context<Self>) -> Range<usize> {
        let pages = self.document.read(cx).pages();
        let height = self.viewport.size.height;
        if pages.is_empty() || height.is_zero() {
            self.want(Wants::default(), cx);
            return 0..0;
        }
        let layout = PageLayout::new(&pages, self.zoom, self.viewport.size);
        if self.goes_to_place || layout != *self.layout {
            let hidden = (layout.size().height - height).max(Pixels::ZERO);
            let top = layout.top_of(self.place).clamp(Pixels::ZERO, hidden);
            self.scroll.set_offset(point(self.scroll.offset().x, -top));
            self.goes_to_place = false;
            self.layout = Rc::new(layout);
        } else {
            let place = self.layout.place_at(-self.scroll.offset().y);
            if place != self.place {
                self.place = place;
                cx.emit(ItemEvent::Moved);
            }
        }
        let top = -self.scroll.offset().y;
        let shown = self.layout.pages_in(top..top + height);
        let scale = self.layout.scale() * window.scale_factor();
        let size = |page: usize| (page, pages[page].pixels(scale));
        let next = shown.end..(shown.end + 1).min(pages.len());
        let before = shown.start.saturating_sub(1)..shown.start;
        let ahead = next.chain(before).map(size).filter(|(_, size)| {
            usize::from(size.width) * usize::from(size.height) <= MAX_PIXELS_AHEAD
        });
        let mut wants = Wants {
            pictures: shown.clone().map(size).chain(ahead).collect(),
            texts: shown.clone().collect(),
            ..Wants::default()
        };
        if let Some(Selection { anchor, head, .. }) = self.selection {
            wants
                .texts
                .extend(anchor.0.min(head.0)..=anchor.0.max(head.0));
        }
        if self.search.is_some() {
            let around = (shown.start..pages.len()).chain(0..shown.start);
            wants.texts.extend(around);
        }
        self.want(wants, cx);
        shown
    }

    fn want(&self, wants: Wants, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        self.document
            .update(cx, |document, cx| document.want(view, wants, cx));
    }

    fn page(
        &self,
        index: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let bounds = self.layout.page(index)?;
        let scale = self.layout.scale();
        let document = self.document.read(cx);
        let pixels = document
            .pages()
            .get(index)?
            .pixels(scale * window.scale_factor());
        let picture = document.picture(index, pixels).cloned();
        let text = document.text(index).cloned();
        let marks = text.as_ref().map(|text| self.marks(index, text, cx));
        let marks = marks.unwrap_or_default();
        let place = move |bounds: &Rect| {
            let origin = point(px(bounds.left * scale), px(bounds.top * scale));
            let size = size(px(bounds.width() * scale), px(bounds.height() * scale));
            Bounds::new(origin, size)
        };
        let drawn = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if let Some(picture) = picture {
                    let corners = Corners::default();
                    window
                        .paint_image(bounds, bounds, corners, picture, 0, false)
                        .unwrap_or_else(|error| log::error!("a page cannot show: {error}"));
                }
                for (mark, color) in marks {
                    let mark = place(&mark) + bounds.origin;
                    window.paint_quad(fill(mark, color));
                }
            },
        );
        let lines = text.as_ref().filter(|_| window.is_a11y_active());
        let lines = lines.map_or_else(Vec::new, |text| accessible::lines(text, place));
        let links = text.iter().flat_map(|text| text.links.iter().enumerate());
        let links = links.map(|(number, link)| {
            let bounds = place(&link.bounds);
            let target = link.target.clone();
            let label: SharedString = match &target {
                LinkTarget::Web(address) => address.as_str().to_owned().into(),
                LinkTarget::Page { index, .. } => tr!("Page {number}", number = index + 1).into(),
            };
            div()
                .id(("link", number))
                .absolute()
                .left(bounds.left())
                .top(bounds.top())
                .w(bounds.size.width)
                .h(bounds.size.height)
                .cursor_pointer()
                .role(Role::Link)
                .aria_label(label.clone())
                .tooltip(Tooltip::new(label).build())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selected_text(cx).is_none_or(|text| text.is_empty()) {
                        this.follow(&target, cx);
                    }
                }))
        });
        let page = div()
            .id(("page", index))
            .debug_selector(move || format!("pdf-page-{}", index + 1))
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .bg(gpui::white())
            .shadow_sm()
            .role(Role::Group)
            .aria_label(tr!("Page {number}", number = index + 1))
            .child(drawn.size_full())
            .children(lines)
            .children(links)
            .when(document.is_broken(index), |page| {
                let label = Label::new(tr!("This page cannot be shown")).tone(Tone::Error);
                page.flex()
                    .justify_center()
                    .child(div().absolute().top(px(24.)).child(label))
            });
        Some(page)
    }

    /// What is selected and found on a page, with its color.
    fn marks(&self, page: usize, text: &Arc<PageText>, cx: &Context<Self>) -> Vec<(Rect, Hsla)> {
        let colors = &cx.theme().colors;
        let mut marks = Vec::new();
        let mut mark = |range: &Range<usize>, color: Hsla| {
            let bounds = text.bounds_of(range).into_iter();
            marks.extend(bounds.map(|bounds| (bounds, color)));
        };
        if let Some(search) = &self.search {
            let current = search.current().filter(|(found, _)| *found == page);
            let current = current.map(|(_, range)| range);
            for range in search.on_page(page) {
                let strength = if current.as_ref() == Some(range) {
                    0.45
                } else {
                    0.3
                };
                mark(range, FOUND.opacity(strength));
            }
        }
        if let Some(range) = self.selected_on(page, cx) {
            mark(&range, colors.accent.opacity(0.3));
        }
        marks
    }

    fn pages(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.follow_layout(window, cx);
        let pages: Vec<_> = shown
            .filter_map(|index| self.page(index, window, cx))
            .collect();
        let view = cx.entity();
        let measure = canvas(
            {
                let view = view.clone();
                move |bounds, _, cx| {
                    if view.read(cx).viewport != bounds {
                        cx.defer(move |cx| {
                            view.update(cx, |this, cx| {
                                this.viewport = bounds;
                                cx.notify();
                            });
                        });
                    }
                }
            },
            move |_, (), window, cx| {
                if !view.read(cx).is_selecting {
                    return;
                }
                // A drag goes on outside of the view.
                let dragged = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        dragged.update(cx, |this, cx| this.drag(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        view.update(cx, |this, cx| {
                            this.is_selecting = false;
                            cx.notify();
                        });
                    }
                });
            },
        );
        let cursor = match self.is_over_text {
            true => CursorStyle::IBeam,
            false => CursorStyle::Arrow,
        };
        let has_selection = self.selection.is_some();
        let size = self.layout.size();
        let content = div()
            .id("pdf-pages")
            .size_full()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::start_selection))
            .on_mouse_move(cx.listener(|this, event, _, cx| {
                if !this.is_selecting {
                    this.drag(event, cx);
                }
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                let zoom = Zoom::scale(this.layout.zoom() * (1. + event.delta));
                this.set_zoom(zoom, Some(event.position), cx);
            }))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(size.width)
                    .h(size.height)
                    .children(pages),
            );
        let menu = move |menu: ui::Menu, _: &mut Window, _: &mut App| {
            menu.item(MenuItem::action(tr!("Copy"), Box::new(Copy)).disabled(!has_selection))
                .item(MenuItem::action(tr!("Select All"), Box::new(SelectAll)))
        };
        ContextMenu::new("pdf-menu", menu)
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(measure.absolute().size_full())
            .child(content)
            .child(Scrollbar::new("pdf-scrollbar", self.scroll.clone()))
    }

    fn show_page_number(&self, page: usize, window: &Window, cx: &mut Context<Self>) {
        let field = self.page_field.read(cx);
        let shown = (page + 1).to_string();
        if field.focus_handle(cx).contains_focused(window, cx) || field.text(cx) == shown {
            return;
        }
        let field = self.page_field.clone();
        cx.defer(move |cx| field.update(cx, |field, cx| field.set_text(&shown, cx)));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let has_others = modifiers.platform || modifiers.control || modifiers.alt;
        if has_others || !self.focus.is_focused(window) {
            return;
        }
        let screen = self.viewport.size.height - px(40.);
        let hidden = self.scroll.max_offset().y;
        let distance = match event.keystroke.key.as_str() {
            "down" => px(40.),
            "up" => px(-40.),
            "pagedown" => screen,
            "pageup" => -screen,
            "space" if modifiers.shift => -screen,
            "space" => screen,
            "home" => -hidden,
            "end" => hidden,
            "right" => return self.step_page(true, cx),
            "left" => return self.step_page(false, cx),
            _ => return,
        };
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - distance).clamp(-hidden, Pixels::ZERO);
        self.scroll.set_offset(offset);
        cx.stop_propagation();
        cx.notify();
    }

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let document = self.document.read(cx);
        let count = document.pages().len();
        let page = self.place.page.min(count.saturating_sub(1));
        let has_missing = document.text(page).is_some_and(|text| text.has_missing);
        self.show_page_number(page, window, cx);
        let button = |id: &'static str, icon, label: Text| {
            Button::icon_only(id, icon, label).size(ControlSize::Small)
        };
        let view = cx.weak_entity();
        let zoom = self.zoom;
        let zoom_label = round_zoom(self.layout.zoom());
        let zoom_button = Button::new("pdf-zoom", zoom_label)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small);
        let zoom_menu = Popover::menu(zoom_button, move |menu, _, _| {
            let choice = |label: SharedString, choice: Zoom| {
                let view = view.clone();
                MenuItem::new(label, move |_, cx| {
                    view.update(cx, |view, cx| view.set_zoom(choice, None, cx))
                        .ok();
                })
                .checked(zoom == choice)
            };
            let menu = menu.item(choice(tr!("Fit Width").into(), Zoom::FitWidth));
            let scales = [0.5, 0.75, 1., 1.25, 1.5, 2., 3., 4.];
            scales.into_iter().fold(menu.separator(), |menu, scale| {
                menu.item(choice(round_zoom(scale), Zoom::Scale(scale)))
            })
        });
        row(cx)
            .child(
                div().debug_selector(|| "pdf-sidebar-button".into()).child(
                    button(
                        "pdf-sidebar",
                        IconName::ListUnordered,
                        tr!("Pages and Outline"),
                    )
                    .pressed(self.shows_sidebar)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx))),
                ),
            )
            .child(
                button("pdf-previous", IconName::ChevronUp, tr!("Previous Page"))
                    .disabled(page == 0 && self.place.top <= 1.)
                    .on_click(cx.listener(|this, _, _, cx| this.step_page(false, cx))),
            )
            .child(
                button("pdf-next", IconName::ChevronDown, tr!("Next Page"))
                    .disabled(page + 1 >= count)
                    .on_click(cx.listener(|this, _, _, cx| this.step_page(true, cx))),
            )
            .child(div().w(px(52.)).child(self.page_field.clone()))
            .child(Label::new(tr!("of {count}")).tone(Tone::Muted))
            .child(div().flex_1())
            .when(has_missing, |bar| {
                bar.child(
                    div()
                        .id("pdf-missing")
                        .debug_selector(|| "pdf-missing".into())
                        .child(Label::new(tr!("Some text is missing")).tone(Tone::Muted))
                        .tooltip(
                            Tooltip::new(tr!(
                                "This page has characters in a font that is neither in the file \
                                 nor on this computer."
                            ))
                            .build(),
                        ),
                )
            })
            .child(
                button("pdf-zoom-out", IconName::Minus, tr!("Zoom Out"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, cx))),
            )
            .child(zoom_menu)
            .child(
                button("pdf-zoom-in", IconName::Plus, tr!("Zoom In"))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, cx))),
            )
            .child(
                button("pdf-find", IconName::Search, tr!("Find"))
                    .pressed(self.shows_find)
                    .on_click(cx.listener(|this, _, window, cx| match this.shows_find {
                        true => this.close_find(window, cx),
                        false => this.open_find(window, cx),
                    })),
            )
    }

    fn find_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let has_match = self.search.as_ref().and_then(Search::current).is_some();
        let step = |id: &'static str, icon, label: Text, forward| {
            Button::icon_only(id, icon, label)
                .size(ControlSize::Small)
                .disabled(!has_match)
                .on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx)))
        };
        let status = self.find_status(cx);
        row(cx)
            .child(
                div()
                    .flex_1()
                    .max_w(px(320.))
                    .child(self.find_field.clone()),
            )
            .children(
                status
                    .clone()
                    .map(|status| Label::new(status).tone(Tone::Muted)),
            )
            .children(status.map(|status| spoken("find-words", status)))
            .child(div().flex_1())
            .child(step(
                "pdf-find-previous",
                IconName::ChevronLeft,
                tr!("Previous Match"),
                false,
            ))
            .child(step(
                "pdf-find-next",
                IconName::ChevronRight,
                tr!("Next Match"),
                true,
            ))
            .child(
                Button::new("pdf-find-done", tr!("Done"))
                    .variant(ButtonVariant::Secondary)
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
    }

    fn open_elsewhere(&self, cx: &App) -> Button {
        let document = self.document.read(cx);
        let vault = document.vault().read(cx).vault();
        let location = vault.location_of(document.path());
        Button::new("pdf-open-elsewhere", tr!("Open in Default App"))
            .variant(ButtonVariant::Outline)
            .icon(IconName::ExternalLink)
            .on_click(move |_, _, cx| cx.open_with_system(&location))
    }

    fn failure(&self, error: SharedString, cx: &Context<Self>) -> impl IntoElement + use<> {
        let document = self.document.clone();
        centered()
            .debug_selector(|| "pdf-failure".into())
            .child(Label::new(tr!("This PDF cannot be shown")).size(LabelSize::Large))
            .child(Label::new(error).tone(Tone::Muted))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div().debug_selector(|| "pdf-try-again".into()).child(
                            Button::new("pdf-try-again", tr!("Try Again"))
                                .variant(ButtonVariant::Outline)
                                .on_click(move |_, _, cx| {
                                    document.update(cx, PdfDocument::start_over);
                                }),
                        ),
                    )
                    .child(self.open_elsewhere(cx)),
            )
    }

    fn password_form(&self, is_wrong: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let hint = match is_wrong {
            true => {
                Label::new(tr!("The password is not right. Try another one.")).tone(Tone::Error)
            }
            false => Label::new(tr!("Pitaya does not keep the password.")).tone(Tone::Muted),
        };
        let open =
            Button::new("pdf-unlock", tr!("Open")).on_click(cx.listener(|this, _, window, cx| {
                let field = this.password.clone();
                this.enter_password(&field, window, cx);
            }));
        centered()
            .debug_selector(|| "pdf-password".into())
            .child(Label::new(tr!("This PDF needs a password")).size(LabelSize::Large))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(220.)).child(self.password.clone()))
                    .child(open),
            )
            .child(hint)
    }
}

fn row(cx: &App) -> gpui::Div {
    let colors = &cx.theme().colors;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(BAR_PADDING)
        .bg(colors.background)
        .border_b_1()
        .border_color(colors.hairline)
}

fn centered() -> gpui::Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
}

impl Render for PdfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.document.read(cx).state().clone();
        let count = self.document.read(cx).pages().len();
        let page = match count {
            0 => "PDF".to_owned(),
            _ => tr!("Page {page} of {count}", page = self.place.page + 1),
        };
        let tells_page = count > 0 && self.focus.is_focused(window);
        let view = div()
            .id("pdf")
            .role(Role::Document)
            .aria_label(page.clone())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().colors.fill_quiet)
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(|this, _: &IncreaseFontSize, _, cx| this.zoom_by(ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.zoom_by(1. / ZOOM_STEP, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| {
                this.set_zoom(Zoom::Scale(1.), None, cx);
            }))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)));
        let view = match state {
            State::Opening => {
                self.want(Wants::default(), cx);
                view.child(centered().child(Spinner::new("pdf-opening", tr!("Opening PDF"))))
            }
            State::NeedsPassword { is_wrong } => view.child(self.password_form(is_wrong, cx)),
            State::Failed(error) => view.child(self.failure(error, cx)),
            State::Open(_) => {
                let pages = self.pages(window, cx).into_any_element();
                if self.shows_sidebar {
                    let place = self.place;
                    self.sidebar
                        .update(cx, |sidebar, cx| sidebar.show_place(place, cx));
                }
                let sidebar = self.shows_sidebar.then(|| self.sidebar.clone());
                view.child(self.bar(window, cx))
                    .when(self.shows_find, |view| view.child(self.find_bar(cx)))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .children(sidebar)
                            .child(div().flex().flex_col().flex_1().min_w_0().child(pages)),
                    )
            }
        };
        view.children(tells_page.then(|| spoken("page-words", page)))
    }
}
