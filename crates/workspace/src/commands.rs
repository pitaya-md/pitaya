use std::{collections::BTreeMap, rc::Rc, sync::Arc};

use gpui::{
    Action, App, BorrowAppContext, Context, Entity, Global, KeyBindingContextPredicate, Menu,
    MenuItem, SharedString, Task, Window,
};
use language::{Language, Name, Text, tr};
use rustc_hash::FxHashSet;
pub use settings::Scope as KeyScope;
use settings_ui::Hotkeys;
use ui::{IconName, IconTile};
use vault::{Entry, VaultPath};

use crate::{
    actions::{
        CopyFullPath, CopyPath, Duplicate, MoveToTrash, NewNote, OpenAsNote, OpenInNewTab,
        OpenToSide,
    },
    item::ItemKinds,
    open_vault::OpenVault,
    registry::IdTaken,
    workspace_view::Workspace,
};

type LookFor = dyn Fn(&VaultPath, &Entity<OpenVault>, &mut App) -> (SharedString, IconName);
type Handler = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

/// Runs the command with this id, for commands without an action of their own.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = workspace, no_json)]
pub(crate) struct RunCommand(pub Arc<str>);

/// Something the user can do. Every surface that offers it reads the same [`Commands`].
pub struct Command {
    id: Arc<str>,
    label: Name,
    group: Name,
    action: Box<dyn Action>,
    handler: Option<Handler>,
    scope: KeyScope,
    keys: Vec<SharedString>,
    has_fixed_keys: bool,
    yields_to_focus: bool,
    menu: Option<(MenuName, usize)>,
    submenu: Option<Name>,
    file_menu: Option<usize>,
    more_menu: Option<usize>,
    other_names: &'static [&'static str],
    only_for: Option<MenuTarget>,
    icon: Option<IconName>,
    look_for: Option<Rc<LookFor>>,
    is_offered: Option<IsOffered>,
    tile: IconTile,
    is_destructive: bool,
}

/// What a command of the file tree's context menu is only for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuTarget {
    Note,
    /// A note, or a folder that shows as one item.
    Page,
    /// A folder that shows as one item.
    FolderPage,
    Folder,
    /// A folder or the vault, where something new goes.
    Place,
}

/// The menus of the menu bar, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuName {
    File,
    Edit,
    Format,
    View,
    Window,
    Help,
}

/// What the user opened the context menu of the file tree for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuAbout {
    /// The empty area below the files.
    Vault,
    Folder,
    /// A folder that shows as one item, such as a database.
    FolderPage,
    /// Files and folders that the user selected together.
    Several {
        has_folders: bool,
    },
    File {
        /// Whether the file opens as something else than its text.
        is_claimed: bool,
        is_note: bool,
    },
}

impl MenuAbout {
    pub fn of(path: &VaultPath, vault: &Entity<OpenVault>, cx: &App) -> Self {
        let open = vault.read(cx);
        if open.folder_pages().get(path).is_some() {
            return Self::FolderPage;
        }
        if open.files().entry(path).is_some_and(Entry::is_folder) {
            return Self::Folder;
        }
        Self::File {
            is_claimed: ItemKinds::claiming(path, vault, cx).is_some(),
            is_note: path.is_markdown(),
        }
    }

    fn offers(self, command: &Command) -> bool {
        let is_target = match command.only_for {
            None => true,
            Some(MenuTarget::Note) => matches!(self, Self::File { is_note: true, .. }),
            Some(MenuTarget::Page) => {
                matches!(self, Self::FolderPage | Self::File { is_note: true, .. })
            }
            Some(MenuTarget::FolderPage) => self == Self::FolderPage,
            Some(MenuTarget::Folder) => self == Self::Folder,
            Some(MenuTarget::Place) => matches!(self, Self::Vault | Self::Folder),
        };
        if !is_target {
            return false;
        }
        let action = &*command.action;
        let is_one_of = |actions: &[&dyn Action]| actions.iter().any(|one| one.partial_eq(action));
        match self {
            Self::Vault => command.only_for.is_some() || is_one_of(&[&NewNote]),
            Self::Several { has_folders } => {
                is_one_of(&[&OpenInNewTab, &CopyPath, &CopyFullPath, &MoveToTrash])
                    || !has_folders && is_one_of(&[&Duplicate])
            }
            Self::Folder => !is_one_of(&[&OpenInNewTab, &OpenToSide, &OpenAsNote, &Duplicate]),
            Self::FolderPage => !is_one_of(&[&Duplicate]),
            Self::File { is_claimed, .. } => is_claimed || !is_one_of(&[&OpenAsNote]),
        }
    }
}

