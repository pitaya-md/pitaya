use std::{
    cmp::Reverse,
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime},
};

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, DismissEvent, Div, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, SharedString, Styled, Subscription, Task, WeakEntity, Window, div, px,
};
use jiff::Zoned;
use language::{Text, tr};
use row_list::{FilterChanged, FilteredList, Row, RowList, RowListEvent};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, Icon, IconName, Label, LabelSize,
    ModalKind, Spinner, ThemeContext, Toast, ToastKind, Tone, rems_from_px, show_alert,
};
use vault::{TrashId, TrashedContent, TrashedItem, VaultPath};
use workspace::Workspace;

use crate::{
    RemoteDeleted, RemoteHistory, RemoteVersions,
    days::{day_name, is_yesterday, local},
    dialog::{ListDialog, Page, message, names, sheet},
    note_preview::NotePreview,
    rail_row::RailRow,
};

const ROW_HEIGHT: Pixels = px(52.);

/// The trash and the server hear of the same deletion at almost the same time.
const SAME_DELETION: Duration = Duration::from_secs(10 * 60);

/// What was deleted in the vault, here or on another device that syncs with it, also when only the
/// server has it. The selected one shows before it comes back or goes for good.
pub struct DeletedNotes {
    workspace: WeakEntity<Workspace>,
    items: Vec<TrashedItem>,
    remote: Remote,
    is_busy: bool,
    filtered: Entity<FilteredList<DeletedRow>>,
    shown: Option<Shown>,
    focus: FocusHandle,
    opening: Task<()>,
    _subscriptions: [Subscription; 3],
}

/// What the server has of the deleted files.
struct Remote {
    source: Option<Arc<dyn RemoteVersions>>,
    items: Vec<RemoteDeleted>,
    is_loading: bool,
    /// Why the list does not have them.
    problem: Option<SharedString>,
    asking: Task<()>,
}

#[derive(Clone)]
enum DeletedItem {
    Here(TrashedItem),
    OnServer(RemoteDeleted),
}

#[derive(Clone, PartialEq)]
enum DeletedKey {
    Here(TrashId),
    OnServer(VaultPath),
}

impl DeletedItem {
    fn key(&self) -> DeletedKey {
        match self {
            Self::Here(item) => DeletedKey::Here(item.id.clone()),
            Self::OnServer(item) => DeletedKey::OnServer(item.path.clone()),
        }
    }

    fn path(&self) -> &VaultPath {
        match self {
            Self::Here(item) => &item.path,
            Self::OnServer(item) => &item.path,
        }
    }

    fn deleted(&self) -> Option<SystemTime> {
        match self {
            Self::Here(item) => Some(item.deleted),
            Self::OnServer(item) => item.deleted,
        }
    }

    /// Where it was, for the row in the list.
    fn detail(&self) -> String {
        let folder = self.folder().map(|folder| folder.to_string());
        let place = match self {
            Self::Here(_) => None,
            Self::OnServer(_) => Some(tr!("On the server").to_string()),
        };
        let known: Vec<_> = folder.into_iter().chain(place).collect();
        known.join(" · ")
    }

    fn folder(&self) -> Option<VaultPath> {
        self.path().parent().filter(|folder| !folder.is_root())
    }

    fn time(&self) -> String {
        let time = self.deleted().map(|time| local(time).strftime("%H:%M"));
        time.map(|time| time.to_string()).unwrap_or_default()
    }

    /// When it was deleted, below its name.
    fn about(&self) -> String {
        let when = match self.deleted() {
            Some(deleted) => {
                let (day, today) = (local(deleted).date(), Zoned::now().date());
                let time = self.time();
                if day == today {
                    tr!("Deleted today, {time}")
                } else if is_yesterday(day, today) {
                    tr!("Deleted yesterday, {time}")
                } else {
                    tr!("Deleted {day}, {time}", day = day_name(day, today))
                }
            }
            None => tr!("Deleted earlier").to_string(),
        };
        match self {
            Self::Here(_) => when,
            Self::OnServer(_) => tr!("{when} · Only on the server"),
        }
    }
}

struct Shown {
    item: DeletedItem,
    content: Content,
}

enum Content {
    Loading,
    Text {
        text: SharedString,
        preview: Entity<NotePreview>,
    },
    Files(Vec<String>),
    /// Why there is nothing to see.
    Nothing(SharedString),
}

type DeletedRow = RailRow<DeletedKey>;

fn name(path: &VaultPath) -> &str {
    match path.is_markdown() {
        true => path.split_extension().0,
        false => path.name(),
    }
}

