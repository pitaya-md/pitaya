use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{
    AnyView, App, AppContext, BorrowAppContext, Context, Div, Entity, Global, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div,
};
use language::tr;
use settings::{Field, Page};
use ui::{Button, ButtonVariant, ControlSize, IconName, MenuItem, Popover, rems_from_px};
use vault::VaultInfo;

use crate::{SettingsRow, SettingsSection, window::open_settings_and};

/// A vault that the user opened on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownVault {
    pub path: PathBuf,
    pub is_open: bool,
}

/// What the user asks for on the Vaults page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VaultRequest {
    /// Shows it in its window, or in a new one.
    Open(PathBuf),
    /// Shows its folder in the system's file manager.
    Reveal(PathBuf),
    /// Takes it off the list. The folder stays.
    Forget(PathBuf),
    /// Lets the user say where the folder of a missing vault is now.
    Locate(PathBuf),
    /// Lets the user choose a folder that is there.
    Add,
    /// Lets the user name a new folder.
    Create,
}

/// What sync adds to the Vaults page.
#[derive(Clone, Copy)]
pub struct VaultsSync {
    /// How the vault in a folder syncs, in a few words, and nothing for one that is only here. The
    /// page calls it from a background task.
    pub state: fn(&Path) -> Option<SharedString>,
    /// Asks the user, and ends the sync of a vault.
    pub stop: fn(PathBuf, &mut Window, &mut App),
    /// The page with the vaults of this computer and those that are on a server and not here.
    pub page: fn(Entity<LocalVaults>, &mut Window, &mut App) -> AnyView,
    /// Opens the dialog for a new vault, which an account may get too.
    pub create: fn(&mut Window, &mut App),
}

/// Shows the dialog for a new vault. Returns false when nothing knows one.
pub fn create_vault(cx: &mut App) -> bool {
    let sync = cx.try_global::<KnownVaults>().and_then(|known| known.sync);
    if let Some(sync) = sync {
        open_settings_and(Some(Page::Vaults.id()), sync.create, cx);
    }
    sync.is_some()
}

type RequestHandler = Rc<dyn Fn(VaultRequest, &mut App)>;

/// The vaults for the Vaults page. The app sets them, and there is no such page before it does.
pub struct KnownVaults {
    vaults: Vec<KnownVault>,
    /// What went wrong with a vault that the user wanted something from.
    problems: HashMap<PathBuf, SharedString>,
    sync: Option<VaultsSync>,
    on_request: RequestHandler,
}

impl Global for KnownVaults {}

impl KnownVaults {
    pub fn init(on_request: impl Fn(VaultRequest, &mut App) + 'static, cx: &mut App) {
        cx.set_global(Self {
            vaults: Vec::new(),
            problems: HashMap::new(),
            sync: None,
            on_request: Rc::new(on_request),
        });
    }

    /// Call it when the list or a window changes.
    pub fn set(vaults: Vec<KnownVault>, cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.update_global(|this: &mut Self, _| {
                let is_there = |path: &PathBuf| vaults.iter().any(|vault| vault.path == *path);
                this.problems.retain(|path, _| is_there(path));
                this.vaults = vaults;
            });
        }
    }

    /// Call it after [`init`](Self::init).
    pub fn set_sync(sync: VaultsSync, cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.update_global(|this: &mut Self, _| this.sync = Some(sync));
        }
    }

    pub(crate) fn open_count(cx: &App) -> usize {
        cx.try_global::<Self>().map_or(0, |this| {
            this.vaults.iter().filter(|vault| vault.is_open).count()
        })
    }

    pub(crate) fn has_sync(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|this| this.sync.is_some())
    }

    /// Says what is wrong with a vault, or that it is fine again. The page looks at the folders
    /// again either way.
    pub fn report(path: &Path, problem: Option<SharedString>, cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.update_global(|this: &mut Self, _| match problem {
                Some(problem) => {
                    this.problems.insert(path.to_owned(), problem);
                }
                None => {
                    this.problems.remove(path);
                }
            });
        }
    }

    fn request(request: VaultRequest, cx: &mut App) {
        let on_request = Rc::clone(&cx.global::<Self>().on_request);
        on_request(request, cx);
    }
}