/// Where the shortcuts of a scope work.
fn key_context(scope: KeyScope) -> Option<KeyBindingContextPredicate> {
    let context = match scope {
        KeyScope::Global => return None,
        KeyScope::Note => "NoteEditor",
        KeyScope::Editor => "Editor && !SingleLine",
        KeyScope::FileTree => "FileTree > Tree",
        KeyScope::Search => "VaultSearch",
    };
    let context = KeyBindingContextPredicate::parse(context);
    context.inspect_err(|error| log::error!("{error}")).ok()
}

impl MenuName {
    const ALL: [Self; 6] = [
        Self::File,
        Self::Edit,
        Self::Format,
        Self::View,
        Self::Window,
        Self::Help,
    ];

    pub fn label(self) -> Text {
        match self {
            Self::File => tr!("File"),
            Self::Edit => tr!("Edit"),
            Self::Format => tr!("Format"),
            Self::View => tr!("View"),
            Self::Window => tr!("Window"),
            Self::Help => tr!("Help"),
        }
    }
}

impl Command {
    /// The group in the context menu of the file tree that deletes.
    pub const LAST_FILE_GROUP: usize = 9;

    /// `id` never changes, because `hotkeys.json` names the command by it: `file.new`, or
    /// `<plugin>:<command>` for one of a plugin. No other command may have an equal `action`.
    pub fn new(id: impl Into<Arc<str>>, label: impl Into<Name>, action: impl Action) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            action: Box::new(action),
            group: Name::default(),
            handler: None,
            scope: KeyScope::Global,
            has_fixed_keys: false,
            yields_to_focus: false,
            keys: Vec::new(),
            menu: None,
            submenu: None,
            file_menu: None,
            more_menu: None,
            other_names: &[],
            only_for: None,
            icon: None,
            look_for: None,
            is_offered: None,
            tile: IconTile::Action,
            is_destructive: false,
        }
    }

    /// A command that does something in the window that has the focus.
    pub fn in_workspace(
        id: impl Into<Arc<str>>,
        label: impl Into<Name>,
        run: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) -> Self {
        let id = id.into();
        let mut command = Self::new(id.clone(), label, RunCommand(id));
        command.handler = Some(Rc::new(run));
        command
    }

    /// Adds a shortcut, such as `cmd-k cmd-right`. The user can choose another one.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys.push(keys.into());
        self
    }

    pub fn scope(mut self, scope: KeyScope) -> Self {
        self.scope = scope;
        self
    }

    /// Its shortcuts are not here and the user cannot choose others, such as for Undo.
    pub fn fixed(mut self) -> Self {
        self.has_fixed_keys = true;
        self
    }

    /// Leaves its shortcuts to what has the focus when that uses the same keys.
    pub fn yielding_to_focus(mut self) -> Self {
        self.yields_to_focus = true;
        self
    }

    /// Shows the command in the menu bar. A separator stands between groups.
    pub fn menu(mut self, menu: MenuName, group: usize) -> Self {
        self.menu = Some((menu, group));
        self
    }

    /// Puts the command into a menu inside of its group in the menu bar, and of its place in
    /// [`more_menu`](Self::more_menu), with the others there that name the same title.
    pub fn submenu(mut self, title: impl Into<Name>) -> Self {
        self.submenu = Some(title.into());
        self
    }

    /// Shows the command in the context menu of the file tree, where [`Workspace::target`] is the file
    /// that the user clicked. The app has its own commands in the groups 0, 1 and
    /// [`LAST_FILE_GROUP`](Self::LAST_FILE_GROUP).
    pub fn file_menu(mut self, group: usize) -> Self {
        self.file_menu = Some(group);
        self
    }

    /// Shows the command in the context menu of the file tree, as [`file_menu`](Self::file_menu)
    /// does, but only for notes.
    pub fn note_menu(mut self, group: usize) -> Self {
        self.only_for = Some(MenuTarget::Note);
        self.file_menu(group)
    }

    /// Shows the command in the context menu of the file tree, as [`file_menu`](Self::file_menu)
    /// does, but only for notes and for folders that show as one item, such as databases.
    /// [`Workspace::target_file`] is the note of both.
    pub fn page_menu(mut self, group: usize) -> Self {
        self.only_for = Some(MenuTarget::Page);
        self.file_menu(group)
    }

    /// Shows the command in the context menu of the file tree, as [`file_menu`](Self::file_menu)
    /// does, but only for folders that show as one item.
    pub fn folder_page_menu(mut self, group: usize) -> Self {
        self.only_for = Some(MenuTarget::FolderPage);
        self.file_menu(group)
    }

    /// Shows the command in the context menu of the file tree, as [`file_menu`](Self::file_menu)
    /// does, but only for folders and for the vault itself, in the empty area below the files.
    pub fn place_menu(mut self, group: usize) -> Self {
        self.only_for = Some(MenuTarget::Place);
        self.file_menu(group)
    }

    /// Shows the command in the context menu of the file tree, as [`file_menu`](Self::file_menu)
    /// does, but only for folders that do not show as one item.
    pub fn folder_menu(mut self, group: usize) -> Self {
        self.only_for = Some(MenuTarget::Folder);
        self.file_menu(group)
    }

    /// Shows the command in the menu with more actions at the top of the window while a note is open.
    pub fn more_menu(mut self, place: usize) -> Self {
        self.more_menu = Some(place);
        self
    }

    /// Words that people look for and that its label does not have, in lower case.
    pub fn also_called(mut self, names: &'static [&'static str]) -> Self {
        self.other_names = names;
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Has the menus about a file say what the command does to that file, such as to pin or to unpin
    /// it.
    pub fn for_file(
        mut self,
        look: impl Fn(&VaultPath, &Entity<OpenVault>, &mut App) -> (SharedString, IconName) + 'static,
    ) -> Self {
        self.look_for = Some(Rc::new(look));
        self
    }

    /// Has the command palette leave the command out while `is_offered` says no, such as while its
    /// feature is off in the vault.
    pub fn offered_when(
        mut self,
        is_offered: impl Fn(&Workspace, &mut App) -> bool + 'static,
    ) -> Self {
        self.is_offered = Some(Rc::new(is_offered));
        self
    }

    /// Says that the command makes something new.
    pub fn creates(mut self) -> Self {
        self.tile = IconTile::Create;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.tile = IconTile::Remove;
        self.is_destructive = true;
        self
    }

    pub fn id(&self) -> &Arc<str> {
        &self.id
    }

    pub fn label(&self) -> SharedString {
        self.label.text()
    }

    /// Guides use this name.
    pub(crate) fn english_label(&self) -> &str {
        self.label.in_language(Language::English)
    }

    pub(crate) fn other_names(&self) -> &'static [&'static str] {
        self.other_names
    }

    pub(crate) fn submenu_title(&self) -> Option<SharedString> {
        self.submenu.as_ref().map(Name::text)
    }

    pub fn has_fixed_keys(&self) -> bool {
        self.has_fixed_keys
    }

    pub(crate) fn menu_item(&self) -> ui::MenuItem {
        let mut item = ui::MenuItem::action(self.label(), self.action.boxed_clone());
        if let Some(icon) = self.icon {
            item = item.icon(icon);
        }
        if self.is_destructive {
            item = item.destructive();
        }
        item
    }

    fn menu_bar_item(&self) -> MenuItem {
        MenuItem::Action {
            name: self.label(),
            action: self.action.boxed_clone(),
            os_action: None,
            checked: false,
            disabled: false,
        }
    }

    fn hotkey(&self) -> settings_ui::Command {
        let (label, group) = (self.label.clone(), self.group.clone());
        let action = self.action.boxed_clone();
        let mut hotkey = settings_ui::Command::new(&self.id, label, group, action);
        for keys in &self.keys {
            hotkey = hotkey.keys(keys.clone());
        }
        let context = if self.yields_to_focus {
            Some(KeyBindingContextPredicate::Identifier("Workspace".into()))
        } else {
            key_context(self.scope)
        };
        match context {
            Some(context) => hotkey.within(self.scope, context),
            None => hotkey,
        }
    }

    /// The title that the settings list the command under.
    pub fn group(&self) -> &Name {
        &self.group
    }

    pub fn action(&self) -> &dyn Action {
        &*self.action
    }

    pub(crate) fn shown_icon(&self) -> Option<IconName> {
        self.icon
    }

    pub(crate) fn tile(&self) -> IconTile {
        self.tile
    }
}

