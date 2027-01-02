use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{
    AnyView, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, Global,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Pixels, Render,
    SharedString, Styled, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, point, prelude::FluentBuilder, px, size,
};
use language::tr;
use settings::{Field, Page, VaultFile, VaultSettings};
use settings_ui::{
    VaultConfig, active_vault, create_vault, open_settings, provide_fields, set_active_vault,
};
use ui::{ThemeContext, ThemeFont, title_bar_area, window_edges, window_frame};

use crate::{
    actions::{
        self, CloseTab, CloseVault, CloseWindow, CreateVault, LocateVault, MinimizeWindow,
        NewWindow, OpenHelp, OpenRecentVault, OpenSettings, OpenVault as OpenVaultAction, Quit,
        ShowShortcuts, ToggleFullScreen, ZoomWindow,
    },
    app_link,
    app_state::{AppState, AppStore, WindowPlace, WindowState},
    file_tree::{self, FileTree},
    item::ItemKinds,
    look, material,
    note_status::NoteStatus,
    note_view::note_kind,
    open_vault::{LoadedVault, OpenVault},
    outside,
    outside_view::OutsideView,
    panel::PanelKinds,
    picker,
    registry::IdTaken,
    session::Session,
    start_page::StartPage,
    status_bar::StatusItemKinds,
    vault_list::{self, ask_where},
    vault_search::VaultSearch,
    vim_commands,
    workspace_view::top_bar::TOP_BAR_HEIGHT,
    workspace_view::{FileMover, Workspace},
};

/// The title of a window without a vault.
const NAME: &str = "Pitaya";

/// The root of a window. It shows a vault, or the [`StartPage`].
pub struct Shell {
    content: Content,
    /// The folder of the vault that shows or is on its way.
    root: Option<PathBuf>,
    is_closing: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 4],
}

enum Content {
    Start {
        failure: Option<SharedString>,
        /// Made when the window first shows it, because most windows open a vault right away.
        page: Option<AnyView>,
    },
    Opening {
        _task: Task<()>,
    },
    Open {
        workspace: Entity<Workspace>,
        _look: [Subscription; 2],
    },
}

