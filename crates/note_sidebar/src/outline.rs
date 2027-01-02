use std::ops::Range;

use editor::{Editor, EditorEvent, Version};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window,
    div, prelude::FluentBuilder, px,
};
use language::{Text, tr};
use live_index::{IndexQuery, LiveIndex, title};
use markdown_ui::LivePreview;
use notes_index::Snapshot;
use row_list::{Row, RowList, RowListEvent, RowPlace, RowTitle};
use ui::{IconName, ListRowKind, ThemeContext, rems_from_px};
use vault::VaultPath;
use workspace::{ActiveItem, NoteView, OpenPanel, Panel, PanelEvent, PanelKind, Side, Workspace};

const INDENT: f32 = 14.;
const LONGEST_TEXT: usize = 200;

/// The headings of the open note, of which the one above the cursor is marked, and the notes that
/// link to it.
pub struct Outline {
    workspace: WeakEntity<Workspace>,
    note: Option<ShownNote>,
    sources: Entity<IndexQuery<Vec<VaultPath>>>,
    list: Entity<RowList<NoteRow>>,
    _subscriptions: [Subscription; 2],
}

struct ShownNote {
    path: VaultPath,
    editor: Entity<Editor>,
    preview: Entity<LivePreview>,
    headings: Vec<Heading>,
    /// Of the text that the headings are from.
    version: Option<Version>,
    current: Option<usize>,
    _subscriptions: [Subscription; 2],
}

struct Heading {
    level: u8,
    text: SharedString,
    start: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NoteRow {
    /// Parts what is above it from the next title.
    Divider,
    Title(Text),
    Heading(HeadingRow),
    /// A note that links to the open one.
    Source(VaultPath),
}

#[derive(PartialEq)]
pub enum NoteRowKey {
    Heading(usize),
    Source(VaultPath),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadingRow {
    pub text: SharedString,
    pub depth: u8,
    /// Whether the cursor is in the part below it.
    pub is_current: bool,
    index: usize,
    start: usize,
}

impl Row for NoteRow {
    type Key = NoteRowKey;

    fn key(&self) -> Option<NoteRowKey> {
        match self {
            Self::Divider | Self::Title(_) => None,
            Self::Heading(heading) => Some(NoteRowKey::Heading(heading.index)),
            Self::Source(note) => Some(NoteRowKey::Source(note.clone())),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        let colors = &cx.theme().colors;
        match self {
            Self::Divider => div()
                .size_full()
                .flex()
                .items_center()
                .child(div().w_full().h(px(1.)).bg(colors.hairline))
                .into_any_element(),
            Self::Title(title) => RowTitle::new(*title).into_any_element(),
            Self::Heading(heading) => {
                let kind = if heading.is_current {
                    ListRowKind::Plain
                } else {
                    ListRowKind::Navigation
                };
                let line = || div().absolute().left(rems_from_px(10.));
                div()
                    .relative()
                    .size_full()
                    .pl(rems_from_px(14. + INDENT * f32::from(heading.depth)))
                    .child(line().h_full().w(px(1.)).bg(colors.hairline))
                    .when(heading.is_current, |row| {
                        row.child(
                            line()
                                .top(rems_from_px(8.))
                                .bottom(rems_from_px(8.))
                                .w(px(2.))
                                .bg(colors.caret),
                        )
                    })
                    .child(place.list_row(heading.text.clone()).kind(kind))
                    .into_any_element()
            }
            Self::Source(note) => place.list_row(title(note).to_owned()).into_any_element(),
        }
    }
}

impl Outline {
    pub const ID: &'static str = "outline";

    pub(crate) fn kind() -> PanelKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            cx.new(|cx| Self::new(request, window, cx))
        };
        PanelKind::new(Self::ID, tr!("Note"), IconName::FileText, Side::Right, open)
    }