/// Every command that the app has now. Those of a plugin come and go with it. Surfaces that keep a
/// copy observe this global, and those that show shortcuts too, such as the menu bar, observe
/// [`Hotkeys`].
#[derive(Default)]
pub struct Commands {
    commands: Vec<Command>,
    unavailable: Option<FindUnavailable>,
}

/// Asks whether the command palette lists a command now.
type IsOffered = Rc<dyn Fn(&Workspace, &mut App) -> bool>;

/// Asks which commands do nothing right now, by their ids.
type FindUnavailable = Rc<dyn Fn(&Workspace, &mut App) -> Task<FxHashSet<Arc<str>>>>;

impl Global for Commands {}

impl Commands {
    /// Adds commands under the title that the settings list them under. Adds none when the id of
    /// one is taken.
    pub fn register(
        group: impl Into<Name>,
        commands: impl IntoIterator<Item = Command>,
        cx: &mut App,
    ) -> Result<(), IdTaken> {
        let group = group.into();
        let mut commands: Vec<_> = commands.into_iter().collect();
        let known = Self::all(cx).iter().map(|command| command.id.clone());
        let mut taken: FxHashSet<_> = known.collect();
        for command in &mut commands {
            command.group = group.clone();
            if !taken.insert(command.id.clone()) {
                return Err(IdTaken(command.id.clone()));
            }
        }
        let hotkeys: Vec<_> = commands
            .iter()
            .filter(|command| !command.has_fixed_keys)
            .map(Command::hotkey)
            .collect();
        cx.update_default_global(|all: &mut Self, _| all.commands.extend(commands));
        Hotkeys::register(hotkeys, cx);
        Ok(())
    }

