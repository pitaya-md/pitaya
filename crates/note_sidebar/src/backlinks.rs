use std::ops::Range;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div, prelude::FluentBuilder,
};
use language::tr;
use live_index::{Answered, IndexQuery, LiveIndex, title};
use notes_index::{Link, SearchText, Snapshot};
use row_list::{Row, RowList, RowListEvent, RowPlace, RowTitle};
use search::{CancelToken, Query};
use ui::{Button, ButtonVariant, ControlSize, IconName, rems_from_px};
use vault::{Vault, VaultPath};
use workspace::{
    ActiveItem, NoteSpot, OpenPanel, OpenVault, Panel, PanelEvent, PanelKind, PanelTarget, Side,
    Workspace,
};

const MOST_UNLINKED: usize = 20;

/// What links to the open note, and which of its own links lead nowhere.
pub struct Backlinks {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    note: Option<VaultPath>,
    linked: Entity<IndexQuery<Vec<LinkRow>>>,
    unlinked: Unlinked,
    list: Entity<RowList<LinkRow>>,
    _subscriptions: [Subscription; 3],
}

/// Notes that name the open one without a link to it. They are looked for on request.
enum Unlinked {
    NotAsked,
    Searching {
        _task: Task<()>,
        cancel: CancelToken,
    },
    Found(Vec<LinkRow>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkRow {
    Title {
        title: SharedString,
        count: Option<usize>,
    },
    /// A place in another note.
    Mention {
        note: VaultPath,
        passage: SharedString,
        marks: Vec<Range<usize>>,
        range: Range<usize>,
        is_linked: bool,
    },
    /// A link of the open note to one that does not exist, and where that would be.
    Missing { note: VaultPath },
}

#[derive(PartialEq)]
pub struct LinkRowKey {
    is_linked: bool,
    note: VaultPath,
    start: usize,
}

impl Row for LinkRow {
    type Key = LinkRowKey;

    fn key(&self) -> Option<LinkRowKey> {
        match self {
            Self::Title { .. } => None,
            Self::Mention {
                note,
                range,
                is_linked,
                ..
            } => Some(LinkRowKey {
                is_linked: *is_linked,
                note: note.clone(),
                start: range.start,
            }),
            Self::Missing { note } => Some(LinkRowKey {
                is_linked: false,
                note: note.clone(),
                start: 0,
            }),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        match self {
            Self::Title { title, count } => match count {
                Some(count) => RowTitle::new(title.clone()).count(*count),
                None => RowTitle::new(title.clone()),
            }
            .into_any_element(),
            Self::Mention {
                note,
                passage,
                marks,
                range,
                ..
            } => {
                let row = place.list_row(title(note).to_owned());
                let row = row.detail(passage.clone(), marks.clone());
                NoteSpot::row(note.clone(), range.start, row).into_any_element()
            }
            Self::Missing { note } => place
                .list_row(title(note).to_owned())
                .icon(IconName::FilePlus)
                .detail(tr!("Create this note"), Vec::new())
                .into_any_element(),
        }
    }
}

/// The text around a link as a reader sees it, and the part of it that is the link.
fn shown(link: &Link) -> (String, Vec<Range<usize>>) {
    let Some(target) = &link.mark else {
        return (search::passage_near(link.passage, &(0..0)).0, Vec::new());
    };
    let (passage, mut mark) = search::passage_near(link.passage, target);
    if let Some(alias) = link.alias.filter(|_| mark.is_empty()) {
        // The alias of a wikilink follows the target, and the label of a Markdown link is before.
        if passage[mark.start..].starts_with(alias) {
            mark.end += alias.len();
        } else if passage[..mark.start].ends_with(alias) {
            mark.start -= alias.len();
        }
    }
    (passage, vec![mark])
}

fn linked_rows(notes: &Snapshot, note: &VaultPath) -> Vec<LinkRow> {
    let mut rows = Vec::new();
    let backlinks = notes.backlinks(note);
    let mentions = backlinks.iter().flat_map(|backlinks| {
        let mut last_line = None;
        backlinks.links.iter().filter_map(move |link| {
            if last_line.replace(link.line) == Some(link.line) {
                return None;
            }
            let (passage, marks) = shown(link);
            Some(LinkRow::Mention {
                note: backlinks.source.clone(),
                passage: passage.into(),
                marks,
                range: link.range.clone(),
                is_linked: true,
            })
        })
    });
    rows.extend(mentions);
    let missing = notes.missing_links(note);
    if !rows.is_empty() {
        let title = tr!("Linked mentions").into();
        let count = Some(rows.len());
        rows.insert(0, LinkRow::Title { title, count });
    }
    if !missing.is_empty() {
        rows.push(LinkRow::Title {
            title: tr!("Links to missing notes").into(),
            count: Some(missing.len()),
        });
        let missing = missing.into_iter();
        rows.extend(missing.map(|missing| LinkRow::Missing { note: missing.path }));
    }
    rows
}

fn unlinked_rows(
    note: &VaultPath,
    index: &search::Snapshot,
    linked: &[VaultPath],
    vault: &Vault,
    cancel: &CancelToken,
) -> Vec<LinkRow> {
    let query = Query::parse(&format!("\"{}\"", title(note).replace('"', " ")));
    let most = MOST_UNLINKED + linked.len() + 1;
    let Ok(results) = index.search(&query, most, cancel) else {
        return Vec::new();
    };
    let sources = results.hits.iter().filter_map(|hit| {
        let source = VaultPath::parse(&hit.note.path).ok()?;
        (source != *note && !linked.contains(&source)).then_some(source)
    });
    let mentions = sources.filter_map(|source| {
        let shown = SearchText::of(&vault.read(&source).ok()?);
        let matches = query.matches(&shown.text, 1);
        let snippet = matches.snippets.into_iter().next()?;
        Some(LinkRow::Mention {
            note: source,
            passage: snippet.text.into(),
            marks: snippet.highlights,
            range: shown.place_in_file(matches.ranges.into_iter().next()?),
            is_linked: false,
        })
    });
    mentions.take(MOST_UNLINKED).collect()
}

impl Backlinks {
    pub const ID: &'static str = "backlinks";

    pub(crate) fn kind() -> PanelKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            cx.new(|cx| Self::new(request, window, cx))
        };
        PanelKind::new(
            Self::ID,
            tr!("Backlinks"),
            IconName::Link,
            Side::Right,
            open,
        )
    }

    fn new(request: OpenPanel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenPanel {
            vault, workspace, ..
        } = request;
        let index = LiveIndex::of(&vault, cx);
        let linked = cx.new(|cx| IndexQuery::new(&index, |_| Vec::new(), cx));
        let list = cx.new(|cx| RowList::new(tr!("Backlinks"), cx).with_details());
        Self {
            _subscriptions: [
                cx.observe(&linked, |_, _, cx| cx.notify()),
                cx.subscribe(&linked, |this, _, _: &Answered, cx| this.show_rows(cx)),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    this.handle(event, window, cx);
                }),
            ],
            vault,
            workspace,
            note: None,
            linked,
            unlinked: Unlinked::NotAsked,
            list,
        }
    }

    /// The rows that show, with the titles between them.
    pub fn rows<'a>(&self, cx: &'a App) -> &'a [LinkRow] {
        self.list.read(cx).rows()
    }

    fn set_note(&mut self, note: Option<VaultPath>, cx: &mut Context<Self>) {
        if self.note == note {
            return;
        }
        self.note.clone_from(&note);
        self.forget_unlinked();
        self.linked.update(cx, |linked, cx| {
            linked.ask(
                move |notes| {
                    let note = note.as_ref();
                    note.map_or_else(Vec::new, |note| linked_rows(notes, note))
                },
                cx,
            );
        });
        self.show_rows(cx);
    }

    fn show_rows(&mut self, cx: &mut Context<Self>) {
        let mut rows = self.linked.read(cx).latest().cloned().unwrap_or_default();
        if let Unlinked::Found(found) = &self.unlinked {
            rows.push(LinkRow::Title {
                title: match found.len() {
                    0 => tr!("No unlinked mentions").into(),
                    _ => tr!("Unlinked mentions").into(),
                },
                count: Some(found.len()).filter(|count| *count > 0),
            });
            rows.extend(found.iter().cloned());
        }
        let empty_text = match self.note {
            Some(_) => tr!("No other note links here"),
            None => tr!("Open a note to see what links to it"),
        };
        self.list
            .update(cx, |list, cx| list.set_rows(rows, empty_text, cx));
        cx.notify();
    }

    fn forget_unlinked(&mut self) {
        if let Unlinked::Searching { cancel, .. } = &self.unlinked {
            cancel.cancel();
        }
        self.unlinked = Unlinked::NotAsked;
    }

    /// Looks for the title of the note in the text of the others.
    pub fn find_unlinked(&mut self, cx: &mut Context<Self>) {
        let Some(note) = self.note.clone() else {
            return;
        };
        self.forget_unlinked();
        let open = self.vault.read(cx);
        let vault = open.vault().clone();
        let index = open.search().read(cx).snapshot().clone();
        let linked = self.linked.read(cx).latest().into_iter().flatten();
        let linked: Vec<_> = linked
            .filter_map(|row| match row {
                LinkRow::Mention { note, .. } => Some(note.clone()),
                _ => None,
            })
            .collect();
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let found = cx
            .background_spawn(async move { unlinked_rows(&note, &index, &linked, &vault, &token) });
        let task = cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                this.unlinked = Unlinked::Found(found);
                this.show_rows(cx);
            })
            .ok();
        });
        self.unlinked = Unlinked::Searching {
            _task: task,
            cancel,
        };
        cx.notify();
    }

    fn handle(
        &mut self,
        event: &RowListEvent<LinkRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RowListEvent::Opened(LinkRow::Mention { note, range, .. }) => {
                self.workspace
                    .update(cx, |workspace, cx| {
                        workspace.open_path(note.clone(), Some(range.clone()), window, cx);
                    })
                    .ok();
            }
            RowListEvent::Opened(LinkRow::Missing { note }) => {
                self.create(note.clone(), window, cx);
            }
            RowListEvent::Left => {
                self.workspace
                    .update(cx, |workspace, cx| workspace.focus_active(window, cx))
                    .ok();
            }
            _ => {}
        }
    }

    fn create(&self, note: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let created = self
            .vault
            .update(cx, |vault, cx| vault.create_note(note, cx));
        let workspace = self.workspace.clone();
        window
            .spawn(cx, async move |cx| {
                let created = created.await;
                workspace
                    .update_in(cx, |workspace, window, cx| match created {
                        Ok(path) => workspace.open_path(path, None, window, cx),
                        Err(error) => {
                            workspace.report(tr!("The note was not created").as_str(), &error, cx)
                        }
                    })
                    .ok();
            })
            .detach();
    }
}