/// What the folder of a vault said.
#[derive(Default)]
struct Found {
    /// The folder is not there, for example on a disk that is not connected.
    is_missing: bool,
    /// The folder is there without its vault. A window that was open while the folder moved leaves
    /// such a one behind.
    is_left_behind: bool,
    sync: Option<SharedString>,
}

/// Vaults that belong together, such as those of a team, for menus.
#[derive(Clone)]
pub struct VaultGroup {
    pub title: SharedString,
    pub here: Vec<PathBuf>,
    pub elsewhere: Vec<VaultElsewhere>,
}

/// A vault of an account that has no folder on this computer.
#[derive(Clone)]
pub struct VaultElsewhere {
    pub name: SharedString,
    pub download: Rc<dyn Fn(&mut App)>,
}

/// What the servers said last about the vaults. A vault that is in no group belongs to the person.
#[derive(Default)]
pub struct VaultGroups(pub Vec<VaultGroup>);

impl Global for VaultGroups {}

/// The rows of the vaults that have a folder on this computer.
pub struct LocalVaults {
    found: HashMap<PathBuf, Found>,
    looking: Task<()>,
    _changes: Subscription,
}

impl LocalVaults {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            found: HashMap::new(),
            looking: Task::ready(()),
            _changes: cx.observe_global::<KnownVaults>(Self::look),
        };
        this.look(cx);
        this
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let known = cx.global::<KnownVaults>();
        let (vaults, sync) = (known.vaults.clone(), known.sync);
        let found = cx.background_spawn(async move {
            let found = vaults.into_iter().map(|vault| {
                let is_missing = !vault.path.is_dir();
                let is_left_behind =
                    !is_missing && matches!(VaultInfo::of_folder(&vault.path), Ok(None));
                let sync = sync.filter(|_| !is_missing);
                let sync = sync.and_then(|sync| (sync.state)(&vault.path));
                let found = Found {
                    is_missing,
                    is_left_behind,
                    sync,
                };
                (vault.path, found)
            });
            found.collect()
        });
        self.looking = cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                this.found = found;
                cx.notify();
            })
            .ok();
        });
    }

    pub fn folders(cx: &App) -> Vec<PathBuf> {
        let vaults = cx.global::<KnownVaults>().vaults.iter();
        vaults.map(|vault| vault.path.clone()).collect()
    }

    /// The ways to one more vault.
    pub fn ways(cx: &App) -> Div {
        let open = Button::new("add-vault", tr!("Open Folder…"))
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .on_click(|_, _, cx| KnownVaults::request(VaultRequest::Add, cx));
        let create = cx.global::<KnownVaults>().sync.map(|sync| sync.create);
        let create = Button::new("new-vault", tr!("New Vault…"))
            .variant(ButtonVariant::Secondary)
            .size(ControlSize::Small)
            .on_click(move |_, window, cx| match create {
                Some(create) => create(window, cx),
                None => KnownVaults::request(VaultRequest::Create, cx),
            });
        let create = div()
            .debug_selector(|| "vaults.new".to_owned())
            .child(create);
        div().flex().gap(rems_from_px(8.)).child(open).child(create)
    }

    /// The row of the vault in a folder, with more facts after how it syncs.
    pub fn row(&self, folder: &Path, facts: &[String], cx: &App) -> Option<SettingsRow> {
        let known = cx.global::<KnownVaults>();
        let vault = known.vaults.iter().find(|vault| vault.path == folder)?;
        Some(self.row_of(vault, facts, known))
    }

    fn row_of(&self, vault: &KnownVault, facts: &[String], known: &KnownVaults) -> SettingsRow {
        let id = vault.path.to_string_lossy().into_owned();
        let name = vault.path.file_name().unwrap_or(vault.path.as_os_str());
        let name = SharedString::from(name.to_string_lossy().into_owned());
        let found = self.found.get(&vault.path);
        let is_missing = found.is_some_and(|found| found.is_missing);
        let is_left_behind = found.is_some_and(|found| found.is_left_behind);
        let state = found.and_then(|found| found.sync.clone());
        let (label, request): (_, fn(PathBuf) -> VaultRequest) = if vault.is_open {
            (tr!("Show"), VaultRequest::Open)
        } else if is_missing || is_left_behind {
            (tr!("Locate…"), VaultRequest::Locate)
        } else {
            (tr!("Open"), VaultRequest::Open)
        };
        let path = vault.path.clone();
        let main = Button::new(SharedString::from(format!("open {id}")), label)
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, _, cx| KnownVaults::request(request(path.clone()), cx));
        let main = div()
            .debug_selector(|| format!("vaults.open-{name}"))
            .child(main);
        let more = Button::icon_only(
            SharedString::from(format!("more {id}")),
            IconName::MoreHorizontal,
            tr!("More for {name}"),
        );
        let path = vault.path.clone();
        let is_open = vault.is_open;
        let stop = known.sync.map(|sync| sync.stop).filter(|_| state.is_some());
        let menu = Popover::menu(more, move |menu, _, _| {
            let (reveal, forget) = (path.clone(), path.clone());
            let menu = menu.item(
                MenuItem::new(ui::REVEAL_LABEL, move |_, cx| {
                    KnownVaults::request(VaultRequest::Reveal(reveal.clone()), cx);
                })
                .disabled(is_missing),
            );
            let menu = if is_left_behind && !is_open {
                let path = path.clone();
                menu.item(MenuItem::new(tr!("Open as New Vault"), move |_, cx| {
                    KnownVaults::request(VaultRequest::Open(path.clone()), cx);
                }))
            } else {
                menu
            };
            let menu = match stop {
                Some(stop) => {
                    let path = path.clone();
                    menu.item(MenuItem::new(tr!("Stop Syncing…"), move |window, cx| {
                        stop(path.clone(), window, cx);
                    }))
                }
                None => menu,
            };
            menu.item(
                MenuItem::new(tr!("Remove from List"), move |_, cx| {
                    KnownVaults::request(VaultRequest::Forget(forget.clone()), cx);
                })
                .disabled(is_open),
            )
        });
        let place = id;
        let state = state.map_or_else(|| tr!("Only on this computer").into(), String::from);
        let state = [state].iter().chain(facts).cloned().collect::<Vec<_>>();
        let problem = known.problems.get(&vault.path).cloned();
        let problem = problem
            .or(is_missing.then_some(tr!("Folder not found").into()))
            .or(is_left_behind.then_some(tr!("The vault is not in this folder any more").into()));
        SettingsRow::new(place.clone(), name.clone())
            .icon(IconName::Book)
            .tooltip(place)
            .description(state.join(" · "))
            .problem(problem)
            .child(main)
            .child(
                div()
                    .debug_selector(|| format!("vaults.menu-{name}"))
                    .child(menu),
            )
    }
}

pub(crate) struct VaultsPage {
    local: Entity<LocalVaults>,
    with_accounts: Option<AnyView>,
    _changes: Subscription,
}

impl VaultsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let local = cx.new(LocalVaults::new);
        let sync = cx.global::<KnownVaults>().sync;
        Self {
            with_accounts: sync.map(|sync| (sync.page)(local.clone(), window, cx)),
            _changes: cx.observe(&local, |_, _, cx| cx.notify()),
            local,
        }
    }
}

impl Render for VaultsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().children(self.with_accounts.clone());
        if self.with_accounts.is_some() {
            return page;
        }
        let local = self.local.read(cx);
        let rows = LocalVaults::folders(cx).into_iter();
        let rows: Vec<_> = rows
            .filter_map(|folder| local.row(&folder, &[], cx))
            .collect();
        page.child(
            SettingsSection::new(Field::LocalVaults.info().section)
                .action(LocalVaults::ways(cx))
                .children(rows),
        )
    }
}
