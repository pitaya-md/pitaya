use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, WeakEntity, Window, div,
};
use language::tr;
use row_list::{Row, RowList, RowListEvent, RowPlace};
use settings_ui::DialogHeader;
use sync_engine::{ConflictVersions, Resolution};
use text_changes::Changes;
use ui::{
    Card, Label, LabelSize, ModalKind, Spinner, ThemeContext, Toast, ToastKind, Tone, rems_from_px,
};
use vault::VaultPath;
use workspace::Workspace;

use crate::{
    VaultSync,
    both_versions::{Side, Versions},
    form::{button, confirm},
};

const WIDTH: f32 = 720.;
const LIST_WIDTH: f32 = 220.;
const NARROWEST_CARD: f32 = 200.;

/// The notes that changed here and on another device in the same place, with what differs between
/// the two versions of each, so that a person sees both before one of them stays.
pub struct ConflictView {
    sync: WeakEntity<VaultSync>,
    workspace: WeakEntity<Workspace>,
    list: Entity<RowList<NoteRow>>,
    shown: Option<Shown>,
    problem: Option<SharedString>,
    is_deciding: bool,
    chosen: Side,
    /// Whether there is or was more than one note, so that the list does not go away while the
    /// person works through it.
    has_list: bool,
    focus: FocusHandle,
    opening: Task<()>,
    deciding: Task<()>,
    _subscriptions: [Subscription; 3],
}

struct Shown {
    note: VaultPath,
    content: Content,
}

enum Content {
    Loading,
    Versions(Versions),
    /// Why there is nothing to compare.
    Nothing(SharedString),
}

#[derive(Clone, PartialEq)]
struct NoteRow(VaultPath);

impl Row for NoteRow {
    type Key = VaultPath;

    fn key(&self) -> Option<VaultPath> {
        Some(self.0.clone())
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        let folder = self.0.parent().filter(|folder| !folder.is_root());
        let folder = folder.map(|folder| folder.to_string()).unwrap_or_default();
        let row = place.list_row(name(&self.0).to_owned());
        row.detail(folder, Vec::new()).into_any_element()
    }
}

fn name(note: &VaultPath) -> &str {
    match note.is_markdown() {
        true => note.split_extension().0,
        false => note.name(),
    }
}

fn compare(versions: ConflictVersions) -> Option<Changes> {
    let local = String::from_utf8(versions.local).ok()?;
    let remote = String::from_utf8(versions.remote).ok()?;
    Some(Changes::between(&local, &remote))
}

/// Asks before the version of another device replaces the one from here.
pub(crate) fn confirm_theirs(note: &VaultPath, window: &mut Window, cx: &mut App) -> Task<bool> {
    confirm(
        tr!("Use the other version of “{note}”?"),
        tr!("What you wrote on this computer in the parts that differ is removed."),
        tr!("Use the Other Version"),
        window,
        cx,
    )
}

impl ConflictView {
    /// Shows the notes that wait for a decision, `first` before the others.
    pub fn open(
        first: Option<&VaultPath>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let sync = VaultSync::of(workspace.vault(), cx);
        if sync.read(cx).conflicts().is_empty() {
            let toast = Toast::new(ToastKind::Info, tr!("No note needs a decision"));
            workspace.show_toast(toast, cx);
            return;
        }
        let this = cx.weak_entity();
        let view = cx.new(|cx| Self::new(&sync, first, this, window, cx));
        let focus = match view.read(cx).has_list {
            true => view.read(cx).list.focus_handle(cx),
            false => view.focus_handle(cx),
        };
        workspace.open_modal(ModalKind::Dialog, tr!("Sync conflicts"), view, window, cx);
        window.focus(&focus, cx);
    }

