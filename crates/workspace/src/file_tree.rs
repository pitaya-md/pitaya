use std::sync::Arc;

use editor::actions::{Cut, Paste, Undo};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, SharedString, Styled, Subscription, Task,
    WeakEntity, Window, div,
};
use language::tr;
use rustc_hash::FxHashSet;
use serde::Deserialize;
use serde_json::Value;
use settings::Exclusions;
use ui::{
    Cancel, ContextMenu, IconName, LateItems, TextField, TextFieldEvent, Tree, TreeEvent, TreeIcon,
    TreeNode,
};
use vault::{Entry, VaultPath};

use crate::{
    actions::FILE_TREE,
    commands::{Commands, MenuAbout},
    file_menu,
    item::{ActiveItem, ItemKinds, Location},
    note_hover::{HoveredNote, NoteSpot},
    note_view::title,
    open_vault::{FolderPages, NoteIcons, OpenVault, OpenVaultEvent, moved_path},
    panel::{OpenPanel, Panel, PanelEvent, PanelKind, PanelTarget, Side},
    workspace_view::{FileMove, Workspace},
};

/// The editor and the menu bar have the same actions.
pub(crate) fn bind_keys(cx: &mut App) {
    const ROWS: Option<&str> = Some("FileTree > Tree");
    let (cut, paste, undo) = match cx.platform_info().is_mac() {
        true => ("cmd-x", "cmd-v", "cmd-z"),
        false => ("ctrl-x", "ctrl-v", "ctrl-z"),
    };
    cx.bind_keys([
        KeyBinding::new(cut, Cut, ROWS),
        KeyBinding::new(paste, Paste, ROWS),
        KeyBinding::new(undo, Undo, ROWS),
    ]);
}

/// The files of the vault.
pub struct FileTree {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    tree: Entity<Tree>,
    expanded: Arc<FxHashSet<VaultPath>>,
    active: Option<VaultPath>,
    nodes: Arc<[TreeNode]>,
    rename: Option<Renaming>,
    /// What the next paste moves.
    cut: Vec<VaultPath>,
    /// What to rename as soon as its row is there.
    to_rename: Option<VaultPath>,
    rebuild: Option<Task<()>>,
    /// What plugins add to the context menu that opens next.
    menu_items: LateItems,
    _subscriptions: [Subscription; 2],
}

/// The field in the place of a row's label.
struct Renaming {
    path: VaultPath,
    field: Entity<TextField>,
    _events: Subscription,
}

impl EventEmitter<PanelEvent> for FileTree {}

impl FileTree {
    pub const ID: &'static str = "files";