    /// Says how to find out which commands do nothing right now, where only their owner knows.
    pub fn ask_for_unavailable(
        find: impl Fn(&Workspace, &mut App) -> Task<FxHashSet<Arc<str>>> + 'static,
        cx: &mut App,
    ) {
        cx.default_global::<Self>().unavailable = Some(Rc::new(find));
    }

    pub(crate) fn unavailable(
        workspace: &Workspace,
        cx: &mut App,
    ) -> Option<Task<FxHashSet<Arc<str>>>> {
        let find = cx.try_global::<Self>()?.unavailable.clone()?;
        Some(find(workspace, cx))
    }

    pub(crate) fn not_offered(workspace: &Workspace, cx: &mut App) -> FxHashSet<Arc<str>> {
        let conditions: Vec<_> = Self::all(cx)
            .iter()
            .filter_map(|command| Some((command.id.clone(), command.is_offered.clone()?)))
            .collect();
        let hidden = conditions
            .into_iter()
            .filter(|(_, is_offered)| !is_offered(workspace, cx));
        hidden.map(|(id, _)| id).collect()
    }

    /// Takes commands out, such as those of a plugin that the user turned off.
    pub fn unregister(ids: &[impl AsRef<str>], cx: &mut App) {
        cx.update_default_global(|all: &mut Self, _| {
            all.commands
                .retain(|command| !ids.iter().any(|id| *id.as_ref() == *command.id));
        });
        Hotkeys::unregister(ids, cx);
    }

    pub fn all(cx: &App) -> &[Command] {
        cx.try_global::<Self>().map_or(&[], |all| &all.commands)
    }

