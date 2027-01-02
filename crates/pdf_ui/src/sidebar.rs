//! The list of the pages and the outline, beside the pages.

use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, Context, Corners, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, canvas, div, prelude::FluentBuilder,
    px, relative,
};
use language::{Text, tr};
use pdf::{LinkTarget, OutlineEntry, PageSize, PixelSize};
use row_list::{Row, RowList, RowListEvent, RowPlace};
use rustc_hash::FxHashSet;
use ui::{ControlSize, Label, LabelSize, SegmentedControl, ThemeContext, Tone, rems_from_px};

use crate::{
    document::{Outline, PdfDocument, Wants},
    layout::Place,
};

const WIDTH: Pixels = px(208.);
/// The most that a small picture of a page takes.
const PICTURE_WIDTH: f32 = 128.;
const PICTURE_HEIGHT: f32 = 148.;
const PAGE_ROW_HEIGHT: Pixels = px(188.);
const INDENT: f32 = 14.;
/// Entries below this depth do not go further in, so that something of them shows.
const MOST_INDENTS: usize = 6;
/// An entry leads to a place that rounding can move up a little.
const ROUNDING: f32 = 2.;
/// How much of a page can be above its first title when the page starts with that title.
const PAGE_MARGIN: f32 = 0.25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Contents {
    #[default]
    Pages,
    Outline,
}

impl Contents {
    const ALL: [Self; 2] = [Self::Pages, Self::Outline];