    /// Its state is the list of the folders that are open.
    pub(crate) fn kind() -> PanelKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            cx.new(|cx| Self::new(request, window, cx))
        };
        PanelKind::new(Self::ID, tr!("Notes"), IconName::Folder, Side::Left, open).section()
    }

    fn new(request: OpenPanel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenPanel {
            state,
            vault,
            workspace,
        } = request;
        let expanded: Vec<VaultPath> = Vec::deserialize(state).unwrap_or_default();
        let tree = cx.new(|cx| Tree::new(tr!("Files"), cx).movable());
        let subscriptions = [
            cx.subscribe_in(&tree, window, Self::handle_tree_event),
            cx.subscribe_in(&vault, window, |this, _, event, window, cx| match event {
                OpenVaultEvent::Moved { from, to } => this.follow_move(from, to, cx),
                OpenVaultEvent::Trashed(path) => {
                    this.forget_cut(path, cx);
                    this.tree.update(cx, |tree, cx| {
                        let is_trashed =
                            |id: &str| VaultPath::parse(id).is_ok_and(|id| id.is_within(path));
                        tree.step_off(is_trashed, cx);
                    });
                }
                OpenVaultEvent::FilesChanged
                | OpenVaultEvent::ExclusionsChanged
                | OpenVaultEvent::NoteIconsChanged
                | OpenVaultEvent::FolderPagesChanged => this.rebuild(window, cx),
                _ => {}
            }),
        ];
        let mut this = Self {
            vault,
            workspace,
            tree,
            expanded: Arc::new(expanded.into_iter().collect()),
            active: None,
            nodes: Arc::default(),
            rename: None,
            cut: Vec::new(),
            to_rename: None,
            rebuild: None,
            menu_items: LateItems::default(),
            _subscriptions: subscriptions,
        };
        this.rebuild(window, cx);
        this
    }

    /// The file or folder that the user selected.
    pub fn selected(&self, cx: &App) -> Option<VaultPath> {
        VaultPath::parse(&self.tree.read(cx).cursor()?.id).ok()
    }

    /// Everything that the user selected together, or the file or folder at the cursor.
    pub(crate) fn selection(&self, cx: &App) -> Vec<VaultPath> {
        let nodes = self.tree.read(cx).selection().into_iter();
        nodes
            .filter_map(|node| VaultPath::parse(&node.id).ok())
            .collect()
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        self.cut = self.selection(cx);
        self.tree.update(cx, |tree, cx| tree.clear_marks(cx));
        self.show_cut(cx);
    }

    fn show_cut(&self, cx: &mut Context<Self>) {
        let ids: Vec<_> = self.cut.iter().map(row_id).collect();
        self.tree.update(cx, |tree, cx| tree.dim(ids, cx));
    }

    fn forget_cut(&mut self, gone: &VaultPath, cx: &mut Context<Self>) {
        self.cut.retain(|path| !path.is_within(gone));
        self.show_cut(cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.cut.is_empty() {
            cx.propagate();
        } else {
            self.cut.clear();
            self.show_cut(cx);
        }
    }

    /// Moves what was cut into the folder at the cursor, or the one around the file there.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.cut.is_empty() {
            cx.propagate();
            return;
        }
        let selected = self.selected(cx);
        let folder = selected.map_or_else(VaultPath::root, |path| {
            match MenuAbout::of(&path, &self.vault, cx) {
                MenuAbout::Folder => path,
                _ => path.parent().unwrap_or_else(VaultPath::root),
            }
        });
        self.expand(Some(folder.clone()), window, cx);
        self.move_into(&folder, self.cut.clone(), window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let undone = self
            .workspace
            .update(cx, |workspace, cx| workspace.undo_file_change(window, cx));
        if !undone.unwrap_or(false) {
            cx.propagate();
        }
    }

    fn move_into(
        &self,
        folder: &VaultPath,
        paths: Vec<VaultPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = paths.into_iter().filter(|path| !folder.is_within(path));
        let steps = paths.filter_map(|from| {
            let to = folder.resolve(from.name()).ok()?;
            Some(FileMove { from, to })
        });
        let steps = steps.collect();
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.move_files(steps, window, cx).detach();
            })
            .ok();
    }

    fn menu_is_about(&self, cx: &App) -> MenuAbout {
        let selection = self.selection(cx);
        if selection.len() > 1 {
            let files = self.vault.read(cx).files();
            let mut entries = selection.iter().filter_map(|path| files.entry(path));
            return MenuAbout::Several {
                has_folders: entries.any(Entry::is_folder),
            };
        }
        self.selected(cx).map_or(MenuAbout::Vault, |path| {
            MenuAbout::of(&path, &self.vault, cx)
        })
    }

    pub fn tree(&self) -> &Entity<Tree> {
        &self.tree
    }

    /// Marks the note that shows, and opens the folders around it.
    fn set_active(&mut self, path: Option<VaultPath>, window: &mut Window, cx: &mut Context<Self>) {
        if self.active == path {
            return;
        }
        self.active = path;
        let parent = self.active_row(cx).and_then(|row| row.parent());
        if !self.expand(parent, window, cx) {
            self.mark_active(cx);
        }
    }

    fn active_row(&self, cx: &App) -> Option<VaultPath> {
        Some(self.vault.read(cx).row_of(self.active.as_ref()?))
    }

    /// Expands a folder and those around it, and tells whether one of them was closed.
    pub(crate) fn expand(
        &mut self,
        folder: Option<VaultPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folders = std::iter::successors(folder, VaultPath::parent);
        let expanded = Arc::make_mut(&mut self.expanded);
        let mut has_changed = false;
        for folder in folders.take_while(|folder| !folder.is_root()) {
            has_changed |= expanded.insert(folder);
        }
        if has_changed {
            cx.emit(PanelEvent::StateChanged);
            self.rebuild(window, cx);
        }
        has_changed
    }

    fn mark_active(&self, cx: &mut Context<Self>) {
        let id = self.active_row(cx).map(|row| row.as_str().to_owned());
        self.tree
            .update(cx, |tree, cx| tree.set_active(id.map(Into::into), cx));
    }

    fn handle_tree_event(
        &mut self,
        _: &Entity<Tree>,
        event: &TreeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TreeEvent::Open { id, in_new_tab } => {
                if let Ok(path) = VaultPath::parse(id) {
                    self.workspace
                        .update(cx, |workspace, cx| {
                            workspace.open_from_sidebar(path, *in_new_tab, window, cx);
                        })
                        .ok();
                }
            }
            TreeEvent::Move { ids, to } => {
                let folder = to
                    .as_ref()
                    .map_or(Ok(VaultPath::root()), |to| VaultPath::parse(to));
                if let Ok(folder) = folder {
                    let paths = ids.iter().filter_map(|id| VaultPath::parse(id).ok());
                    self.move_into(&folder, paths.collect(), window, cx);
                }
            }
            TreeEvent::Toggle { id, is_expanded } => {
                let Ok(path) = VaultPath::parse(id) else {
                    return;
                };
                let expanded = Arc::make_mut(&mut self.expanded);
                if *is_expanded {
                    expanded.insert(path);
                } else {
                    expanded.remove(&path);
                }
                cx.emit(PanelEvent::StateChanged);
                self.rebuild(window, cx);
            }
        }
    }

    fn follow_move(&mut self, from: &VaultPath, to: &VaultPath, cx: &mut Context<Self>) {
        self.forget_cut(from, cx);
        let expanded = self.expanded.iter();
        let moved = expanded.map(|path| moved_path(path, from, to).unwrap_or_else(|| path.clone()));
        self.expanded = Arc::new(moved.collect());
        if let Some(active) = &mut self.active
            && let Some(path) = moved_path(active, from, to)
        {
            *active = path;
        }
        self.tree.update(cx, |tree, _| {
            tree.change_ids(|id| {
                let path = moved_path(&VaultPath::parse(id).ok()?, from, to)?;
                Some(row_id(&path))
            });
        });
    }

    /// Lets the user type a new name in the row of a file, and opens the folders around it.
    pub(crate) fn rename(&mut self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        self.to_rename = Some(path.clone());
        if !self.expand(path.parent(), window, cx) {
            self.start_rename(window, cx);
        }
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_row = |path: &VaultPath| self.nodes.iter().any(|node| *node.id == *path.as_str());
        let Some(path) = self.to_rename.take_if(|path| has_row(path)) else {
            return;
        };
        let field = cx.new(|cx| {
            let mut field = TextField::new(tr!("New name"), window, cx);
            let is_folder = self
                .vault
                .read(cx)
                .files()
                .entry(&path)
                .is_some_and(Entry::is_folder);
            let name = if is_folder { path.name() } else { title(&path) };
            field.set_text(name, cx);
            let stem = match name.rfind('.') {
                Some(dot) if dot > 0 && !is_folder && !path.is_markdown() => dot,
                _ => name.len(),
            };
            field.select(0..stem, cx);
            field
        });
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Submitted | TextFieldEvent::Blurred => {
                this.finish_rename(true, window, cx);
            }
            TextFieldEvent::Cancelled => this.finish_rename(false, window, cx),
            TextFieldEvent::Changed => {}
        });
        let id = row_id(&path);
        self.tree
            .update(cx, |tree, cx| tree.edit(&id, field.clone(), window, cx));
        self.rename = Some(Renaming {
            path,
            field,
            _events: events,
        });
    }

    fn finish_rename(&mut self, is_kept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Renaming { path, field, .. }) = self.rename.take() else {
            return;
        };
        self.tree
            .update(cx, |tree, cx| tree.finish_edit(window, cx));
        let name = field.read(cx).text(cx).trim().to_owned();
        if is_kept && !name.is_empty() {
            self.workspace
                .update(cx, |workspace, cx| {
                    workspace.rename_to(&path, &name, window, cx).detach();
                })
                .ok();
        }
    }

    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vault = self.vault.read(cx);
        let (files, exclusions) = (vault.files().clone(), vault.exclusions().clone());
        let icons = vault.note_icons().clone();
        let expanded = Arc::clone(&self.expanded);
        let pages = vault.folder_pages().clone();
        let nodes = cx.background_spawn(async move {
            let shown = Shown {
                files,
                exclusions,
                expanded,
                icons,
                pages,
            };
            shown.nodes()
        });
        self.rebuild = Some(cx.spawn_in(window, async move |this, cx| {
            let nodes = nodes.await;
            this.update_in(cx, |this, window, cx| this.show_nodes(nodes, window, cx))
                .ok();
        }));
    }

    fn show_nodes(&mut self, nodes: Arc<[TreeNode]>, window: &mut Window, cx: &mut Context<Self>) {
        self.nodes = Arc::clone(&nodes);
        self.tree.update(cx, |tree, cx| tree.set_nodes(nodes, cx));
        self.mark_active(cx);
        let has_row = |path: &VaultPath| self.nodes.iter().any(|node| *node.id == *path.as_str());
        if self
            .rename
            .take_if(|renaming| !has_row(&renaming.path))
            .is_some()
        {
            window.focus(&self.tree.focus_handle(cx), cx);
        }
        self.start_rename(window, cx);
    }
}

