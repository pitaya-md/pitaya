use std::{any::TypeId, ops::Range, path::Path, rc::Rc, sync::Arc};

use futures::FutureExt;
use gpui::{
    AnyView, App, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable, Render,
    SharedString, Subscription, Task, WeakEntity, Window,
};
use language::{Language, Name};
use serde_json::Value;
use ui::IconName;
use vault::VaultPath;

use crate::{
    document::Flushed,
    note_view::NoteView,
    open_vault::OpenVault,
    registry::{Registered, Registry},
    workspace_view::Workspace,
};

/// What a tab shows: a note, or a view such as a graph or a database. An [`ItemKind`] makes it.
pub trait Item: Render + Focusable + EventEmitter<ItemEvent> {
    fn title(&self, cx: &App) -> SharedString;

    /// What makes the same place show again, after a restart or in another pane. The item finds it
    /// in [`Location::state`] when it opens.
    fn state(&self, _: &App) -> Value {
        Value::Null
    }

    /// A note that shows beside the content of the item, such as that of a row in a database.
    fn note_beside(&self, _: &App) -> Option<Entity<NoteView>> {
        None
    }

    /// The file that commands are about while the item has the focus, when that is not the one of the
    /// tab.
    fn chosen_file(&self, _: &App) -> Option<VaultPath> {
        None
    }

    /// Selects a range of the text and scrolls to it.
    fn show_range(&mut self, _: Range<usize>, _: &mut Context<Self>) {}

    /// Goes to what a link names after its `#`, such as `page=3` in `[[file.pdf#page=3]]`. Links
    /// into a note come as a [range](Self::show_range).
    fn show_subpath(&mut self, _: &str, _: &mut Context<Self>) {}

    /// Puts the cursor in the title, with all of it selected, so that a new file gets its name.
    fn show_title(&mut self, _: &mut Context<Self>) {}

    /// Whether something keeps the item from being saved, which its tab marks.
    fn has_problem(&self, _: &App) -> bool {
        false
    }

    /// Whether closing the item now would lose something.
    fn is_unsaved(&self, _: &App) -> bool {
        false
    }

    /// The entity that holds what the item edits. A tab closes without a question while another one
    /// edits the same.
    fn source(&self, _: &App) -> Option<EntityId> {
        None
    }

    /// Saves everything. The item may be gone before the task ends, for example when its plugin is
    /// turned off. When the app is ended from outside, nothing waits for the task.
    fn flush(&mut self, _: &mut Context<Self>) -> Task<Flushed> {
        Task::ready(Flushed::Saved)
    }

    /// The user closes the item although [`flush`](Self::flush) could not save it.
    fn abandon(&mut self, _: &mut Context<Self>) {}

    /// The user came back to the tab of the item.
    fn activated(&mut self, _: &mut Context<Self>) {}
}

/// What to show in an item once it is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// A part of the text.
    Range(Range<usize>),
    /// What a link names after its `#`.
    Subpath(String),
    /// The title, for a new name.
    Title,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemEvent {
    /// The title, or whether there is a problem.
    Changed,
    /// The [`state`](Item::state).
    Moved,
}

/// What a tab shows and where in it, also while the tab is not loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    /// The id of the [`ItemKind`].
    pub kind: Arc<str>,
    /// The file or folder that the item is about. It follows the file when that moves.
    pub path: Option<VaultPath>,
    /// The file that the item is about when that is in no vault.
    pub outside: Option<Arc<Path>>,
    pub state: Value,
}

impl Location {
    pub fn new(kind: impl Into<Arc<str>>, path: Option<VaultPath>, state: Value) -> Self {
        Self {
            kind: kind.into(),
            path,
            outside: None,
            state,
        }
    }

    /// Whether both are about the same file, perhaps in items of other kinds.
    pub(crate) fn is_about_same(&self, other: &Self) -> bool {
        self.path == other.path && self.outside == other.outside
    }