/// The windows of the last time, while the vault is asked whether they should come back.
struct Restoring(#[expect(dead_code, reason = "keeps the task")] Task<()>);

impl Global for Restoring {}

/// The settings that the windows act on. The others have no control.
const FIELDS: [Field; 24] = [
    Field::OpenLastVault,
    Field::ExcludedFiles,
    Field::HiddenFiles,
    Field::Theme,
    Field::ColorScheme,
    Field::AccentColor,
    Field::InterfaceFont,
    Field::InterfaceFontSize,
    Field::NativeWindowEffects,
    Field::WorkspaceMode,
    Field::SidebarViewMenu,
    Field::EditorFont,
    Field::HeadingFont,
    Field::EditorFontSize,
    Field::TabSize,
    Field::UseSpaces,
    Field::TextWidth,
    Field::WordWrap,
    Field::LineNumbers,
    Field::Folding,
    Field::FormattingToolbar,
    Field::ImageStorage,
    Field::ImageFolder,
    Field::VimMode,
];

const HELP_PAGE: &str = "https://docs.pitaya.software";

/// Changes the window that the user works in, which can be the one of the settings too.
fn in_active_window(cx: &mut App, change: fn(&Window)) {
    cx.defer(move |cx| {
        let window = cx.active_window();
        let changed = window.map(|window| window.update(cx, |_, window, _| change(window)));
        if let Some(Err(error)) = changed {
            log::warn!("the window could not be changed: {error:#}");
        }
    });
}

/// Registers the commands and what they do outside of a window. Call it once, after `ui::init` and
/// `settings_ui::init`.
pub fn init(store: AppStore, cx: &mut App) {
    look::init(cx);
    look::follow_device(cx);
    picker::bind_keys(cx);
    file_tree::bind_keys(cx);
    emoji_picker::init(cx);
    markdown_ui::bind_bar_keys(cx);
    cx.set_global(store);
    if let Err(error) = register(cx) {
        log::error!("the app is not complete: {error}");
    }
    provide_fields(FIELDS, cx);
    vim_commands::init(cx);
    vault_list::follow(cx);
    cx.on_action(|_: &OpenSettings, cx| cx.defer(|cx| open_settings(None, cx)));
    cx.on_action(|_: &ShowShortcuts, cx| {
        cx.defer(|cx| open_settings(Some(Page::Hotkeys.id()), cx));
    });
    cx.on_action(|_: &OpenHelp, cx| cx.open_url(HELP_PAGE));
    cx.on_action(|_: &MinimizeWindow, cx| in_active_window(cx, Window::minimize_window));
    cx.on_action(|_: &ZoomWindow, cx| in_active_window(cx, Window::zoom_window));
    cx.on_action(|_: &ToggleFullScreen, cx| in_active_window(cx, Window::toggle_fullscreen));
    cx.on_action(|_: &NewWindow, cx| Shell::open_window(None, None, cx));
    // The window that the key was pressed in is not reachable before its own update ends.
    cx.on_action(|_: &Quit, cx| cx.defer(|cx| quit(cx).detach()));
    cx.on_action(|_: &OpenVaultAction, cx| choose_vault(cx));
    cx.on_action(|_: &CreateVault, cx| {
        if !create_vault(cx) {
            ask_for_new_folder(cx);
        }
    });
    cx.on_action(|OpenRecentVault(path): &OpenRecentVault, cx| {
        let path = path.clone();
        cx.defer(|cx| open_vault(path, None, cx));
    });
    cx.on_app_quit(|cx| {
        cx.set_global(Quitting(true));
        save_last(cx);
        AppStore::finish(cx)
    })
    .detach();
}

fn register(cx: &mut App) -> Result<(), IdTaken> {
    ItemKinds::add(note_kind(), cx)?;
    ItemKinds::add(OutsideView::kind(), cx)?;
    PanelKinds::add(FileTree::kind(), cx)?;
    PanelKinds::add(VaultSearch::kind(), cx)?;
    StatusItemKinds::add(NoteStatus::kind(), cx)?;
    actions::register(cx)
}

/// Opens the windows of the last time, or the latest vault. Opens a window to choose a vault when
/// there is none, or when the latest one says that it should not open by itself.
pub fn restore_windows(cx: &mut App) {
    let state = AppStore::state(cx).clone();
    let latest = state.vaults.first().map(|vault| vault.path.clone());
    let should_open = cx.background_spawn(async move {
        let settings = VaultSettings::peek(&latest?);
        let settings = settings.inspect_err(|error| log::error!("{error}"));
        Some(settings.unwrap_or_default().general.auto_open_last_vault)
    });
    let restoring = cx.spawn(async move |cx| {
        let should_open = should_open.await;
        cx.update(|cx| restore(state, should_open.unwrap_or_default(), cx));
    });
    cx.set_global(Restoring(restoring));
}

fn restore(state: AppState, should_open: bool, cx: &mut App) {
    if !should_open && !outside::has_waiting_texts(cx) {
        return Shell::open_window(None, None, cx);
    }
    if state.windows.is_empty() {
        let latest = state.vaults.first().map(|vault| vault.path.clone());
        return Shell::open_window(latest, None, cx);
    }
    for window in state.windows {
        Shell::open_window(Some(window.vault), window.place, cx);
    }
}

/// Whether windows are not on their way. It is false while the app starts and from
/// [`reopen_windows`] until the first window is there.
#[derive(Default)]
struct CanReopen(bool);

impl Global for CanReopen {}

/// Opens the windows of the last time again after all were closed. Asking again while they open
/// does nothing.
pub fn reopen_windows(cx: &mut App) {
    if std::mem::take(&mut cx.default_global::<CanReopen>().0) {
        restore_windows(cx);
    }
}

/// Opens the latest vault when none is open or on its way, whatever its settings say. Without a
/// window, those of the last time come back. Returns false when there is no vault to open.
pub(crate) fn open_latest_vault(cx: &mut App) -> bool {
    let shells = shells(cx);
    if shells.is_empty() {
        let is_restoring = cx.has_global::<Restoring>();
        if std::mem::take(&mut cx.default_global::<CanReopen>().0) || !is_restoring {
            restore_windows(cx);
        }
        return true;
    }
    let is_free = |shell: &WindowHandle<Shell>| {
        let shell = shell.read(cx);
        shell.is_ok_and(Shell::is_free)
    };
    if !shells.iter().all(is_free) {
        return true;
    }
    let latest = AppStore::state(cx).vaults.first();
    let Some(latest) = latest.map(|vault| vault.path.clone()) else {
        return false;
    };
    open_vault(latest, shells.first().copied(), cx);
    true
}

/// Brings the app to the front: one of its windows, or those of the last time when all are closed.
pub fn show_app(cx: &mut App) {
    let window = cx.active_window().or_else(|| cx.windows().first().copied());
    let Some(window) = window else {
        return reopen_windows(cx);
    };
    if let Err(error) = window.update(cx, |_, window, _| window.activate_window()) {
        log::error!("a window could not come to the front: {error:#}");
    }
}

pub(crate) fn shells(cx: &App) -> Vec<WindowHandle<Shell>> {
    let windows = cx.windows().into_iter();
    windows.filter_map(|window| window.downcast()).collect()
}

/// Shows a vault: in its window when it is open, in `window` when that is free, or in a new one.
pub fn open_vault(root: PathBuf, window: Option<WindowHandle<Shell>>, cx: &mut App) {
    if show_open_vault(&real_folder(&root), cx) {
        return;
    }
    let free = window.or_else(|| {
        let active = cx.active_window()?.downcast::<Shell>()?;
        let is_free = active.read(cx).ok()?.is_free();
        is_free.then_some(active)
    });
    let opened = free.map(|free| {
        free.update(cx, |shell, window, cx| {
            shell.open(root.clone(), window, cx);
        })
    });
    if !matches!(opened, Some(Ok(()))) {
        Shell::open_window(Some(root), None, cx);
    }
}

fn real_folder(root: &Path) -> PathBuf {
    dunce::canonicalize(root).unwrap_or_else(|_| root.to_owned())
}

/// Brings the window of a vault to the front, when the vault is open.
fn show_open_vault(root: &Path, cx: &mut App) -> bool {
    shells(cx).into_iter().any(|shell| {
        let shown = shell.update(cx, |shell, window, _| {
            let is_open = shell.root.as_deref() == Some(root);
            if is_open {
                window.activate_window();
            }
            is_open
        });
        shown.unwrap_or_default()
    })
}

/// Closes the vault of a window and opens another one there. A vault that has a window of its own is
/// only shown, because this window would have nothing to show then.
fn switch_vault(root: PathBuf, shell: WindowHandle<Shell>, cx: &mut App) {
    if show_open_vault(&real_folder(&root), cx) {
        return;
    }
    let closing = shell.update(cx, |shell, window, cx| {
        shell.close_vault(Some(root), window, cx);
    });
    if let Err(error) = closing {
        log::error!("a window could not switch to another vault: {error:#}");
    }
}

pub(crate) fn choose_vault(cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr!("Open Vault").into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = chosen.await
            && let Some(path) = paths.into_iter().next()
        {
            cx.update(|cx| open_vault(path, None, cx));
        }
    })
    .detach();
}