fn row_id(path: &VaultPath) -> SharedString {
    path.as_str().to_owned().into()
}

fn file_icon(path: &VaultPath) -> IconName {
    if markdown::is_image(path.name()) {
        IconName::Image
    } else {
        IconName::File
    }
}

/// What decides which rows the tree has.
struct Shown {
    files: vault::Snapshot,
    exclusions: Exclusions,
    expanded: Arc<FxHashSet<VaultPath>>,
    icons: NoteIcons,
    pages: FolderPages,
}

impl Shown {
    fn nodes(&self) -> Arc<[TreeNode]> {
        let mut nodes = Vec::new();
        self.add(self.files.root().children(), 0, false, &mut nodes);
        nodes.into()
    }

    /// Of a page only the folders have rows, because it shows its notes itself.
    fn add(&self, entries: &[Entry], depth: usize, is_page: bool, nodes: &mut Vec<TreeNode>) {
        let entries = entries.iter().filter(|entry| !self.exclusions.has(entry));
        for entry in entries.filter(|entry| entry.is_folder() || !is_page) {
            let path = entry.path();
            let page = self.pages.get(path);
            let page = page.filter(|page| self.files.contains(&page.note));
            let is_folder = entry.is_folder() && page.is_none();
            let is_expanded = is_folder.then(|| self.expanded.contains(path));
            let name = if entry.is_folder() {
                entry.name()
            } else {
                title(path)
            };
            nodes.push(TreeNode {
                id: row_id(path),
                label: name.to_owned().into(),
                icon: Some(match page {
                    Some(page) => match self.icons.get(&page.note) {
                        Some(icon) => TreeIcon::Emoji(icon.clone()),
                        None => TreeIcon::Page(page.icon),
                    },
                    None if is_folder => TreeIcon::Folder,
                    None => self.file_icon(path),
                }),
                depth,
                is_expanded,
                is_page: page.is_some(),
            });
            if page.is_some() || is_expanded == Some(true) {
                self.add(entry.children(), depth + 1, page.is_some(), nodes);
            }
        }
    }