    /// The folder of the file, except the one of the vault itself.
    pub(crate) fn folder_name(&self) -> Option<String> {
        if let Some(outside) = &self.outside {
            return Some(
                outside
                    .parent()?
                    .file_name()?
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        let folder = self.path.as_ref()?.parent()?;
        (!folder.is_root()).then(|| folder.name().to_owned())
    }

    /// Whether both are the same item, perhaps at other places in it.
    pub fn is_same_item(&self, other: &Self) -> bool {
        self.kind == other.kind && self.is_about_same(other)
    }
}

/// The tab that shows in the pane with the focus.
pub struct ActiveItem {
    pub location: Location,
    /// `None` until it is loaded.
    pub item: Option<Box<dyn ItemHandle>>,
}

/// What an item is made of. The workspace cannot be read before the item is there.
pub struct OpenItem {
    pub location: Location,
    pub vault: Entity<OpenVault>,
    pub workspace: WeakEntity<Workspace>,
}

pub(crate) type OpenedItem = Task<anyhow::Result<Box<dyn ItemHandle>>>;
type Claims = dyn Fn(&VaultPath, &Entity<OpenVault>, &App) -> bool;
type Open = dyn Fn(OpenItem, &mut Window, &mut App) -> OpenedItem;
pub type OnItemEvent = dyn FnMut(ItemEvent, &mut App);

/// A kind of tab. While its id is not in the [`ItemKinds`], tabs of the kind say so and keep their
/// state.
pub struct ItemKind {
    id: Arc<str>,
    title: Name,
    icon: Option<IconName>,
    is_of_folder: bool,
    is_temporary: bool,
    opens: Box<dyn Fn(&VaultPath) -> bool>,
    claims: Box<Claims>,
    open: Box<Open>,
}

/// Every kind of tab that the app has.
pub type ItemKinds = Registry<ItemKind>;

impl Registered for ItemKind {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl ItemKind {
    /// `title` names a tab until its item is loaded. `open` runs when the tab shows for the first
    /// time. An item that is there at once comes as [`Task::ready`], and shows in the same update.
    pub fn new<I: Item>(
        id: impl Into<Arc<str>>,
        title: impl Into<Name>,
        open: impl Fn(OpenItem, &mut Window, &mut App) -> Task<anyhow::Result<Entity<I>>> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            is_of_folder: false,
            is_temporary: false,
            opens: Box::new(|_| false),
            claims: Box::new(|_, _, _| false),
            open: Box::new(move |request, window, cx| {
                let mut item = open(request, window, cx);
                if let Some(item) = (&mut item).now_or_never() {
                    return Task::ready(item.map(|item| Box::new(item) as Box<dyn ItemHandle>));
                }
                cx.spawn(async move |_| Ok(Box::new(item.await?) as Box<dyn ItemHandle>))
            }),
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Says that a tab is about the whole folder of its file, as a database is. The file tree then
    /// marks the folder.
    pub fn of_folder(mut self) -> Self {
        self.is_of_folder = true;
        self
    }

    /// Says that a tab is only for now. The next window of the vault does not show it again.
    pub fn temporary(mut self) -> Self {
        self.is_temporary = true;
        self
    }

    /// Which files and folders open in tabs of this kind. The kind that came last is asked first.
    pub fn opens(mut self, opens: impl Fn(&VaultPath) -> bool + 'static) -> Self {
        self.opens = Box::new(opens);
        self
    }

    /// Which files and folders are this kind because of what is in them, such as a note that is a
    /// database. They open here and not in the kind that [`opens`](Self::opens) them. Runs for each
    /// file that the user opens, so it must not read from the disk.
    pub fn claims(
        mut self,
        claims: impl Fn(&VaultPath, &Entity<OpenVault>, &App) -> bool + 'static,
    ) -> Self {
        self.claims = Box::new(claims);
        self
    }

    pub(crate) fn title(&self) -> SharedString {
        self.title.text()
    }

    /// Whether a title that was kept is the name of the kind, maybe in another language.
    pub(crate) fn was_called(&self, title: &str) -> bool {
        let mut languages = Language::ALL.into_iter();
        languages.any(|language| self.title.in_language(language) == title)
    }

    pub(crate) fn is_of_folder(&self) -> bool {
        self.is_of_folder
    }

    pub(crate) fn is_temporary(&self) -> bool {
        self.is_temporary
    }

    pub(crate) fn tab_icon(&self) -> Option<IconName> {
        self.icon
    }

    pub(crate) fn open(&self, request: OpenItem, window: &mut Window, cx: &mut App) -> OpenedItem {
        (self.open)(request, window, cx)
    }
}

impl ItemKinds {
    /// The kind of tab that shows a file, or `None` when the app has none for it.
    pub fn for_path<'a>(
        path: &VaultPath,
        vault: &Entity<OpenVault>,
        cx: &'a App,
    ) -> Option<&'a Rc<ItemKind>> {
        Self::claiming(path, vault, cx).or_else(|| Self::for_text(path, cx))
    }

    /// The kind that [claims](ItemKind::claims) a file. Of two, the one that came first.
    pub fn claiming<'a>(
        path: &VaultPath,
        vault: &Entity<OpenVault>,
        cx: &'a App,
    ) -> Option<&'a Rc<ItemKind>> {
        let kinds = Self::all(cx).iter();
        let mut claiming = kinds.filter(|kind| (kind.claims)(path, vault, cx));
        let first = claiming.next()?;
        for other in claiming {
            log::error!(
                "{path} opens as {:?}, but {:?} claims it too",
                first.id,
                other.id
            );
        }
        Some(first)
    }

