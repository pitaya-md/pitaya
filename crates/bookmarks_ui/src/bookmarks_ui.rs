//! The bookmarked notes in the left sidebar, in the order that the user gives them.

mod relink;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Pixels, Render, SharedString, Styled, Subscription, WeakEntity,
    Window,
};
use language::{Text, tr};
use live_index::{LiveIndex, title};
use notes_index::{Bookmarks, BookmarksError};
use row_list::{Row, RowList, RowListEvent, RowPlace};
use ui::{
    Alert, AlertButton, ButtonRole, ContextMenu, Icon, IconName, ListRow, ListRowKind, ModalKind,
    ThemeContext, Toast, ToastKind, show_alert,
};
use vault::{Vault, VaultPath};
use workspace::{
    ActiveItem, Command, Commands, IdTaken, MenuName, NoteSpot, OpenPanel, OpenVault,
    OpenVaultEvent, Panel, PanelEvent, PanelKind, PanelKinds, PanelTarget, Picker, Side, Workspace,
    actions::{CopyPath, RevealInFinder},
};

use relink::NoteChoice;

language::translations!();

/// Adds the panel and its commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    PanelKinds::add(BookmarksPanel::kind(), cx)?;
    let toggle = Command::in_workspace("bookmarks.toggle", tr!("Pin or Unpin Note"), toggle)
        .keys("cmd-shift-b")
        .menu(MenuName::File, 4)
        .page_menu(1)
        .more_menu(4)
        .icon(IconName::Bookmark)
        .also_called(&["bookmark", "favorite"])
        .for_file(|file, vault, cx| {
            let note = vault.read(cx).folder_pages().file_of(file).clone();
            let index = LiveIndex::of(vault, cx);
            let is_pinned = index.read(cx).bookmarks().contains(&note);
            let label = match (is_pinned, note == *file) {
                (true, true) => tr!("Unpin Note"),
                (false, true) => tr!("Pin Note"),
                (true, false) => tr!("Unpin"),
                (false, false) => tr!("Pin"),
            };
            let icon = match is_pinned {
                true => IconName::BookmarkFilled,
                false => IconName::Bookmark,
            };
            (label.into(), icon)
        });
    Commands::register(tr!("Bookmarks"), [toggle], cx)
}

/// Adds or removes the bookmark of the note that commands are about, or of the open note when a
/// panel has the focus and nothing in it is selected.
pub fn toggle(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let target = workspace.target_file(window, cx);
    let target = target.or_else(|| workspace.pane().read(cx).active_path().cloned());
    let Some(note) = target.filter(VaultPath::is_markdown) else {
        return;
    };
    toggle_note(note, workspace, cx);
}

fn toggle_note(note: VaultPath, workspace: &Workspace, cx: &mut Context<Workspace>) {
    let index = LiveIndex::of(workspace.vault(), cx);
    let is_bookmarked = !index.read(cx).bookmarks().contains(&note);
    let name = title(&note).to_owned();
    let done = match is_bookmarked {
        true => tr!("“{name}” is pinned"),
        false => tr!("“{name}” is not pinned any more"),
    };
    let handle = cx.weak_entity();
    change(
        &index,
        move |vault| Bookmarks::set(vault, &note, is_bookmarked),
        Some(done),
        handle,
        cx,
    );
}

fn change(
    index: &Entity<LiveIndex>,
    change: impl FnOnce(&Vault) -> Result<Bookmarks, BookmarksError> + Send + 'static,
    done: Option<String>,
    workspace: WeakEntity<Workspace>,
    cx: &mut App,
) {
    let changed = index.update(cx, |index, cx| {
        index.change_bookmarks(move |vault| change(vault).map(drop), cx)
    });
    cx.spawn(async move |cx| {
        let changed = changed.await;
        workspace
            .update(cx, |workspace, cx| match (changed, done) {
                (Ok(()), Some(done)) => {
                    workspace.show_toast(Toast::new(ToastKind::Success, done), cx);
                }
                (Ok(()), None) => {}
                (Err(error), _) => {
                    workspace.report(tr!("The pinned notes were not changed"), &error, cx);
                }
            })
            .ok();
    })
    .detach();
}

pub struct BookmarksPanel {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    index: Entity<LiveIndex>,
    active: Option<VaultPath>,
    list: Entity<RowList<BookmarkRow>>,
    _subscriptions: [Subscription; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct BookmarkRow {
    pub note: VaultPath,
    pub is_active: bool,
    /// The note was moved or deleted while the app did not look.
    pub is_missing: bool,
}

impl Row for BookmarkRow {
    type Key = VaultPath;

    fn key(&self) -> Option<VaultPath> {
        Some(self.note.clone())
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        let row = place.list_row(title(&self.note).to_owned());
        let row = row.kind(ListRowKind::Navigation);
        let row = match self.is_missing {
            true => row.end(Icon::new(IconName::CircleWarning).color(cx.theme().colors.text_muted)),
            false => row,
        };
        let row = row.selected(self.is_active || place.is_selected);
        NoteSpot::row(self.note.clone(), 0, row).into_any_element()
    }

    fn label(&self) -> SharedString {
        title(&self.note).to_owned().into()
    }
}

impl BookmarksPanel {
    pub const ID: &'static str = "bookmarks";

    fn kind() -> PanelKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            cx.new(|cx| Self::new(request, window, cx))
        };
        PanelKind::new(
            Self::ID,
            tr!("Pinned"),
            IconName::Bookmark,
            Side::Left,
            open,
        )
        .section()
    }