    fn new(
        sync: &Entity<VaultSync>,
        first: Option<&VaultPath>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = cx.new(|cx| {
            RowList::new(tr!("Notes with a conflict"), cx)
                .with_details()
                .beside_content()
        });
        let subscriptions = [
            cx.observe(sync, |this, sync, cx| this.follow_conflicts(&sync, cx)),
            cx.observe_in(&list, window, |this, _, _, cx| this.follow_selection(cx)),
            cx.subscribe(&list, |_, _, event, cx| {
                if matches!(event, RowListEvent::Left) {
                    cx.emit(DismissEvent);
                }
            }),
        ];
        let mut this = Self {
            sync: sync.downgrade(),
            workspace,
            list,
            shown: None,
            problem: None,
            is_deciding: false,
            chosen: Side::Mine,
            has_list: false,
            focus: cx.focus_handle(),
            opening: Task::ready(()),
            deciding: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.show_rows(sync, first, cx);
        this
    }

    fn follow_conflicts(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        let conflicts = sync.read(cx).conflicts();
        if conflicts.is_empty() {
            cx.emit(DismissEvent);
            return;
        }
        let shown = self.list.read(cx).rows().iter().map(|row| &row.0);
        if !shown.eq(conflicts) {
            self.show_rows(sync, None, cx);
        }
    }

    fn show_rows(
        &mut self,
        sync: &Entity<VaultSync>,
        first: Option<&VaultPath>,
        cx: &mut Context<Self>,
    ) {
        let notes = sync.read(cx).conflicts().to_vec();
        self.has_list |= notes.len() > 1;
        let shown = self.shown.as_ref().map(|shown| &shown.note);
        let wanted = first.or(shown).filter(|note| notes.contains(note));
        let selected = wanted.or(notes.first()).cloned();
        self.list.update(cx, |list, cx| {
            list.set_rows(notes.into_iter().map(NoteRow).collect(), "", cx);
            if let Some(selected) = selected {
                list.select_key(&selected, cx);
            }
        });
    }

    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let selected = self.list.read(cx).selected().and_then(Row::key);
        if self.shown.as_ref().map(|shown| &shown.note) == selected.as_ref() {
            return;
        }
        self.problem = None;
        self.chosen = Side::Mine;
        self.shown = selected.map(|note| Shown {
            note,
            content: Content::Loading,
        });
        cx.notify();
        let (Some(shown), Some(sync)) = (&self.shown, self.sync.upgrade()) else {
            return;
        };
        let note = shown.note.clone();
        let versions = sync.update(cx, |sync, cx| sync.conflict_versions(note, cx));
        self.opening = cx.spawn(async move |this, cx| {
            let content = match versions.await {
                Ok(versions) => {
                    let changes = cx.background_spawn(async move { compare(versions) });
                    match changes.await {
                        Some(changes) => Content::Versions(Versions::new(&changes)),
                        None => Content::Nothing(tr!("This file has no text to compare.").into()),
                    }
                }
                Err(problem) => Content::Nothing(problem),
            };
            this.update(cx, |this, cx| {
                if let Some(shown) = &mut this.shown {
                    shown.content = content;
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        if let Some(shown) = &self.shown {
            self.decide(shown.note.clone(), Resolution::KeepLocal, cx);
        }
    }

    fn keep_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let note = shown.note.clone();
        let answer = confirm_theirs(&note, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await {
                this.update(cx, |this, cx| {
                    this.decide(note, Resolution::KeepRemote, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn decide(&mut self, note: VaultPath, resolution: Resolution, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade().filter(|_| !self.is_deciding) else {
            return;
        };
        self.is_deciding = true;
        self.problem = None;
        let decided = sync.update(cx, |sync, cx| sync.resolve(note, resolution, cx));
        self.deciding = cx.spawn(async move |this, cx| {
            let decided = decided.await;
            this.update(cx, |this, cx| {
                this.is_deciding = false;
                this.problem = decided.err();
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let note = shown.note.clone();
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.open_path(note, None, window, cx);
            })
            .ok();
        cx.emit(DismissEvent);
    }

    fn cards(&self, shown: &Shown, cx: &Context<Self>) -> impl IntoElement + use<> {
        let card = |side: Side| {
            let (id, title) = match side {
                Side::Mine => ("conflict.mine", tr!("On This Computer")),
                Side::Theirs => ("conflict.theirs", tr!("On the Other Device")),
            };
            let body = match &shown.content {
                Content::Loading => {
                    Spinner::new(id, tr!("Reading both versions")).into_any_element()
                }
                Content::Versions(versions) => match side {
                    Side::Mine => versions.mine.view("conflict.my-text", cx),
                    Side::Theirs => versions.theirs.view("conflict.their-text", cx),
                },
                Content::Nothing(reason) => Label::new(reason.clone())
                    .tone(Tone::Muted)
                    .into_any_element(),
            };
            let choose = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.chosen = side;
                cx.notify();
            });
            div()
                .debug_selector(move || id.to_owned())
                .flex()
                .flex_1()
                .min_w(rems_from_px(NARROWEST_CARD))
                .child(
                    Card::new(id, title)
                        .selected(self.chosen == side)
                        .on_click(choose)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(rems_from_px(8.))
                                .min_h(rems_from_px(124.))
                                .p(rems_from_px(16.))
                                .child(Label::new(title).weight(FontWeight::MEDIUM))
                                .child(body),
                        ),
                )
        };
        div()
            .debug_selector(|| match shown.content {
                Content::Versions(_) => "conflict.changes".into(),
                Content::Loading | Content::Nothing(_) => "conflict.waits".into(),
            })
            .flex()
            .flex_wrap()
            .gap(rems_from_px(12.))
            .child(card(Side::Mine))
            .child(card(Side::Theirs))
    }

    /// Whether the person sees both versions, or why there is nothing to see.
    fn has_answer(&self) -> bool {
        let shown = self.shown.as_ref();
        shown.is_some_and(|shown| !matches!(shown.content, Content::Loading))
    }

    fn use_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.chosen {
            Side::Mine => self.keep_mine(cx),
            Side::Theirs => self.keep_theirs(window, cx),
        }
    }

    fn footer(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let press = |act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = cx.weak_entity();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| act(this, window, cx)).ok();
            }
        };
        let problem = self
            .problem
            .clone()
            .map(|problem| Label::new(problem).size(LabelSize::Small).tone(Tone::Error));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(8.))
            .child(div().flex_1().min_w_0().children(problem))
            .child(button(
                "conflict.open",
                tr!("Open Note"),
                false,
                false,
                press(Self::open_note),
            ))
            .child(button(
                "conflict.use",
                tr!("Use This One"),
                true,
                self.is_deciding || !self.has_answer(),
                press(Self::use_chosen),
            ))
    }
}

impl EventEmitter<DismissEvent> for ConflictView {}

impl Focusable for ConflictView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ConflictView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().colors.border;
        let this = cx.weak_entity();
        let page = div()
            .flex_1()
            .min_w_0()
            .p(rems_from_px(28.))
            .flex()
            .flex_col()
            .gap(rems_from_px(18.))
            .children(self.shown.as_ref().map(|shown| {
                let title = tr!("“{note}” changed in two places", note = name(&shown.note));
                DialogHeader::new(title, move |_, cx| {
                    this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
                })
                .detail(tr!("Nothing was lost. Choose the version that stays."))
            }))
            .children(self.shown.as_ref().map(|shown| self.cards(shown, cx)))
            .child(self.footer(cx));
        let list = self.has_list.then(|| {
            div()
                .w(rems_from_px(LIST_WIDTH))
                .flex_none()
                .p(rems_from_px(10.))
                .border_r_1()
                .border_color(border)
                .child(self.list.clone())
        });
        let width = match self.has_list {
            true => WIDTH + LIST_WIDTH,
            false => WIDTH,
        };
        div()
            .track_focus(&self.focus)
            .debug_selector(|| "sync-conflicts".into())
            .w(rems_from_px(width))
            .max_w_full()
            .flex()
            .children(list)
            .child(page)
    }
}