    pub fn get<'a>(id: &str, cx: &'a App) -> Option<&'a Command> {
        Self::all(cx).iter().find(|command| *command.id == *id)
    }

    pub(crate) fn handler(id: &str, cx: &App) -> Option<Handler> {
        Self::get(id, cx)?.handler.clone()
    }

    pub fn find<'a>(action: &dyn Action, cx: &'a App) -> Option<&'a Command> {
        let mut commands = Self::all(cx).iter();
        commands.find(|command| command.action.partial_eq(action))
    }

    /// What people call an action, for a button or a menu.
    pub fn label(action: &dyn Action, cx: &App) -> SharedString {
        Self::find(action, cx).map_or_else(|| action.name().into(), |command| command.label())
    }

    /// The entry of a context menu for a registered command.
    pub fn menu_item(action: &dyn Action, cx: &App) -> ui::MenuItem {
        match Self::find(action, cx) {
            Some(command) => command.menu_item(),
            None => ui::MenuItem::action(action.name(), action.boxed_clone()),
        }
    }

    /// The entry of a menu about a file.
    pub(crate) fn menu_item_for(
        action: &dyn Action,
        file: &VaultPath,
        vault: &Entity<OpenVault>,
        cx: &mut App,
    ) -> ui::MenuItem {
        let item = Self::menu_item(action, cx);
        let look = Self::find(action, cx).and_then(|command| command.look_for.clone());
        match look {
            Some(look) => looking(item, look(file, vault, cx)),
            None => item,
        }
    }

    /// The commands of [`Command::more_menu`], by their place.
    pub(crate) fn in_more_menu(cx: &App) -> Vec<Vec<&Command>> {
        in_groups(Self::all(cx), |command| command.more_menu)
    }

    /// Fills the context menu of a file.
    pub(crate) fn add_to_file_menu(
        menu: ui::Menu,
        about: MenuAbout,
        file: Option<(&VaultPath, &Entity<OpenVault>)>,
        cx: &mut App,
    ) -> ui::Menu {
        let groups = in_groups(Self::all(cx), |command| {
            command.file_menu.filter(|_| about.offers(command))
        });
        let items = |group: Vec<&Command>| {
            let items = group.into_iter();
            let items = items.map(|command| (command.menu_item(), command.look_for.clone()));
            items.collect::<Vec<_>>()
        };
        let groups: Vec<_> = groups.into_iter().map(items).collect();
        let groups = groups.into_iter().enumerate();
        groups.fold(menu, |menu, (index, group)| {
            let menu = if index > 0 { menu.separator() } else { menu };
            group.into_iter().fold(menu, |menu, (item, look)| {
                menu.item(match (look, file) {
                    (Some(look), Some((path, vault))) => looking(item, look(path, vault, cx)),
                    _ => item,
                })
            })
        })
    }

    /// The menus of the menu bar, without the one of the app itself.
    pub fn menus(cx: &App) -> Vec<Menu> {
        let commands = Self::all(cx);
        let menus = MenuName::ALL.into_iter().map(|name| {
            let groups = in_groups(commands, |command| {
                let (menu, group) = command.menu?;
                (menu == name).then_some(group)
            });
            let mut items = Vec::new();
            for group in groups {
                if !items.is_empty() {
                    items.push(MenuItem::separator());
                }
                items.extend(with_submenus(group));
            }
            Menu::new(name.label()).items(items)
        });
        menus.collect()
    }

    /// The label and the icon of each command that has one.
    pub fn menu_icons(cx: &App) -> Vec<(SharedString, IconName)> {
        let commands = Self::all(cx);
        let icons = commands
            .iter()
            .filter_map(|command| Some((command.label(), command.icon?)));
        icons.collect()
    }
}

fn looking(item: ui::MenuItem, (label, icon): (SharedString, IconName)) -> ui::MenuItem {
    item.label(label).icon(icon)
}

/// The items of one group in the menu bar. A submenu stands where its first command is.
fn with_submenus(group: Vec<&Command>) -> Vec<MenuItem> {
    let mut titles = Vec::new();
    let mut items = Vec::new();
    for command in &group {
        let Some(title) = &command.submenu else {
            items.push(command.menu_bar_item());
            continue;
        };
        if titles.contains(&title) {
            continue;
        }
        titles.push(title);
        let commands = group
            .iter()
            .filter(|command| command.submenu.as_ref() == Some(title));
        let submenu =
            Menu::new(title.text()).items(commands.map(|command| command.menu_bar_item()));
        items.push(MenuItem::submenu(submenu));
    }
    items
}

/// The commands that have a group in a menu, one list for each group in order.
fn in_groups(
    commands: &[Command],
    group_of: impl Fn(&Command) -> Option<usize>,
) -> Vec<Vec<&Command>> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for command in commands {
        if let Some(group) = group_of(command) {
            groups.entry(group).or_default().push(command);
        }
    }
    groups.into_values().collect()
}