    /// The kind that shows what is written in a file, also when another one claims it.
    pub(crate) fn for_text<'a>(path: &VaultPath, cx: &'a App) -> Option<&'a Rc<ItemKind>> {
        Self::all(cx).iter().rev().find(|kind| (kind.opens)(path))
    }
}

/// An [`Item`] of any kind.
pub trait ItemHandle: 'static {
    fn boxed_clone(&self) -> Box<dyn ItemHandle>;
    fn view(&self) -> AnyView;
    fn focus_handle(&self, cx: &App) -> FocusHandle;
    fn title(&self, cx: &App) -> SharedString;
    fn state(&self, cx: &App) -> Value;
    fn note_beside(&self, cx: &App) -> Option<Entity<NoteView>>;
    fn chosen_file(&self, cx: &App) -> Option<VaultPath>;
    fn show(&self, reveal: &Reveal, cx: &mut App);
    fn has_problem(&self, cx: &App) -> bool;
    fn is_unsaved(&self, cx: &App) -> bool;
    fn source(&self, cx: &App) -> Option<EntityId>;
    fn flush(&self, cx: &mut App) -> Task<Flushed>;
    fn abandon(&self, cx: &mut App);
    fn activated(&self, cx: &mut App);
    fn subscribe(&self, cx: &mut App, on_event: Box<OnItemEvent>) -> Subscription;
}

impl<I: Item> ItemHandle for Entity<I> {
    fn boxed_clone(&self) -> Box<dyn ItemHandle> {
        Box::new(self.clone())
    }

    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.read(cx).focus_handle(cx)
    }

    fn title(&self, cx: &App) -> SharedString {
        self.read(cx).title(cx)
    }

    fn state(&self, cx: &App) -> Value {
        self.read(cx).state(cx)
    }

    fn note_beside(&self, cx: &App) -> Option<Entity<NoteView>> {
        self.read(cx).note_beside(cx)
    }

    fn chosen_file(&self, cx: &App) -> Option<VaultPath> {
        self.read(cx).chosen_file(cx)
    }

    fn show(&self, reveal: &Reveal, cx: &mut App) {
        self.update(cx, |item, cx| match reveal {
            Reveal::Range(range) => item.show_range(range.clone(), cx),
            Reveal::Subpath(subpath) => item.show_subpath(subpath, cx),
            Reveal::Title => item.show_title(cx),
        });
    }

    fn has_problem(&self, cx: &App) -> bool {
        self.read(cx).has_problem(cx)
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.read(cx).is_unsaved(cx)
    }

    fn source(&self, cx: &App) -> Option<EntityId> {
        self.read(cx).source(cx)
    }

    fn flush(&self, cx: &mut App) -> Task<Flushed> {
        self.update(cx, |item, cx| item.flush(cx))
    }

    fn abandon(&self, cx: &mut App) {
        self.update(cx, |item, cx| item.abandon(cx));
    }

    fn activated(&self, cx: &mut App) {
        self.update(cx, |item, cx| item.activated(cx));
    }

    fn subscribe(&self, cx: &mut App, mut on_event: Box<OnItemEvent>) -> Subscription {
        cx.subscribe(self, move |_, event, cx| on_event(*event, cx))
    }
}

impl dyn ItemHandle {
    /// The item, when it is of this type.
    pub fn downcast<I: Item>(&self) -> Option<Entity<I>> {
        let view = self.view();
        (view.entity_type() == TypeId::of::<I>())
            .then(|| view.downcast().ok())
            .flatten()
    }
}