    fn file_icon(&self, path: &VaultPath) -> TreeIcon {
        if !path.is_markdown() {
            return TreeIcon::File(file_icon(path));
        }
        match self.icons.get(path) {
            Some(icon) => TreeIcon::Emoji(icon.clone()),
            None => TreeIcon::Note,
        }
    }
}

impl Panel for FileTree {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = active.and_then(|active| {
            let Location { kind, path, .. } = &active.location;
            let is_of_folder = ItemKinds::get(kind, cx).is_some_and(|kind| kind.is_of_folder());
            let folder = path.as_ref().filter(|_| is_of_folder)?.parent();
            folder.filter(|folder| !folder.is_root())
        });
        let file = active.and_then(|active| active.location.path.clone());
        self.set_active(path.or(file), window, cx);
    }

    fn target(&self, cx: &App) -> PanelTarget {
        PanelTarget::Selection(self.selected(cx))
    }

    fn state(&self, _: &App) -> Value {
        let mut expanded: Vec<_> = self.expanded.iter().map(VaultPath::as_str).collect();
        expanded.sort_unstable();
        expanded.into()
    }
}

impl Focusable for FileTree {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.tree.focus_handle(cx)
    }
}

impl Render for FileTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let items = self.menu_items.clone();
        let menu = ContextMenu::new("file-menu", move |menu, _, cx| {
            let about = this.upgrade().map(|this| {
                let this = this.read(cx);
                (
                    this.menu_is_about(cx),
                    this.selected(cx),
                    this.vault.clone(),
                )
            });
            let (about, file) = match &about {
                Some((about, selected, vault)) => {
                    (*about, selected.as_ref().map(|path| (path, vault)))
                }
                None => (MenuAbout::Vault, None),
            };
            items.add_to(Commands::add_to_file_menu(menu, about, file, cx))
        });
        let this = cx.weak_entity();
        let menu = menu.prepare(move |_, cx| {
            let this = this.upgrade()?.read(cx);
            let (items, vault) = (this.menu_items.clone(), this.vault.clone());
            let file = this.selected(cx)?;
            match this.menu_is_about(cx) {
                MenuAbout::Several { .. } => items.wait_for(Vec::new(), cx),
                _ => file_menu::ask(&items, &file, &vault, cx),
            }
        });
        let (nodes, vault) = (self.tree.clone(), self.vault.clone());
        let tree = NoteSpot::several(self.tree.clone(), move |position, cx| {
            let tree = nodes.read(cx);
            let (node, row) = tree.node_at(position, cx).filter(|_| !tree.has_marks())?;
            let path = VaultPath::parse(&node.id).ok()?;
            let entry = vault.read(cx).files().entry(&path)?;
            let note = HoveredNote::File { path, place: 0 };
            (!entry.is_folder()).then_some((note, row))
        });
        let tree = tree.beside();
        div()
            .key_context(FILE_TREE)
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::cancel))
            .size_full()
            .child(menu.size_full().child(tree))
    }
}