pub(crate) fn ask_for_new_folder(cx: &mut App) {
    let parent = AppStore::state(cx)
        .vaults
        .first()
        .and_then(|vault| vault.path.parent().map(Path::to_owned))
        .or_else(std::env::home_dir)
        .unwrap_or_default();
    let chosen = cx.prompt_for_new_path(&parent, Some(tr!("My Notes").as_str()));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(path))) = chosen.await else {
            return;
        };
        let folder = path.clone();
        let created = cx
            .background_spawn(async move { std::fs::create_dir_all(folder) })
            .await;
        match created {
            Ok(()) => cx.update(|cx| open_vault(path, None, cx)),
            Err(error) => log::error!("could not create {}: {error}", path.display()),
        }
    })
    .detach();
}

/// Saves everything in every window, and ends the app when nothing is left to decide. Returns false
/// when the app stays. It needs every window, so call it outside of the update of one.
pub fn quit(cx: &mut App) -> Task<bool> {
    cx.set_global(Quitting(true));
    let saving = save_and_quit(cx);
    cx.spawn(async move |cx| {
        let quits = saving.await;
        if !quits {
            cx.update(|cx| cx.set_global(Quitting(false)));
        }
        quits
    })
}

#[derive(Default)]
struct Quitting(bool);

impl Global for Quitting {}

/// Whether the app is ending, so that it can open nothing any more. It can still turn out to stay.
pub fn is_quitting(cx: &App) -> bool {
    cx.try_global::<Quitting>()
        .is_some_and(|quitting| quitting.0)
}

fn save_and_quit(cx: &mut App) -> Task<bool> {
    let shells = shells(cx).into_iter();
    let closing: Vec<_> = shells
        .map(|shell| shell.update(cx, |shell, window, cx| shell.prepare_to_close(window, cx)))
        .collect();
    cx.spawn(async move |cx| {
        for closing in closing {
            match closing {
                Ok(closing) => {
                    if !closing.await {
                        return false;
                    }
                }
                Err(error) => {
                    log::error!("a window could not save its notes: {error:#}");
                    return false;
                }
            }
        }
        cx.update(AppStore::finish).await;
        cx.update(|cx| cx.quit());
        true
    })
}