/// Whether the trash has what the server says is deleted. When it is not clear, both show.
fn has_trashed(trash: &[TrashedItem], remote: &RemoteDeleted) -> bool {
    trash.iter().any(|item| {
        let apart = remote.deleted.map(|deleted| {
            let later = deleted.max(item.deleted);
            later.duration_since(deleted.min(item.deleted))
        });
        remote.path.is_within(&item.path)
            && matches!(apart, Some(Ok(apart)) if apart <= SAME_DELETION)
    })
}

fn ask_to_delete(
    title: String,
    message: Text,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let alert = Alert {
        title: title.into(),
        message: message.into(),
        buttons: vec![
            AlertButton {
                label: tr!("Delete").into(),
                role: ButtonRole::Destructive,
            },
            AlertButton {
                label: tr!("Keep").into(),
                role: ButtonRole::Cancel,
            },
        ],
    };
    show_alert(&alert, window, cx)
}

/// Asks before it deletes what is in the trash, with its earlier versions. Returns what is gone.
fn delete_for_good(
    items: Vec<TrashedItem>,
    workspace: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Task<Vec<TrashId>> {
    let title = match items.as_slice() {
        [] => {
            workspace.show_toast(Toast::new(ToastKind::Info, tr!("Nothing is deleted")), cx);
            return Task::ready(Vec::new());
        }
        [item] if item.files == 1 => tr!("Delete “{name}” for good?", name = name(&item.path)),
        items => {
            let files: usize = items.iter().map(|item| item.files).sum();
            match items {
                [item] => tr!(
                    files,
                    one: "Delete “{name}” with {files} file for good?",
                    other: "Delete “{name}” with {files} files for good?",
                    name = name(&item.path)
                ),
                _ => tr!(
                    files,
                    one: "Delete {files} file for good?",
                    other: "Delete {files} files for good?"
                ),
            }
        }
    };
    let syncs = RemoteHistory::of(workspace.vault(), cx).is_some();
    let message = match syncs {
        true => {
            tr!("The earlier versions on this computer go too. The server can still have a copy.")
        }
        false => tr!("The earlier versions on this computer go too. Nothing comes back."),
    };
    let answer = ask_to_delete(title, message, window, cx);
    let vault = workspace.vault().read(cx).vault().clone();
    cx.spawn(async move |workspace, cx| {
        if answer.await != Some(0) {
            return Vec::new();
        }
        let delete = cx.background_spawn(async move {
            let mut gone = Vec::new();
            for item in items {
                if let Err(error) = vault.delete_trashed(&item.id) {
                    return (gone, Some(error));
                }
                gone.push(item.id);
            }
            (gone, None)
        });
        let (gone, error) = delete.await;
        if let Some(error) = error {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.report(tr!("Not everything was deleted").as_str(), &error, cx);
                })
                .ok();
        }
        gone
    })
}