impl EventEmitter<PanelEvent> for Backlinks {}

impl Focusable for Backlinks {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Panel for Backlinks {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = active.and_then(|active| active.location.path.clone());
        self.set_note(note.filter(VaultPath::is_markdown), cx);
    }

    fn target(&self, cx: &App) -> PanelTarget {
        let selected = self.list.read(cx).selected();
        PanelTarget::Selection(selected.and_then(|row| match row {
            LinkRow::Mention { note, .. } => Some(note.clone()),
            _ => None,
        }))
    }
}

impl Render for Backlinks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.linked.update(cx, |linked, cx| linked.refresh(cx));
        let is_searching = matches!(self.unlinked, Unlinked::Searching { .. });
        let can_search = self.note.is_some() && !matches!(self.unlinked, Unlinked::Found(_));
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(rems_from_px(12.))
            .pt(rems_from_px(8.))
            .pb(rems_from_px(24.))
            .child(div().flex_1().min_h_0().child(self.list.clone()))
            .when(can_search, |panel| {
                panel.child(
                    div().pt(rems_from_px(8.)).flex().child(
                        Button::new("find-unlinked", tr!("Find Unlinked Mentions"))
                            .variant(ButtonVariant::Ghost)
                            .size(ControlSize::Small)
                            .disabled(is_searching)
                            .on_click(cx.listener(|this, _, _, cx| this.find_unlinked(cx))),
                    ),
                )
            })
    }
}