/// The system ends the app and does not wait, so what is left is written before this returns.
fn save_last(cx: &mut App) {
    for shell in shells(cx) {
        let writes = shell.read_with(cx, |shell, cx| {
            let workspace = shell.workspace()?;
            Some(workspace.read(cx).vault().read(cx).last_writes(cx))
        });
        for write in writes.ok().flatten().into_iter().flatten() {
            write.run();
        }
    }
}

/// Closes the vault of this window and opens another one in its place.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub(crate) struct SwitchHere(pub PathBuf);

/// How long the background work of a vault that was just closed may need to let go of it.
const CLOSING: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(20);

fn load(root: PathBuf, cx: &App) -> Task<Result<(LoadedVault, Session), vault::Error>> {
    let executor = cx.background_executor().clone();
    let held_texts = AppStore::held_texts(cx);
    let interrupted = cx.try_global::<FileMover>().map(|mover| mover.interrupted);
    cx.background_spawn(async move {
        let mut waited = Duration::ZERO;
        let loaded = loop {
            match LoadedVault::open(&root) {
                Err(vault::Error::AlreadyOpen(_)) if waited < CLOSING => {
                    executor.timer(LOOK_AGAIN).await;
                    waited += LOOK_AGAIN;
                }
                loaded => break loaded?,
            }
        };
        let loaded = loaded.hold_texts_in(&held_texts);
        let mut session = Session::read(loaded.vault());
        let moves = interrupted.map(|moves| moves(loaded.vault()));
        for (from, to) in moves.into_iter().flatten() {
            session.follow_move(&from, &to, loaded.vault());
        }
        Ok((loaded, session))
    })
}

/// The space before the buttons of the system.
const TRAFFIC_LIGHTS_LEFT: Pixels = px(14.);