    fn new(request: OpenPanel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = cx.new(|cx| RowList::new(tr!("Note"), cx));
        let index = LiveIndex::of(&request.vault, cx);
        let sources = cx.new(|cx| IndexQuery::new(&index, |_| Vec::new(), cx));
        Self {
            _subscriptions: [
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    this.handle(event, window, cx);
                }),
                cx.observe(&sources, |_, _, cx| cx.notify()),
            ],
            sources,
            workspace: request.workspace,
            note: None,
            list,
        }
    }

    pub fn rows<'a>(&self, cx: &'a App) -> &'a [NoteRow] {
        self.list.read(cx).rows()
    }

    fn handle(
        &mut self,
        event: &RowListEvent<NoteRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = &self.note else {
            return;
        };
        let (path, place) = match event {
            RowListEvent::Opened(NoteRow::Heading(row)) => {
                (note.path.clone(), Some(row.start..row.start))
            }
            RowListEvent::Opened(NoteRow::Source(source)) => (source.clone(), None),
            RowListEvent::Left => {
                self.workspace
                    .update(cx, |workspace, cx| workspace.focus_active(window, cx))
                    .ok();
                return;
            }
            _ => return,
        };
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.open_path(path, place, window, cx);
            })
            .ok();
    }

    fn follow_note(&mut self, cx: &mut Context<Self>) {
        let (rows, empty_text) = match &mut self.note {
            Some(note) => {
                note.refresh(cx);
                let sources = self.sources.read(cx).latest();
                let sources = sources.into_iter().flatten().cloned();
                let headings = note.rows().into_iter().map(NoteRow::Heading);
                let headings = titled(tr!("Outline"), headings);
                let mut sources =
                    titled(tr!("Linked from"), sources.map(NoteRow::Source)).peekable();
                let divider = (sources.peek().is_some() && !note.headings.is_empty())
                    .then_some(NoteRow::Divider);
                let rows = headings.chain(divider).chain(sources);
                (
                    rows.collect(),
                    tr!("This note has no headings and no links to it"),
                )
            }
            None => (Vec::new(), tr!("Open a note to see its headings")),
        };
        let current = rows.iter().find_map(|row| match row {
            NoteRow::Heading(heading) if heading.is_current => row.key(),
            _ => None,
        });
        let has_moved = self.list.read(cx).rows() != rows;
        self.list.update(cx, |list, cx| {
            list.set_rows(rows, empty_text, cx);
            if let Some(current) = current.filter(|_| has_moved) {
                list.reveal(&current);
            }
        });
    }
}

/// The rows below their title, or nothing when there are none.
fn titled(title: Text, rows: impl Iterator<Item = NoteRow>) -> impl Iterator<Item = NoteRow> {
    let mut rows = rows.peekable();
    let title = rows.peek().map(|_| NoteRow::Title(title));
    title.into_iter().chain(rows)
}

impl ShownNote {
    /// Reads the headings again when the text changed. While a long note is parsed, the old ones
    /// stay.
    fn refresh(&mut self, cx: &App) {
        let editor = self.editor.read(cx);
        let text = editor.snapshot();
        if self.version != Some(text.version())
            && let Some(document) = self.preview.read(cx).document()
            && document.len() == text.len()
        {
            let heading = |place: Range<usize>, start, level| Heading {
                level,
                text: search::excerpt(&text.slice(place), LONGEST_TEXT).into(),
                start,
            };
            let headings = document.headings().map(|found| {
                let start = found.resolve(found.span).start;
                heading(found.resolve(found.text), start, found.level)
            });
            self.headings = headings.collect();
            self.version = Some(text.version());
        }
        let cursor = editor.selections().primary().head;
        let above = self
            .headings
            .partition_point(|heading| heading.start <= cursor);
        self.current = above.checked_sub(1);
    }

    fn rows(&self) -> Vec<HeadingRow> {
        let highest = self.headings.iter().map(|heading| heading.level).min();
        let headings = self.headings.iter().enumerate();
        let rows = headings.map(|(index, heading)| HeadingRow {
            text: heading.text.clone(),
            depth: heading.level - highest.unwrap_or_default(),
            is_current: self.current == Some(index),
            index,
            start: heading.start,
        });
        rows.collect()
    }
}

impl EventEmitter<PanelEvent> for Outline {}

impl Focusable for Outline {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Panel for Outline {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note = active.and_then(|active| {
            let path = active.location.path.clone()?;
            let view = active.item.as_ref()?.downcast::<NoteView>()?;
            let view = view.read(cx);
            let (editor, preview) = (view.editor().clone(), view.preview()?.clone());
            Some(ShownNote {
                _subscriptions: [
                    cx.subscribe(&editor, |_, _, event, cx| {
                        if matches!(event, EditorEvent::SelectionsChanged) {
                            cx.notify();
                        }
                    }),
                    cx.observe(&preview, |_, _, cx| cx.notify()),
                ],
                path,
                editor,
                preview,
                headings: Vec::new(),
                version: None,
                current: None,
            })
        });
        let shown = self.note.as_ref().map(|note| note.path.clone());
        self.sources.update(cx, |sources, cx| {
            let ask = move |notes: &Snapshot| {
                let links = shown.iter().flat_map(|note| notes.backlinks(note));
                links.map(|links| links.source.clone()).collect()
            };
            sources.ask(ask, cx);
        });
        cx.notify();
    }
}

impl Render for Outline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sources.update(cx, |sources, cx| sources.refresh(cx));
        self.follow_note(cx);
        div()
            .size_full()
            .px(rems_from_px(12.))
            .pt(rems_from_px(8.))
            .pb(rems_from_px(24.))
            .child(self.list.clone())
    }
}