    fn new(request: OpenPanel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenPanel {
            vault, workspace, ..
        } = request;
        let index = LiveIndex::of(&vault, cx);
        let list = cx.new(|cx| RowList::new(tr!("Pinned"), cx));
        let mut panel = Self {
            _subscriptions: [
                cx.observe(&index, |this, _, cx| this.show_rows(cx)),
                cx.subscribe(&vault, |this, _, event, cx| {
                    if matches!(event, OpenVaultEvent::FilesChanged) {
                        this.show_rows(cx);
                    }
                }),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    this.handle(event, window, cx);
                }),
            ],
            vault,
            workspace,
            index,
            active: None,
            list,
        };
        panel.show_rows(cx);
        panel
    }

    pub fn rows(&self, cx: &App) -> Vec<BookmarkRow> {
        self.list.read(cx).rows().to_vec()
    }

    fn show_rows(&mut self, cx: &mut Context<Self>) {
        let bookmarks = self.index.read(cx).bookmarks().clone();
        let files = self.vault.read(cx).files();
        let notes = bookmarks.items().iter().map(|bookmark| &bookmark.path);
        let rows = notes.map(|note| BookmarkRow {
            note: note.clone(),
            is_active: self.active.as_ref() == Some(note),
            is_missing: !files.contains(note),
        });
        let rows: Vec<_> = rows.collect();
        self.list.update(cx, |list, cx| {
            list.set_ordered(rows.len() > 1, cx);
            list.set_rows(rows, tr!("No pinned notes"), cx);
        });
        cx.notify();
    }

    fn change(
        &self,
        apply: impl FnOnce(&Vault) -> Result<Bookmarks, BookmarksError> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        change(&self.index, apply, None, self.workspace.clone(), cx);
    }

    fn handle(
        &mut self,
        event: &RowListEvent<BookmarkRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RowListEvent::Opened(row) if row.is_missing => self.ask(&row.note, window, cx),
            RowListEvent::Opened(row) => {
                let in_new_tab = window.modifiers().secondary(cx);
                self.workspace
                    .update(cx, |workspace, cx| {
                        workspace.open_from_sidebar(row.note.clone(), in_new_tab, window, cx);
                    })
                    .ok();
            }
            RowListEvent::Removed(row) => {
                let note = row.note.clone();
                self.change(move |vault| Bookmarks::set(vault, &note, false), cx);
            }
            RowListEvent::Reordered(row, place) => {
                let (note, place) = (row.note.clone(), *place);
                self.change(move |vault| Bookmarks::reorder(vault, &note, place), cx);
            }
            RowListEvent::Left => {
                self.workspace
                    .update(cx, |workspace, cx| workspace.focus_active(window, cx))
                    .ok();
            }
            _ => {}
        }
    }

    fn ask(&self, note: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let button = |label: Text, role| AlertButton {
            label: label.into(),
            role,
        };
        let alert = Alert {
            title: tr!("“{note}” is not there anymore", note = title(note)).into(),
            message: tr!("It was moved or deleted while Pitaya did not look.").into(),
            buttons: vec![
                button(tr!("Find Note…"), ButtonRole::Default),
                button(tr!("Unpin Note"), ButtonRole::Normal),
                button(tr!("Cancel"), ButtonRole::Cancel),
            ],
        };
        let answer = show_alert(&alert, window, cx);
        let note = note.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Some(0) => this.find(note, window, cx),
                Some(1) => {
                    this.change(move |vault| Bookmarks::set(vault, &note, false), cx);
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn find(&self, note: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let name = title(&note).to_owned();
        let choice = NoteChoice::new(note, self.index.clone(), self.workspace.clone());
        let picker = cx.new(|cx| Picker::new(choice, window, cx));
        picker.update(cx, |picker, cx| picker.set_query(&name, cx));
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.open_modal(ModalKind::Command, tr!("Find note"), picker, window, cx);
            })
            .ok();
    }
}

impl EventEmitter<PanelEvent> for BookmarksPanel {}

impl Focusable for BookmarksPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Panel for BookmarksPanel {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active = active.and_then(|active| active.location.path.clone());
        self.show_rows(cx);
    }

    fn section_height(&self, cx: &App) -> Option<Pixels> {
        Some(ListRow::height(false, cx) * self.list.read(cx).rows().len())
    }

    fn target(&self, cx: &App) -> PanelTarget {
        let list = self.list.read(cx);
        PanelTarget::Selection(list.selected().map(|row| row.note.clone()))
    }
}

impl Render for BookmarksPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let menu = ContextMenu::new("bookmark-menu", |menu, _, cx| {
            let toggle = Commands::get("bookmarks.toggle", cx).map(|command| {
                ui::MenuItem::action(tr!("Unpin Note"), command.action().boxed_clone())
            });
            let menu = menu
                .item(Commands::menu_item(&RevealInFinder, cx))
                .item(Commands::menu_item(&CopyPath, cx))
                .separator();
            match toggle {
                Some(toggle) => menu.item(toggle),
                None => menu,
            }
        });
        menu.size_full().child(self.list.clone())
    }
}