impl Shell {
    /// Opens a window for a vault, or one to choose a vault in.
    pub fn open_window(vault: Option<PathBuf>, place: Option<WindowPlace>, cx: &mut App) {
        let bounds = place.map_or_else(
            || WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(840.)), cx)),
            WindowBounds::from,
        );
        let middle = TOP_BAR_HEIGHT / 2.;
        let options = WindowOptions {
            window_bounds: Some(bounds),
            window_background: material::window_background(cx),
            window_min_size: Some(size(px(480.), px(320.))),
            titlebar: Some(TitlebarOptions {
                title: Some(NAME.into()),
                appears_transparent: true,
                traffic_light_position: Some(point(TRAFFIC_LIGHTS_LEFT, middle)),
            }),
            app_id: Some(ui::app_id(cx).to_owned()),
            // Otherwise macOS moves the window when the user drags a tab.
            app_owns_titlebar_drag: true,
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            native_ui::center_window_buttons(TRAFFIC_LIGHTS_LEFT, middle, window);
            cx.new(|cx| {
                let mut shell = Self::new(window, cx);
                if let Some(vault) = vault {
                    shell.open(vault, window, cx);
                }
                shell
            })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                log::error!("could not open a window: {error:#}");
                cx.update(|cx| cx.set_global(CanReopen(true)));
            }
        })
        .detach();
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| {
                this.close(window, cx);
                false
            })
            .unwrap_or(true)
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.set_global(CanReopen(true));
        app_link::open_waiting(cx);
        outside::ask_waiting(cx);
        // By then the window has its vault, when it is made for one.
        cx.defer(outside::find_vault_for_texts);
        let this = Self {
            content: Content::Start {
                failure: None,
                page: None,
            },
            root: None,
            is_closing: false,
            focus,
            _subscriptions: [
                cx.observe_window_appearance(window, |this, window, cx| {
                    this.follow_look(window, cx);
                }),
                cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.become_active(window, cx);
                    }
                }),
                cx.observe_window_bounds(window, |_, _, cx| remember_windows(cx)),
                cx.on_release(|_, cx| remember_windows(cx)),
            ],
        };
        this.follow_look(window, cx);
        this
    }

    pub fn workspace(&self) -> Option<&Entity<Workspace>> {
        match &self.content {
            Content::Open { workspace, .. } => Some(workspace),
            _ => None,
        }
    }

    pub(crate) fn root(&self) -> Option<&PathBuf> {
        self.root.as_ref()
    }

    /// Whether the window shows no vault and none is on its way.
    pub fn is_free(&self) -> bool {
        self.root.is_none()
    }

    /// Reads a vault in the background and shows it.
    pub fn open(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.root = Some(real_folder(&root));
        let loaded = load(root.clone(), cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let loaded = loaded.await;
            this.update_in(cx, |this, window, cx| match loaded {
                Ok((loaded, session)) => this.show(root, loaded, session, window, cx),
                Err(error) => {
                    log::error!("could not open {}: {error}", root.display());
                    if let Some(root) = this.root.take() {
                        outside::forget_wanted(&root, cx);
                    }
                    this.content = Content::Start {
                        failure: Some(error.to_string().into()),
                        page: None,
                    };
                    remember_windows(cx);
                    cx.defer(outside::say_that_texts_wait);
                    cx.notify();
                }
            })
            .ok();
        });
        self.content = Content::Opening { _task: task };
        cx.notify();
    }

    fn show(
        &mut self,
        root: PathBuf,
        loaded: LoadedVault,
        session: Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = loaded.id().map(str::to_owned);
        AppStore::remember_vault(loaded.vault().location(), id, &root, cx);
        let vault = cx.new(|cx| OpenVault::new(loaded, cx));
        let config = vault.read(cx).config().clone();
        let settings = config.read(cx).settings.clone();
        let look = [
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.follow_look(window, cx);
            }),
            cx.observe_in(&config, window, |this, _, window, cx| {
                this.follow_look(window, cx);
            }),
        ];
        if window.is_window_active() || active_vault(cx).is_none() {
            activate(Some(&config), window, cx);
        }
        let workspace = cx.new(|cx| Workspace::new(vault, session, window, cx));
        self.content = Content::Open {
            workspace,
            _look: look,
        };
        remember_windows(cx);
        cx.defer(outside::show_wanted);
        cx.notify();
    }

    fn config(&self, cx: &App) -> Option<Entity<VaultConfig>> {
        let vault = self.workspace()?.read(cx).vault().read(cx);
        Some(vault.config().clone())
    }

    fn become_active(&self, window: &Window, cx: &mut Context<Self>) {
        activate(self.config(cx).as_ref(), window, cx);
    }

    /// Applies what changed when the look of the app comes from this window.
    fn follow_look(&self, window: &Window, cx: &mut Context<Self>) {
        let config = self.config(cx);
        if active_vault(cx) == config {
            look::apply(config.as_ref(), window.appearance(), cx);
        }
    }

    /// Saves everything and closes the window. When a note cannot be saved, the user decides.
    /// Only macOS keeps an app without windows, so elsewhere the last one ends the app.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.platform_info().is_mac() && shells(cx).len() == 1 {
            return self.close_last(cx);
        }
        self.leave(false, window, cx, |_, window, _| window.remove_window());
    }

    /// Ends the app with this window still there, so that everything in it gets to write its last
    /// changes.
    fn close_last(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.is_closing, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            if !cx.update(quit).await {
                this.update(cx, |this, _| this.is_closing = false).ok();
            }
        })
        .detach();
    }

    /// Saves everything and shows another vault in this window, or lets the user choose one.
    fn close_vault(&mut self, next: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_vault(next, None, window, cx);
    }

    /// Asks where the folder of this vault is now, and goes on there.
    fn locate_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(workspace)) = (self.root.clone(), self.workspace().cloned()) else {
            return;
        };
        let located = ask_where(&root, cx);
        cx.spawn_in(window, async move |this, cx| {
            let located = located.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(Ok(folder)) = located {
                    return this.replace_vault(Some(folder), Some(root), window, cx);
                }
                workspace.update(cx, |workspace, cx| {
                    if let Some(Err(error)) = located {
                        workspace.report(tr!("That folder was not opened"), &error, cx);
                    }
                    if workspace.vault().read(cx).is_lost() {
                        workspace.show_lost(cx);
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    /// `moved_from` is where the next vault was, when that is the one of this window.
    fn replace_vault(
        &mut self,
        next: Option<PathBuf>,
        moved_from: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        self.leave(moved_from.is_some(), window, cx, move |_, window, cx| {
            let changed = this.update(cx, |this, cx| {
                this.is_closing = false;
                this.root = None;
                this.content = Content::Start {
                    failure: None,
                    page: None,
                };
                window.focus(&this.focus, cx);
                window.set_window_title(NAME);
                this.become_active(window, cx);
                remember_windows(cx);
                cx.notify();
            });
            if changed.is_ok()
                && let Some(next) = next
            {
                if let Some(old) = moved_from {
                    AppStore::move_vault(&old, &next, cx);
                }
                let window = window.window_handle().downcast();
                cx.defer(move |cx| open_vault(next, window, cx));
            }
        });
    }

    fn leave(
        &mut self,
        comes_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(gpui::AnyView, &mut Window, &mut App) + 'static,
    ) {
        if std::mem::replace(&mut self.is_closing, true) {
            return;
        }
        let ready = match self.workspace().cloned() {
            Some(workspace) => workspace.update(cx, |workspace, cx| {
                workspace.leave_vault(comes_back, window, cx)
            }),
            None => Task::ready(true),
        };
        cx.spawn_in(window, async move |this, cx| {
            let ready = ready.await;
            if ready {
                // `this.update_in` would hold the shell until after the entities of the window are
                // released, and the vault would stay locked until the next event.
                cx.window_handle().update(cx, then).ok();
            } else {
                this.update(cx, |this, _| this.is_closing = false).ok();
            }
        })
        .detach();
    }

    fn prepare_to_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        match self.workspace().cloned() {
            Some(workspace) => {
                workspace.update(cx, |workspace, cx| workspace.prepare_to_close(window, cx))
            }
            None => Task::ready(true),
        }
    }
}

/// Gives the app the settings of the vault in this window. The theme and the shortcuts are the same
/// for all windows, so the one that the user worked in last decides.
fn activate(config: Option<&Entity<VaultConfig>>, window: &Window, cx: &mut App) {
    set_active_vault(config.map(|config| (config, window.window_handle())), cx);
    look::apply(config, window.appearance(), cx);
}

/// Notes which windows show which vault, for the next start. It waits for the end of the update,
/// because a window cannot be read while it is being updated.
fn remember_windows(cx: &mut App) {
    cx.defer(|cx| {
        let mut windows = Vec::new();
        for shell in shells(cx) {
            let state = shell.update(cx, |shell, window, _| {
                Some(WindowState {
                    vault: shell.root.clone()?,
                    place: Some(window.window_bounds().into()),
                })
            });
            match state {
                Ok(state) => windows.extend(state),
                Err(error) => return log::error!("a window could not be remembered: {error:#}"),
            }
        }
        AppStore::update(cx, |state| state.windows = windows);
    });
}

impl Focusable for Shell {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.workspace().map_or_else(
            || self.focus.clone(),
            |workspace| workspace.focus_handle(cx),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Content::Start { failure, page } = &mut self.content
            && page.is_none()
        {
            *page = StartPage::open(failure.take(), window, cx);
        }
        let theme = cx.theme();
        let is_open = self.workspace().is_some();
        let content = match &self.content {
            Content::Start { page, .. } => {
                div().size_full().children(page.clone()).into_any_element()
            }
            Content::Opening { .. } => div().size_full().into_any_element(),
            Content::Open { workspace, .. } => workspace.clone().into_any_element(),
        };
        let content = div()
            .when(!is_open, |shell| shell.track_focus(&self.focus))
            .size_full()
            .bg(look::page_color(cx))
            .theme_font(&theme.fonts.ui)
            .font_weight(theme.fonts.ui_weight)
            .line_height(theme.fonts.ui_line_height)
            .text_size(theme.metrics.font_size)
            .text_color(theme.colors.text)
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| this.close(window, cx)))
            // The workspace has tabs to close first.
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close(window, cx)))
            .when(is_open, |shell| {
                shell
                    .on_action(cx.listener(|this, _: &CloseVault, window, cx| {
                        this.close_vault(None, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &LocateVault, window, cx| {
                        this.locate_vault(window, cx);
                    }))
                    .on_action(cx.listener(|_, SwitchHere(path): &SwitchHere, window, cx| {
                        let path = path.clone();
                        if let Some(shell) = window.window_handle().downcast() {
                            cx.defer(move |cx| switch_vault(path, shell, cx));
                        }
                    }))
            })
            .children((!is_open).then(|| {
                title_bar_area()
                    .absolute()
                    .top_0()
                    .w_full()
                    .h(TOP_BAR_HEIGHT)
            }))
            .child(content);
        let title = self.root.as_deref().and_then(Path::file_name);
        let title = title.map_or(NAME.into(), |name| name.to_string_lossy().into_owned());
        let this = cx.weak_entity();
        let close = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.close(window, cx)).ok();
        };
        ui::set_rem_size(window, cx);
        if is_open {
            window_edges(content, window, cx)
        } else {
            window_frame(title, content, close, window, cx)
        }
    }
}