    fn label(self) -> Text {
        match self {
            Self::Pages => tr!("Pages"),
            Self::Outline => tr!("Outline"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SidebarEvent {
    Follow(LinkTarget),
    /// The user pressed `escape`.
    Left,
}

pub struct Sidebar {
    document: Entity<PdfDocument>,
    contents: Contents,
    pages: Entity<RowList<PageRow>>,
    /// What the rows of the pages are from: the pages, and which one is marked.
    listed: (Arc<[PageSize]>, usize),
    outline: Entity<RowList<EntryRow>>,
    entries: Arc<[OutlineEntry]>,
    /// The entries that the user opened or closed, against what the file says.
    toggled: FxHashSet<usize>,
    place: Place,
    _subscriptions: [Subscription; 2],
}

#[derive(Clone, PartialEq)]
struct PageRow {
    document: Entity<PdfDocument>,
    index: usize,
    size: PageSize,
    is_current: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntryRow {
    pub title: SharedString,
    pub depth: usize,
    /// `None` for an entry that holds no others.
    pub is_expanded: Option<bool>,
    /// Whether the page on the screen belongs to it.
    pub is_current: bool,
    index: usize,
    target: Option<LinkTarget>,
}

/// The size on the screen, and that of its picture.
fn small_size(page: PageSize, window: &Window) -> (gpui::Size<Pixels>, PixelSize) {
    let scale = (PICTURE_WIDTH / page.width).min(PICTURE_HEIGHT / page.height);
    let side = |side: f32| px((side * scale).max(1.));
    (
        gpui::size(side(page.width), side(page.height)),
        page.pixels(scale * window.scale_factor()),
    )
}

impl Row for PageRow {
    type Key = usize;

    fn key(&self) -> Option<usize> {
        Some(self.index)
    }

    fn view(&self, place: RowPlace<Self>, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = cx.theme();
        let (size, pixels) = small_size(self.size, window);
        let document = self.document.read(cx);
        let picture = document.picture(self.index, pixels).cloned();
        let drawn = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if let Some(picture) = picture {
                    window
                        .paint_image(bounds, bounds, Corners::default(), picture, 0, false)
                        .unwrap_or_else(|error| log::error!("a page cannot show: {error}"));
                }
            },
        );
        let number = self.index + 1;
        let is_marked = self.is_current || place.is_selected;
        div()
            .id(("small-page", self.index))
            .debug_selector(move || format!("pdf-small-page-{number}"))
            .role(Role::ListItem)
            .aria_label(tr!("Page {number}"))
            .aria_selected(self.is_current)
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .gap(rems_from_px(4.))
            .pb(rems_from_px(4.))
            .rounded(theme.metrics.row_radius)
            .cursor_pointer()
            .when(is_marked, |row| row.bg(theme.colors.fill_selected))
            .when(!is_marked, |row| {
                row.hover(|row| row.bg(theme.colors.fill_quiet))
            })
            .child(
                div()
                    .w(size.width)
                    .h(size.height)
                    .bg(gpui::white())
                    .shadow_sm()
                    .child(drawn.size_full()),
            )
            .child(
                Label::new(number.to_string())
                    .size(LabelSize::Small)
                    .tone(Tone::Muted),
            )
            .on_click(move |_, window, cx| {
                place.select(window, cx);
                place.emit(RowListEvent::Opened, cx);
            })
            .into_any_element()
    }
}

impl Row for EntryRow {
    type Key = usize;

    fn key(&self) -> Option<usize> {
        Some(self.index)
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        let is_marked = self.is_current || place.is_selected;
        let label = place.list_row(self.title.clone()).selected(is_marked);
        div()
            .flex()
            .size_full()
            .pl(px(INDENT * self.depth.min(MOST_INDENTS) as f32))
            .child(place.chevron(self.is_expanded, cx))
            .child(div().flex_1().min_w_0().child(label))
            .into_any_element()
    }
}

impl Sidebar {
    pub(crate) fn new(document: Entity<PdfDocument>, cx: &mut Context<Self>) -> Self {
        let pages =
            cx.new(|cx| RowList::<PageRow>::new(tr!("Pages"), cx).with_row_height(PAGE_ROW_HEIGHT));
        let outline = cx.new(|cx| RowList::new(tr!("Outline"), cx));
        let subscriptions = [
            cx.subscribe(&pages, |_, _, event, cx| match event {
                RowListEvent::Opened(row) => {
                    let target = LinkTarget::Page {
                        index: row.index,
                        top: None,
                    };
                    cx.emit(SidebarEvent::Follow(target));
                }
                RowListEvent::Left => cx.emit(SidebarEvent::Left),
                _ => {}
            }),
            cx.subscribe(&outline, Self::on_outline),
        ];
        let view = cx.entity_id();
        cx.on_release(move |this, cx| {
            this.document.update(cx, |document, _| document.leave(view));
        })
        .detach();
        Self {
            document,
            contents: Contents::default(),
            pages,
            listed: Default::default(),
            outline,
            entries: Arc::default(),
            toggled: FxHashSet::default(),
            place: Place::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn show(&mut self, contents: Contents, cx: &mut Context<Self>) {
        self.contents = contents;
        cx.notify();
    }

    pub fn entries<'a>(&self, cx: &'a App) -> &'a [EntryRow] {
        self.outline.read(cx).rows()
    }

    /// Marks where the pages are.
    pub(crate) fn show_place(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.place != place {
            self.place = place;
            cx.notify();
        }
    }

    fn on_outline(
        &mut self,
        list: Entity<RowList<EntryRow>>,
        event: &RowListEvent<EntryRow>,
        cx: &mut Context<Self>,
    ) {
        match event {
            RowListEvent::Opened(row) => match &row.target {
                Some(target) => cx.emit(SidebarEvent::Follow(target.clone())),
                None => self.toggle(row, cx),
            },
            RowListEvent::Toggled(row) => self.toggle(row, cx),
            RowListEvent::Expanded(row) if row.is_expanded == Some(false) => self.toggle(row, cx),
            RowListEvent::Collapsed(row) if row.is_expanded == Some(true) => self.toggle(row, cx),
            RowListEvent::Collapsed(row) => {
                let mut before = self.entries[..row.index].iter();
                if let Some(parent) = before.rposition(|entry| entry.depth < row.depth) {
                    list.update(cx, |list, cx| list.select_key(&parent, cx));
                }
            }
            RowListEvent::Left => cx.emit(SidebarEvent::Left),
            _ => {}
        }
    }

    fn toggle(&mut self, row: &EntryRow, cx: &mut Context<Self>) {
        if row.is_expanded.is_some() {
            if !self.toggled.remove(&row.index) {
                self.toggled.insert(row.index);
            }
            cx.notify();
        }
    }

    fn page_rows(&self) -> Vec<PageRow> {
        let (pages, current) = &self.listed;
        let rows = pages.iter().enumerate().map(|(index, size)| PageRow {
            document: self.document.clone(),
            index,
            size: *size,
            is_current: index == *current,
        });
        rows.collect()
    }

    fn entry_rows(&self, cx: &App) -> Vec<EntryRow> {
        let mut rows = Vec::new();
        let mut hidden_below = None;
        for (index, entry) in self.entries.iter().enumerate() {
            if hidden_below.is_some_and(|depth| entry.depth > depth) {
                continue;
            }
            let next = self.entries.get(index + 1);
            let holds_others = next.is_some_and(|next| next.depth > entry.depth);
            let is_open = entry.is_open != self.toggled.contains(&index);
            hidden_below = (holds_others && !is_open).then_some(entry.depth);
            rows.push(EntryRow {
                title: match entry.title.as_str() {
                    "" => tr!("Untitled").into(),
                    title => title.to_owned().into(),
                },
                depth: entry.depth,
                is_expanded: holds_others.then_some(is_open),
                is_current: false,
                index,
                target: entry.target.clone(),
            });
        }
        let places = rows.iter().enumerate().filter_map(|(row, entry)| {
            let Some(LinkTarget::Page { index, top }) = entry.target else {
                return None;
            };
            Some(((index, top.unwrap_or_default()), row))
        });
        let mut top = self.place.top;
        if top <= ROUNDING {
            let pages = self.document.read(cx).pages();
            let height = pages.get(self.place.page).map_or(0., |page| page.height);
            let tops = places.clone().map(|(place, _)| place);
            let tops = tops.filter(|(page, _)| *page == self.place.page);
            let first = tops.map(|(_, top)| top).min_by(f32::total_cmp);
            top = first
                .filter(|first| *first <= height * PAGE_MARGIN)
                .unwrap_or(top);
        }
        let here = (self.place.page, top + ROUNDING);
        let above = places.filter(|(place, _)| *place <= here);
        let current = above.max_by(|((page, top), _), ((other, other_top), _)| {
            page.cmp(other).then(top.total_cmp(other_top))
        });
        if let Some((_, current)) = current {
            rows[current].is_current = true;
        }
        rows
    }

    fn follow_document(&mut self, cx: &mut Context<Self>) {
        match self.contents {
            Contents::Pages => {
                let pages = self.document.read(cx).pages();
                let current = self.place.page;
                if Arc::ptr_eq(&pages, &self.listed.0) && current == self.listed.1 {
                    return;
                }
                self.listed = (pages, current);
                let rows = self.page_rows();
                self.pages.update(cx, |list, cx| {
                    list.set_rows(rows, "", cx);
                    list.reveal(&current);
                });
            }
            Contents::Outline => {
                let empty_text = match self.document.read(cx).outline().clone() {
                    Outline::Unread => "",
                    Outline::Read(entries) => {
                        if !Arc::ptr_eq(&entries, &self.entries) {
                            self.entries = entries;
                            self.toggled.clear();
                        }
                        tr!("This PDF has no outline").as_str()
                    }
                    Outline::Broken => tr!("The outline of this PDF cannot be read").as_str(),
                };
                let rows = self.entry_rows(cx);
                let current = |rows: &[EntryRow]| {
                    let mut rows = rows.iter();
                    rows.find(|row| row.is_current).map(|row| row.index)
                };
                self.outline.update(cx, |list, cx| {
                    let new = current(&rows);
                    let has_moved = current(list.rows()) != new;
                    list.set_rows(rows, empty_text, cx);
                    if let Some(new) = new.filter(|_| has_moved) {
                        list.reveal(&new);
                    }
                });
            }
        }
    }

    /// Says what is needed, once it is known which rows show.
    fn want(&self, window: &Window, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        let wants = match self.contents {
            Contents::Pages => {
                let list = self.pages.read(cx);
                let shown = list.rows().get(list.shown()).unwrap_or_default().iter();
                let thumbnails = shown.map(|row| (row.index, small_size(row.size, window).1));
                Wants {
                    thumbnails: thumbnails.collect(),
                    ..Wants::default()
                }
            }
            Contents::Outline => Wants {
                outline: true,
                ..Wants::default()
            },
        };
        self.document
            .update(cx, |document, cx| document.want(view, wants, cx));
    }
}

impl EventEmitter<SidebarEvent> for Sidebar {}

impl Focusable for Sidebar {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.contents {
            Contents::Pages => self.pages.focus_handle(cx),
            Contents::Outline => self.outline.focus_handle(cx),
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_document(cx);
        let view = cx.entity();
        let labels = Contents::ALL.map(Contents::label);
        let selected = Contents::ALL.iter().position(|one| *one == self.contents);
        let choice = SegmentedControl::new(
            "pdf-sidebar-contents",
            tr!("Sidebar"),
            labels,
            selected.unwrap_or_default(),
        )
        .size(ControlSize::Small)
        .on_select({
            let view = view.clone();
            move |index, _, cx| view.update(cx, |this, cx| this.show(Contents::ALL[index], cx))
        });
        let list = match self.contents {
            Contents::Pages => self.pages.clone().into_any_element(),
            Contents::Outline => self.outline.clone().into_any_element(),
        };
        // It comes after the list, which knows by then what it shows.
        let after = canvas(
            move |_, window, cx| view.update(cx, |this, cx| this.want(window, cx)),
            |_, (), _, _| {},
        );
        let colors = &cx.theme().colors;
        div()
            .debug_selector(|| "pdf-sidebar".into())
            .flex()
            .flex_col()
            .flex_none()
            .w(WIDTH)
            .max_w(relative(0.5))
            .h_full()
            .bg(colors.background)
            .border_r_1()
            .border_color(colors.hairline)
            .child(
                div()
                    .flex()
                    .justify_center()
                    .p(rems_from_px(8.))
                    .child(choice),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(rems_from_px(8.))
                    .pb(rems_from_px(8.))
                    .child(list),
            )
            .child(after.absolute().size_0())
    }
}