impl DeletedNotes {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let items = workspace.vault().read(cx).run(vault::Vault::trash, cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let items = items.await;
            workspace
                .update_in(cx, |workspace, window, cx| match items {
                    Ok(items) => {
                        let this = cx.weak_entity();
                        let source = RemoteHistory::of(workspace.vault(), cx);
                        let view = cx.new(|cx| Self::new(items, source, this, window, cx));
                        let list = view.read(cx).list(cx);
                        workspace.open_modal(
                            ModalKind::Dialog,
                            tr!("Deleted notes"),
                            view,
                            window,
                            cx,
                        );
                        window.focus(&list.focus_handle(cx), cx);
                    }
                    Err(error) => {
                        workspace.report(
                            tr!("The deleted notes could not be read").as_str(),
                            &error,
                            cx,
                        );
                    }
                })
                .ok();
        })
        .detach();
    }

    fn new(
        items: Vec<TrashedItem>,
        source: Option<Arc<dyn RemoteVersions>>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = cx.new(|cx| {
            RowList::new(tr!("Deleted notes"), cx)
                .with_row_height(cx.theme().metrics.scaled(ROW_HEIGHT))
                .beside_content()
        });
        let filtered =
            cx.new(|cx| FilteredList::new(tr!("Find a Deleted Note"), list.clone(), window, cx));
        let mut this = Self {
            _subscriptions: [
                cx.subscribe(&filtered, |this, _, _: &FilterChanged, cx| {
                    this.show_rows(cx);
                }),
                cx.observe_in(&list, window, |this, _, window, cx| {
                    this.follow_selection(window, cx);
                }),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| match event {
                    RowListEvent::Removed(_) => this.delete_shown(window, cx),
                    RowListEvent::Left => cx.emit(DismissEvent),
                    _ => {}
                }),
            ],
            workspace,
            items,
            remote: Remote {
                is_loading: source.is_some(),
                source,
                items: Vec::new(),
                problem: None,
                asking: Task::ready(()),
            },
            is_busy: false,
            filtered,
            shown: None,
            focus: cx.focus_handle(),
            opening: Task::ready(()),
        };
        this.show_rows(cx);
        this.ask_remote(cx);
        this
    }

    fn ask_remote(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.remote.source.clone() else {
            return;
        };
        let answer = cx.background_spawn(async move { source.deleted() });
        self.remote.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.remote.is_loading = false;
                match answer {
                    Ok(items) => this.remote.items = items,
                    Err(error) => {
                        log::warn!("the server did not list the deleted files: {error}");
                        this.remote.problem =
                            Some(tr!("The server's deleted files are missing").into());
                    }
                }
                this.show_rows(cx);
            })
            .ok();
        });
    }

    /// The latest first, and last those of an unknown time.
    fn all(&self) -> Vec<DeletedItem> {
        let remote = self.remote.items.iter();
        let remote = remote.filter(|remote| !has_trashed(&self.items, remote));
        let here = self.items.iter().cloned().map(DeletedItem::Here);
        let mut all: Vec<_> = here
            .chain(remote.cloned().map(DeletedItem::OnServer))
            .collect();
        all.sort_by_key(|item| Reverse(item.deleted()));
        all
    }

    fn list(&self, cx: &App) -> Entity<RowList<DeletedRow>> {
        self.filtered.read(cx).list().clone()
    }

    fn show_rows(&self, cx: &mut Context<Self>) {
        let query = self.filtered.read(cx).query(cx);
        let today = Zoned::now().date();
        let mut last_day = None;
        let mut rows = Vec::new();
        let all = self.all();
        for item in &all {
            if !item.path().as_str().to_lowercase().contains(&query) {
                continue;
            }
            let day = item.deleted().map(|deleted| local(deleted).date());
            if last_day.replace(day) != Some(day) {
                let day =
                    day.map_or_else(|| tr!("Earlier").to_string(), |day| day_name(day, today));
                rows.push(DeletedRow::Title(day.into()));
            }
            rows.push(DeletedRow::Item {
                key: item.key(),
                name: name(item.path()).to_owned().into(),
                time: item.time().into(),
                detail: item.detail().into(),
                dot: None,
            });
        }
        let first = rows.iter().find_map(Row::key);
        let empty_text = match all.is_empty() {
            true => tr!("Nothing is deleted"),
            false => tr!("No deleted note has this name"),
        };
        self.list(cx).update(cx, |list, cx| {
            list.set_rows(rows, empty_text, cx);
            if let Some(first) = first.filter(|_| list.selected().is_none()) {
                list.select_key(&first, cx);
            }
        });
        cx.notify();
    }

    fn follow_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.list(cx).read(cx).selected().and_then(Row::key);
        if self.shown.as_ref().map(|shown| shown.item.key()) == selected {
            return;
        }
        cx.notify();
        let mut all = self.all().into_iter();
        let item = all.find(|item| Some(item.key()) == selected);
        let Some(item) = item else {
            self.shown = None;
            return;
        };
        let read = self.read(&item, cx);
        let is_markdown = item.path().is_markdown();
        self.shown = Some(Shown {
            item,
            content: Content::Loading,
        });
        self.opening = cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| {
                let content = match read {
                    Ok(TrashedContent::File(bytes)) => match String::from_utf8(bytes) {
                        Ok(text) => Content::Text {
                            preview: cx.new(|cx| NotePreview::new(&text, is_markdown, window, cx)),
                            text: text.into(),
                        },
                        Err(_) => Content::Nothing(tr!("This file has no preview.").into()),
                    },
                    Ok(TrashedContent::Folder(files)) if files.is_empty() => {
                        Content::Nothing(tr!("This folder is empty.").into())
                    }
                    Ok(TrashedContent::Folder(files)) => Content::Files(files),
                    Err(error) => Content::Nothing(tr!("It could not be read: {error}").into()),
                };
                if let Some(shown) = &mut this.shown {
                    shown.content = content;
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn read(&self, item: &DeletedItem, cx: &App) -> Task<anyhow::Result<TrashedContent>> {
        match item {
            DeletedItem::Here(item) => {
                let Some(workspace) = self.workspace.upgrade() else {
                    return Task::ready(Err(anyhow::anyhow!(tr!("the vault was closed"))));
                };
                let vault = workspace.read(cx).vault().read(cx).vault().clone();
                let id = item.id.clone();
                cx.background_spawn(async move { Ok(vault.read_trashed(&id)?) })
            }
            DeletedItem::OnServer(item) => {
                let (source, path) = (self.remote.source.clone(), item.path.clone());
                cx.background_spawn(async move {
                    let source = source.ok_or_else(|| anyhow::anyhow!(tr!("sync is off")))?;
                    Ok(TrashedContent::File(source.read_deleted(&path)?))
                })
            }
        }
    }

    /// Takes what left the trash out of the list.
    fn remove(&self, gone: Task<Vec<TrashId>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let gone = gone.await;
            if !gone.is_empty() {
                this.update(cx, |this, cx| {
                    this.items.retain(|item| !gone.contains(&item.id));
                    this.show_rows(cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn restore_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let id = match &shown.item {
            DeletedItem::Here(item) => item.id.clone(),
            DeletedItem::OnServer(item) => {
                return self.restore_from_server(item.path.clone(), window, cx);
            }
        };
        let restored = self.workspace.update(cx, |workspace, cx| {
            workspace.restore(id.clone(), window, cx)
        });
        let restored = restored.unwrap_or_else(|_| Task::ready(false));
        let gone = async move { Vec::from_iter(restored.await.then_some(id)) };
        self.remove(cx.foreground_executor().spawn(gone), cx);
    }

    /// Writes the file into the vault, from where it goes to the server like any new one.
    fn restore_from_server(
        &mut self,
        path: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(source), Some(workspace)) =
            (self.remote.source.clone(), self.workspace.upgrade())
        else {
            return;
        };
        if self.is_busy {
            return;
        }
        self.is_busy = true;
        cx.notify();
        let vault = workspace.read(cx).vault().read(cx).vault().clone();
        let place = path.clone();
        let restored = cx.background_spawn(async move {
            let content = source.read_deleted(&place)?;
            Ok::<_, anyhow::Error>(vault.create(&place, content)?.path)
        });
        cx.spawn_in(window, async move |this, cx| {
            let restored = restored.await;
            this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match restored {
                    Ok(note) => {
                        this.remote.items.retain(|item| item.path != path);
                        this.show_rows(cx);
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_path(note, None, window, cx);
                        });
                    }
                    Err(error) => workspace.update(cx, |workspace, cx| {
                        workspace.report(tr!("The file was not restored").as_str(), &error, cx);
                    }),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn delete_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.shown.as_ref().map(|shown| shown.item.clone()) {
            Some(DeletedItem::Here(item)) => self.delete(vec![item], window, cx),
            Some(DeletedItem::OnServer(item)) => self.erase_on_server(item.path, window, cx),
            None => {}
        }
    }

    /// Removes the versions that only the server still has, when the user agrees.
    fn erase_on_server(&mut self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.remote.source.clone().filter(|_| !self.is_busy) else {
            return;
        };
        let title = tr!("Delete “{path}” permanently?", path = name(&path));
        let message = tr!(
            "The server removes all its versions, for everyone who shares this vault. Nothing \
             brings them back."
        );
        let answer = ask_to_delete(title, message, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Some(0) {
                return;
            }
            let place = path.clone();
            let Ok(erased) = this.update(cx, |this, cx| {
                this.is_busy = true;
                cx.notify();
                cx.background_spawn(async move { source.erase(&place) })
            }) else {
                return;
            };
            let erased = erased.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match erased {
                    Ok(()) => {
                        this.remote.items.retain(|item| item.path != path);
                        this.show_rows(cx);
                    }
                    Err(error) => {
                        let report = this.workspace.update(cx, |workspace, cx| {
                            workspace.report(tr!("The file was not deleted").as_str(), &error, cx);
                        });
                        if let Err(error) = report {
                            log::warn!("the vault was closed meanwhile: {error}");
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Deletes everything in the trash of the vault when the user agrees.
    pub fn empty(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let items = workspace.vault().read(cx).run(vault::Vault::trash, cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let items = items.await;
            let gone = workspace.update_in(cx, |workspace, window, cx| match items {
                Ok(items) => delete_for_good(items, workspace, window, cx),
                Err(error) => {
                    workspace.report(
                        tr!("The deleted notes could not be read").as_str(),
                        &error,
                        cx,
                    );
                    Task::ready(Vec::new())
                }
            });
            if let Ok(gone) = gone {
                gone.await;
            }
        })
        .detach();
    }

    fn empty_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.items.clone();
        self.delete(items, window, cx);
    }

    fn delete(&self, items: Vec<TrashedItem>, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.workspace.update(cx, |workspace, cx| {
            delete_for_good(items, workspace, window, cx)
        });
        self.remove(gone.unwrap_or_else(|_| Task::ready(Vec::new())), cx);
    }

    fn about_server(&self) -> Option<AnyElement> {
        if self.remote.is_loading {
            let label = tr!("Asking the server for deleted files");
            return Some(Spinner::new("asking", label).into_any_element());
        }
        let problem = Label::new(self.remote.problem.clone()?);
        let problem = problem.size(LabelSize::Small).tone(Tone::Muted);
        Some(problem.into_any_element())
    }

    fn content(shown: &Shown, cx: &App) -> AnyElement {
        match &shown.content {
            Content::Loading => div().into_any_element(),
            Content::Text { preview, .. } => sheet(cx)
                .debug_selector(|| "deleted.text".into())
                .size_full()
                .child(preview.clone())
                .into_any_element(),
            Content::Files(files) => names(files, cx),
            Content::Nothing(reason) => message(reason.clone(), cx),
        }
    }

    fn page(&self, shown: &Shown, cx: &Context<Self>) -> Page {
        Page {
            title: name(shown.item.path()).to_owned().into(),
            about: shown.item.about().into(),
            choice: None,
            content: Self::content(shown, cx),
            footer: self.footer(shown, cx),
        }
    }

    fn footer(&self, shown: &Shown, cx: &Context<Self>) -> Div {
        let folder = shown.item.folder().map_or_else(
            || tr!("the top of the vault").to_string(),
            |folder| folder.to_string(),
        );
        let place = div()
            .flex_1()
            .min_w(rems_from_px(140.))
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .child(Icon::new(IconName::Folder).color(cx.theme().colors.text_secondary))
            .child(
                Label::new(tr!("Returns to"))
                    .size(LabelSize::Small)
                    .tone(Tone::Secondary),
            )
            .child(
                div().min_w_0().child(
                    Label::new(folder)
                        .size(LabelSize::Small)
                        .weight(FontWeight::SEMIBOLD),
                ),
            );
        let copy = match &shown.content {
            Content::Text { text, .. } => {
                let text = text.to_string();
                let copy = Button::new("copy", tr!("Copy Text"))
                    .icon(IconName::Copy)
                    .variant(ButtonVariant::Ghost)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    });
                Some(copy)
            }
            _ => None,
        };
        let label = match shown.item {
            DeletedItem::Here(_) => tr!("Delete…"),
            DeletedItem::OnServer(_) => tr!("Delete Permanently…"),
        };
        let delete = Button::new("delete", label)
            .icon(IconName::Trash)
            .variant(ButtonVariant::Ghost)
            .disabled(self.is_busy)
            .on_click(cx.listener(|this, _, window, cx| this.delete_shown(window, cx)));
        let restore = Button::new("restore", tr!("Restore"))
            .icon(IconName::History)
            .disabled(self.is_busy)
            .on_click(cx.listener(|this, _, window, cx| this.restore_shown(window, cx)));
        div()
            .child(place)
            .child(
                div()
                    .debug_selector(|| "deleted.delete".into())
                    .child(delete),
            )
            .children(copy)
            .child(
                div()
                    .debug_selector(|| "deleted.restore".into())
                    .child(restore),
            )
    }
}

impl EventEmitter<DismissEvent> for DeletedNotes {}

impl Focusable for DeletedNotes {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DeletedNotes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = (!self.items.is_empty()).then(|| {
            let button = Button::new("empty", tr!("Empty Deleted Notes…"))
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|this, _, window, cx| this.empty_shown(window, cx)));
            div()
                .flex()
                .debug_selector(|| "deleted.empty".into())
                .child(button)
        });
        let rail = div()
            .p(rems_from_px(12.))
            .child(div().flex_1().min_h_0().child(self.filtered.clone()))
            .children(self.about_server())
            .children(empty);
        let this = cx.weak_entity();
        let dialog = ListDialog {
            title: tr!("Deleted Notes"),
            detail: None,
            rail,
            page: self.shown.as_ref().map(|shown| self.page(shown, cx)),
            on_close: Rc::new(move |_, cx| {
                this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
            }),
        };
        dialog
            .view(window, cx)
            .track_focus(&self.focus)
            .debug_selector(|| "deleted-notes".into())
    }
}
