use std::{
    ops::Range,
    rc::Rc,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use css::{ColorScheme, Environment, Stylesheet};
use dom_view::{DomView, LayoutChanged, PluginDocument, Resources, application_sheets};
use editor::{BufferEvent, Editor, EditorEvent};
use futures::{FutureExt, future};
use gpui::{
    AnyWindowHandle, App, AppContext, Context, Entity, EntityId, Global, Subscription, Task,
    WeakEntity, Window,
};
use indexmap::IndexMap;
use live_index::LiveIndex;
use notes_index::Bookmarks;
use plugin_host::{
    Bookmark, ConsoleLevel, Contents, DomEvent, EditorCommand, EditorEdit, FileTimes, FormFactor,
    HostError, HostEvent, HostResult, LayoutBox, Limits, Manifest, MenuKind, OpenTarget,
    OperatingSystem, Platform, Plugin, PluginError, PluginEvent, PluginId, PluginKind, PluginSpec,
    PreviewSection, Processor, Reply, SectionInfo, StatusSide, VaultPath, Viewport, WorkspaceState,
    WriteMode, dom::NodeId,
};
use property_ui::VaultProperties;
use rustc_hash::FxHashMap;
use settings_ui::{DeviceConfig, VaultConfig};
use ui::{ThemeContext, Toast, ToastId, ToastKind};
use vault::VaultEvent;
use workspace::{HeldError, OpenVault, OpenVaultEvent, Workspace};

use crate::{
    app_host::{AppHost, Look, Message, Shared, plugin_bookmarks},
    blocks::PluginBlocks,
    callouts::DeclaredCallout,
    contributions::{Contributions, List, view_id},
    files::{failure, plugin_path, vault_change},
    installed::{self, BlockedPlugins, Installed, granted},
    leaves::{LeafId, OpenLeaf, edge},
    marks::read_styles,
    menu::DeclaredItem,
    page::PagePlace,
    plugin_settings,
    property_types::{DeclaredType, property_types},
    resources::PluginResources,
    secrets::SecretKeeper,
    shown_text::{self, ShownText},
    wording::{shown_name, shown_reason},
};

/// The version of Obsidian's API that plugins compare against.
const OBSIDIAN_VERSION: &str = "1.13.0";

/// What a plugin is made of.
pub struct PluginPackage {
    pub kind: PluginKind,
    pub manifest: Manifest,
    /// The text of `main.js`.
    pub source: String,
    /// The text of `styles.css`.
    pub styles: Option<String>,
    /// Where it is installed. The plugin keeps its settings there.
    pub folder: vault::VaultPath,
}

/// How a plugin that is turned on does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginState {
    Starting,
    Running,
    /// It does not run any more. The text says why.
    Failed(String),
}

/// A plugin that shows texts of notes in its own way.
#[derive(Clone)]
pub(crate) struct TextWriter {
    /// Names the rules that it has now.
    pub rules: u32,
    pub plugin: Arc<Plugin>,
    pub styles: Option<Arc<Stylesheet>>,
}

/// How often a plugin may wait for a frame. One that measures in a long loop goes on without.
#[derive(Default)]
struct FrameBudget {
    since: Option<Instant>,
    taken: u32,
}

impl FrameBudget {
    const PERIOD: Duration = Duration::from_secs(1);
    const FRAMES: u32 = 6;

    fn take(&mut self, now: Instant) -> bool {
        if self.since.is_none_or(|since| now - since > Self::PERIOD) {
            *self = Self {
                since: Some(now),
                taken: 0,
            };
        }
        self.taken += 1;
        self.taken <= Self::FRAMES
    }
}

pub(crate) struct RunningPlugin {
    pub(crate) run: u32,
    name: String,
    pub(crate) state: PluginState,
    /// `None` after it failed.
    pub(crate) plugin: Option<Arc<Plugin>>,
    pub(crate) document: Entity<PluginDocument>,
    pub(crate) resources: Rc<dyn Resources>,
    pub(crate) contributions: Contributions,
    pub(crate) leaves: Vec<OpenLeaf>,
    /// The dialogs in the document.
    pub(crate) modals: Vec<NodeId>,
    /// Whether something else is on its page.
    pub(crate) has_page: bool,
    /// The size of the window that its page is in.
    viewport: Viewport,
    /// The types of the views that tabs asked for.
    pub(crate) awaited: Vec<String>,
    /// The page of the settings window that shows its settings.
    pub(crate) settings_page: Option<EntityId>,
    /// Whether the plugin wants to know when its elements move.
    observes_layout: bool,
    /// Whether the plugin changed its elements after the last frame that it waited for.
    has_undrawn: bool,
    frames: FrameBudget,
    suggests: bool,
    adds_to_file_menu: bool,
    adds_to_editor_menu: bool,
    pub(crate) status_items: Vec<(NodeId, StatusSide)>,
    /// What the plugin declares for the menus of files and notes.
    menu_items: Vec<DeclaredItem>,
    callouts: Vec<DeclaredCallout>,
    styles: Option<Arc<Stylesheet>>,
    property_types: Vec<DeclaredType>,
    /// The last message about a command that failed.
    failure: Option<ToastId>,
    folds: bool,
    /// Names the rules that the plugin has for texts now, while any is on.
    text_rules: Option<u32>,
    processors: Vec<Processor>,
    views: Vec<WeakEntity<DomView>>,
    start: Task<()>,
}

/// The plugins that are turned on in an open vault.
pub struct Plugins {
    vault: WeakEntity<OpenVault>,
    pub(crate) workspace: Option<(WeakEntity<Workspace>, AnyWindowHandle)>,
    /// Held by the plugin whose file the app renames.
    renames: Arc<futures::lock::Mutex<()>>,
    pub(crate) active_file: Option<VaultPath>,
    /// The view of a plugin that is the active tab.
    pub(crate) focused_leaf: Option<(PluginId, LeafId)>,
    /// Plugins that opened a file and wait until it shows.
    opening: Vec<Reply<()>>,
    /// The editor of the active note.
    followed: Option<(EntityId, [Subscription; 2])>,
    pub(crate) open_menu: Option<Subscription>,
    shared: Arc<Shared>,
    /// The bookmarks that plugins know.
    bookmarks: Arc<Bookmarks>,
    running: IndexMap<PluginId, RunningPlugin>,
    /// The last end of each plugin that ran, which may still go on.
    ending: FxHashMap<PluginId, future::Shared<Task<()>>>,
    /// The notes that show a section of a plugin.
    sections: FxHashMap<u32, WeakEntity<PluginBlocks>>,
    next_id: u32,
    text_version: (Option<(EntityId, editor::Version)>, u64),
    pub(crate) installed: Installed,
    /// The size of the window of the vault.
    viewport: Viewport,
    _messages: Task<()>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) fn viewport_of(window: &Window) -> Viewport {
    let size = window.viewport_size();
    Viewport {
        width: size.width.into(),
        height: size.height.into(),
        pixel_ratio: window.scale_factor().into(),
    }
}

#[derive(Default)]
struct AllPlugins(FxHashMap<EntityId, Entity<Plugins>>);

impl Global for AllPlugins {}

impl Plugins {
    /// The plugins of the vault that the settings window is about.
    pub fn of_config(config: &Entity<VaultConfig>, cx: &App) -> Option<Entity<Self>> {
        let mut all = cx.try_global::<AllPlugins>()?.0.values();
        let found = all.find(|plugins| {
            let vault = plugins.read(cx).vault.upgrade();
            vault.is_some_and(|vault| vault.read(cx).config() == config)
        });
        found.cloned()
    }

    /// The plugins of an open vault. Everyone who asks gets the same ones.
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = vault.entity_id();
        if let Some(plugins) = cx.default_global::<AllPlugins>().0.get(&id) {
            return plugins.clone();
        }
        let plugins = cx.new(|cx| Self::new(vault, cx));
        cx.default_global::<AllPlugins>()
            .0
            .insert(id, plugins.clone());
        cx.observe_release(vault, move |_, cx| {
            cx.default_global::<AllPlugins>().0.remove(&id);
        })
        .detach();
        plugins
    }

    fn new(vault: &Entity<OpenVault>, cx: &mut Context<Self>) -> Self {
        let handle = vault.read(cx).vault().clone();
        let index = LiveIndex::of(vault, cx);
        let (sender, messages) = async_channel::unbounded();
        let shared = Arc::new(Shared::new(
            handle,
            cx.global::<SecretKeeper>().clone(),
            look(cx),
            sender,
            cx.background_executor().clone(),
        ));
        if let Some(snapshot) = index.read(cx).snapshot() {
            shared.set_index(snapshot.clone());
        }
        let follow = cx.spawn(async move |this, cx| {
            while let Ok(message) = messages.recv().await {
                if this
                    .update(cx, |this, cx| this.receive(message, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        let mut subscriptions = vec![
            cx.subscribe(vault, |this, vault, event, cx| {
                if let OpenVaultEvent::Vault(event) = event {
                    this.vault_changed(&vault, event, cx);
                }
            }),
            cx.observe(&index, |this, index, cx| {
                if let Some(snapshot) = index.read(cx).snapshot() {
                    this.shared.set_index(snapshot.clone());
                }
                this.follow_bookmarks(index.read(cx).bookmarks());
            }),
            ui::observe_theme(cx, Self::theme_changed),
            cx.observe_global::<BlockedPlugins>(|this, cx| {
                this.follow_switches(cx);
                cx.notify();
            }),
        ];
        subscriptions.push(cx.on_release(|this, cx| {
            for running in this.running.values_mut() {
                running.contributions.remove_all(cx);
            }
        }));
        subscriptions.push(cx.on_app_quit(|this, _| {
            this.shared.storage().save_all();
            this.installed.saving.clone()
        }));
        if cx.has_global::<DeviceConfig>() {
            let settings = DeviceConfig::store(cx).clone();
            subscriptions.push(cx.observe(&settings, |this, _, cx| this.follow_switches(cx)));
        }
        let mut this = Self {
            vault: vault.downgrade(),
            workspace: None,
            renames: Arc::default(),
            active_file: None,
            focused_leaf: None,
            opening: Vec::new(),
            followed: None,
            open_menu: None,
            shared,
            bookmarks: index.read(cx).bookmarks().clone(),
            running: IndexMap::new(),
            ending: FxHashMap::default(),
            sections: FxHashMap::default(),
            next_id: 0,
            text_version: (None, 0),
            installed: Installed::default(),
            viewport: Viewport {
                width: 1280.0,
                height: 800.0,
                pixel_ratio: 1.0,
            },
            _messages: follow,
            _subscriptions: subscriptions,
        };
        this.look_for_plugins(cx);
        this
    }

    pub fn vault_files(&self) -> &vault::Vault {
        self.shared.files().vault()
    }

    pub(crate) fn set_workspace(
        &mut self,
        workspace: &Entity<Workspace>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.workspace = Some((workspace.downgrade(), window.window_handle()));
        self.viewport = viewport_of(window);
        self._subscriptions
            .push(cx.observe(workspace, |this, workspace, cx| {
                this.follow_active_file(&workspace, cx);
                this.follow_editor(cx);
                this.answer_opened(cx);
            }));
    }

    /// A plugin edits a note as soon as it hears that the note is open, so it hears so only when
    /// the editor is there.
    fn answer_opened(&mut self, cx: &App) {
        let workspace = self.workspace.as_ref();
        let workspace = workspace.and_then(|(workspace, _)| workspace.upgrade());
        if workspace.is_some_and(|workspace| workspace.read(cx).pane().read(cx).is_loading()) {
            return;
        }
        for reply in self.opening.drain(..) {
            reply.send(Ok(()));
        }
    }

    /// Tells plugins what a person does in the active note, because they keep a copy of its text.
    fn follow_editor(&mut self, cx: &mut Context<Self>) {
        let editor = self.active_editor(cx).map(|(editor, _)| editor);
        let id = editor.as_ref().map(Entity::entity_id);
        if self.followed.as_ref().map(|(id, _)| *id) == id {
            return;
        }
        self.followed = editor.map(|editor| {
            let buffer = editor.read(cx).buffer().clone();
            let edits = cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), _| {
                this.broadcast(&HostEvent::EditorChanged { edited: true });
            });
            let selections = cx.subscribe(&editor, |this, _, event, _| {
                if matches!(event, EditorEvent::SelectionsChanged) {
                    this.broadcast(&HostEvent::EditorChanged { edited: false });
                }
            });
            (editor.entity_id(), [edits, selections])
        });
        self.broadcast(&HostEvent::EditorChanged { edited: false });
    }

    fn environment(&self, viewport: Viewport, cx: &App) -> Environment {
        Environment {
            viewport_width: viewport.width as f32,
            viewport_height: viewport.height as f32,
            color_scheme: if cx.theme().is_dark() {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            },
            font_size: 16.0,
        }
    }

    fn next_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// Starts a plugin with everything that it asks for. The caller has the user's consent.
    pub fn start(&mut self, package: PluginPackage, cx: &mut Context<Self>) {
        let PluginPackage {
            kind,
            manifest,
            source,
            styles,
            folder,
        } = package;
        let id = manifest.id.clone();
        self.stop(&id, cx);
        self.shared.files().set_home(id.clone(), folder);
        let run = self.next_id();
        let name = manifest.name.clone();
        let sheet = match kind {
            PluginKind::Pitaya => styles
                .as_deref()
                .map(|styles| read_styles(id.as_str(), styles)),
            PluginKind::Obsidian => None,
        };
        let granted = granted(kind, &manifest);
        let files = self.shared.files().clone();
        let resources = Rc::new(PluginResources::new(files, id.clone(), granted));
        let host = Arc::new(AppHost::new(self.shared.clone(), run));
        let spec = PluginSpec {
            kind,
            manifest,
            source,
            styles,
            granted,
            limits: Limits::default(),
            platform: self.platform(cx),
        };
        let plugin = Plugin::spawn(spec, host).map(Arc::new);
        let receiver = plugin.as_ref().map(Arc::downgrade).unwrap_or_default();
        let document = cx.new(|cx| {
            PluginDocument::new(move |event, _| send(&receiver, HostEvent::Dom(event)), cx)
        });
        let (sheets, environment) = (
            application_sheets(cx.theme()),
            self.environment(self.viewport, cx),
        );
        document.update(cx, |document, cx| {
            document.set_style_sheets(&sheets, environment, cx);
        });
        let (plugin, state, start) = match plugin {
            Ok(plugin) => {
                let start = Self::start_running(id.clone(), run, plugin.clone(), cx);
                (Some(plugin), PluginState::Starting, start)
            }
            Err(error) => (
                None,
                PluginState::Failed(error.to_string()),
                Task::ready(()),
            ),
        };
        self.running.insert(
            id,
            RunningPlugin {
                run,
                name,
                state,
                plugin,
                document,
                resources,
                contributions: Contributions::default(),
                leaves: Vec::new(),
                modals: Vec::new(),
                has_page: false,
                viewport: self.viewport,
                awaited: Vec::new(),
                settings_page: None,
                observes_layout: false,
                has_undrawn: false,
                frames: FrameBudget::default(),
                suggests: false,
                adds_to_file_menu: false,
                adds_to_editor_menu: false,
                status_items: Vec::new(),
                menu_items: Vec::new(),
                callouts: Vec::new(),
                styles: sheet,
                property_types: Vec::new(),
                failure: None,
                folds: false,
                text_rules: None,
                processors: Vec::new(),
                views: Vec::new(),
                start,
            },
        );
        cx.notify();
    }

    fn start_running(
        id: PluginId,
        run: u32,
        plugin: Arc<Plugin>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let started = async {
                plugin.load().wait().await?;
                plugin.enable().wait().await
            };
            let started: Result<(), PluginError> = started.await;
            this.update(cx, |this, cx| match started {
                Ok(()) => {
                    let path = this.active_file.clone();
                    plugin.send(HostEvent::ActiveFileChanged { path });
                    let is_opening = this.installed.opening.remove(&id);
                    plugin.send(HostEvent::LayoutReady { is_opening });
                    if let Some(running) = this.run_mut(&id, run) {
                        running.state = PluginState::Running;
                        cx.notify();
                    }
                }
                Err(error) => this.fail(&id, run, &error.to_string(), cx),
            })
            .ok();
        })
    }

    /// Turns a plugin off. It gets the time to end properly, but nobody waits for it.
    pub fn stop(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        drop(self.end(id, cx));
    }

    /// Stops a plugin. The task is over when its own code has ended, also when it was stopped before.
    pub(crate) fn end(
        &mut self,
        id: &PluginId,
        cx: &mut Context<Self>,
    ) -> future::Shared<Task<()>> {
        let earlier = self.ending.get(id).cloned();
        let earlier = earlier.unwrap_or_else(|| Task::ready(()).shared());
        let Some(mut running) = self.running.shift_remove(id) else {
            return earlier;
        };
        running.contributions.remove_all(cx);
        if !running.property_types.is_empty() {
            self.share_property_types(cx);
        }
        cx.notify();
        let Some(plugin) = running.plugin else {
            return earlier;
        };
        let ended = cx.background_spawn(async move {
            if let Err(error) = plugin.disable().wait().await {
                log::warn!("plugin {} did not end properly: {error}", plugin.id());
            }
            earlier.await;
        });
        let ended = ended.shared();
        cx.background_spawn(ended.clone()).detach();
        self.ending.insert(id.clone(), ended.clone());
        ended
    }

    pub fn state(&self, id: &PluginId) -> Option<&PluginState> {
        Some(&self.running.get(id)?.state)
    }

    /// The plugin's DOM, for its views.
    pub fn document(&self, id: &PluginId) -> Option<&Entity<PluginDocument>> {
        Some(&self.running.get(id)?.document)
    }

    /// Tells the plugins whose page is in a window how large it is.
    pub(crate) fn fit(&mut self, place: &PagePlace, viewport: Viewport, cx: &mut Context<Self>) {
        if *place == PagePlace::Workspace {
            self.viewport = viewport;
        }
        let environment = self.environment(viewport, cx);
        let sheets = application_sheets(cx.theme());
        let here = self.running.iter().filter(|(id, running)| {
            running.viewport != viewport && self.page_place(id, running, cx) == *place
        });
        let here: Vec<_> = here.map(|(id, _)| id.clone()).collect();
        for id in here {
            let Some(running) = self.running.get_mut(&id) else {
                continue;
            };
            running.viewport = viewport;
            running.document.update(cx, |document, cx| {
                document.set_style_sheets(&sheets, environment, cx);
            });
            if let Some(plugin) = &running.plugin {
                plugin.send(HostEvent::ViewportChanged(viewport));
            }
        }
    }

    pub(crate) fn all_running(&self) -> impl Iterator<Item = (&PluginId, &RunningPlugin)> {
        self.running.iter()
    }

    /// Whether a mouse button is down on something of the plugin.
    pub(crate) fn is_pressed(&self, id: &PluginId, cx: &App) -> bool {
        let views = self.running.get(id).into_iter().flat_map(|it| &it.views);
        let mut views = views.filter_map(WeakEntity::upgrade);
        views.any(|view| view.read(cx).is_pressed())
    }

    pub(crate) fn running(&self, id: &PluginId) -> Option<&RunningPlugin> {
        self.running.get(id)
    }

    pub(crate) fn running_mut(&mut self, id: &PluginId) -> Option<&mut RunningPlugin> {
        self.running.get_mut(id)
    }

    /// Stops a plugin and deletes what it kept on this device, for when its files are deleted too.
    pub fn forget(&mut self, id: &PluginId, cx: &mut Context<Self>) -> Task<HostResult<()>> {
        let ended = self.end(id, cx);
        let (shared, id) = (self.shared.clone(), id.clone());
        cx.background_spawn(async move {
            ended.await;
            shared.storage().delete(&id)
        })
    }

    pub(crate) fn run_mut(&mut self, id: &PluginId, run: u32) -> Option<&mut RunningPlugin> {
        self.running
            .get_mut(id)
            .filter(|running| running.run == run)
    }

    fn fail(&mut self, id: &PluginId, run: u32, reason: &str, cx: &mut Context<Self>) {
        let Some(running) = self.run_mut(id, run) else {
            return;
        };
        if matches!(running.state, PluginState::Failed(_)) {
            return;
        }
        log::warn!("plugin {id} failed: {reason}");
        running.state = PluginState::Failed(reason.to_owned());
        running.plugin = None;
        running.processors.clear();
        running.menu_items.clear();
        running.text_rules = None;
        running.leaves.clear();
        running.modals.clear();
        running.has_page = false;
        running.awaited.clear();
        running.contributions.remove_all(cx);
        running.start = Task::ready(());
        let had_types = !std::mem::take(&mut running.property_types).is_empty();
        let text = format!("{} stopped: {reason}", running.name);
        self.show_toast(Toast::new(ToastKind::Error, text), cx);
        if had_types {
            self.share_property_types(cx);
        }
        cx.notify();
    }

    /// Says that a command failed, in place of the last such message of the plugin.
    pub(crate) fn command_failed(
        &mut self,
        id: &PluginId,
        command: &str,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        let Some((workspace, _)) = &self.workspace else {
            return;
        };
        let last = self.running.get(id).and_then(|running| running.failure);
        let title = format!("{} failed", shown_name(command));
        let toast = Toast::new(ToastKind::Error, title).description(shown_reason(reason));
        let shown = workspace.update(cx, |workspace, cx| workspace.replace_toast(last, toast, cx));
        if let Some(running) = self.running.get_mut(id) {
            running.failure = shown.ok();
        }
    }

    pub(crate) fn show_toast(&self, toast: Toast, cx: &mut Context<Self>) {
        if let Some((workspace, _)) = &self.workspace {
            workspace
                .update(cx, |workspace, cx| workspace.show_toast(toast, cx))
                .ok();
        }
    }

    pub(crate) fn broadcast(&self, event: &HostEvent) {
        for plugin in self
            .running
            .values()
            .filter_map(|running| running.plugin.as_ref())
        {
            plugin.send(event.clone());
        }
    }

    fn receive(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Run(action) => action(self, cx),
            Message::Event(id, run, event) => self.follow(&id, run, event, cx),
        }
    }

    fn follow(&mut self, id: &PluginId, run: u32, event: PluginEvent, cx: &mut Context<Self>) {
        let Some(running) = self.run_mut(id, run) else {
            return;
        };
        match event {
            PluginEvent::DomChanged(mutations) => {
                running.has_undrawn = true;
                let applied = running
                    .document
                    .update(cx, |document, cx| document.apply(&mutations, cx));
                match applied {
                    Ok(_) => self.follow_page(id, run, cx),
                    Err(error) => self.fail(id, run, &error.to_string(), cx),
                }
            }
            PluginEvent::SuggestsAdded => running.suggests = true,
            PluginEvent::AddsToMenu(MenuKind::File) => running.adds_to_file_menu = true,
            PluginEvent::AddsToMenu(MenuKind::Editor) => running.adds_to_editor_menu = true,
            PluginEvent::ProcessorAdded(processor) => {
                running.processors.push(processor);
                cx.notify();
            }
            PluginEvent::ProcessorRemoved { id } => {
                running.processors.retain(|processor| processor.id != id);
                cx.notify();
            }
            PluginEvent::CommandAdded(command) => {
                let name = running.name.clone();
                running.contributions.add_command(id, &name, &command, cx);
            }
            PluginEvent::CommandRemoved { id } => {
                running.contributions.remove(List::Commands, &id, cx);
            }
            PluginEvent::ViewAdded { view_type } => {
                running.contributions.add_tabs(id, &view_type, cx);
            }
            PluginEvent::ViewRemoved { view_type } => {
                let kind = view_id(id, &view_type);
                running.contributions.remove(List::Tabs, &kind, cx);
            }
            PluginEvent::SettingTabAdded { name } => {
                running.contributions.add_settings(id, &name, cx);
            }
            PluginEvent::Contributed(added) => {
                let fields = added["settings"].as_object();
                if fields.is_some_and(|fields| !fields.is_empty()) {
                    let name = running.name.clone();
                    running.contributions.add_settings(id, &name, cx);
                }
                running.menu_items = DeclaredItem::all(&added["contextMenuItems"]);
                running.callouts = DeclaredCallout::all(&added["callouts"]);
                if !running.callouts.is_empty() {
                    cx.notify();
                }
                running.property_types = DeclaredType::all(&added["propertyTypes"]);
                if !running.property_types.is_empty() {
                    self.share_property_types(cx);
                }
            }
            PluginEvent::TextRulesChanged { are_on } => {
                let rules = are_on.then(|| self.next_id());
                if let Some(running) = self.run_mut(id, run) {
                    running.text_rules = rules;
                }
                cx.notify();
            }
            PluginEvent::SectionChanged { id: section } => {
                let blocks = self.sections.get(&section).cloned();
                let window = self.workspace.as_ref().map(|(_, window)| *window);
                if let Some((blocks, window)) = blocks.zip(window) {
                    cx.defer(move |cx| {
                        let changed = window.update(cx, |_, window, cx| {
                            blocks.update(cx, |blocks, cx| {
                                blocks.section_changed(section, window, cx);
                            })
                        });
                        if let Err(error) = changed.flatten() {
                            log::debug!("the note of a section is gone: {error}");
                        }
                    });
                }
            }
            PluginEvent::CommandFailed { name, reason } => {
                self.command_failed(id, &name, &reason, cx);
            }
            PluginEvent::FoldsAdded => {
                running.folds = true;
                cx.notify();
            }
            PluginEvent::LayoutObserved { is_observing } => running.observes_layout = is_observing,
            PluginEvent::MenuShown(menu) => self.show_menu(id, menu, cx),
            PluginEvent::StatusBarItemAdded { node, side } => {
                running.status_items.push((node, side));
                running.contributions.add_status_items(id, side, cx);
                cx.notify();
            }
            PluginEvent::RibbonIconAdded { title, node, .. } => {
                let name = running.name.clone();
                running
                    .contributions
                    .add_ribbon(id, &name, &title, node, cx);
            }
            PluginEvent::SettingsRequested => {
                let page = plugin_settings::page_id(id);
                cx.defer(move |cx| settings_ui::open_settings(Some(&page), cx));
            }
            PluginEvent::LeafOpened(leaf) => self.leaf_opened(id, run, leaf, cx),
            PluginEvent::LeafRevealed { id: leaf } => self.leaf_revealed(id, run, &leaf, cx),
            PluginEvent::LeafClosed { id: leaf } => self.leaf_closed(id, run, &leaf, cx),
            PluginEvent::NoticeShown { text, .. } => {
                self.show_toast(Toast::new(ToastKind::Info, text), cx);
            }
            PluginEvent::Stopped(reason) => self.fail(id, run, &reason.to_string(), cx),
            PluginEvent::Failed(failure) => log::warn!("plugin {id}: {failure}"),
            PluginEvent::MissingApi { name } => log::warn!("plugin {id} needs {name}"),
            PluginEvent::Console { level, text } => {
                let level = match level {
                    ConsoleLevel::Debug | ConsoleLevel::Info => log::Level::Debug,
                    ConsoleLevel::Warn | ConsoleLevel::Error => log::Level::Info,
                };
                log::log!(level, "plugin {id} says: {text}");
            }
            event => log::debug!("plugin {id} did something that does not show yet: {event:?}"),
        }
    }

    fn vault_changed(
        &mut self,
        vault: &Entity<OpenVault>,
        event: &VaultEvent,
        cx: &mut Context<Self>,
    ) {
        let (changes, snapshot) = match event {
            VaultEvent::Changed {
                changes, snapshot, ..
            } => (changes, snapshot),
            VaultEvent::ConfigChanged(paths) if installed::are_among_own(paths) => {
                return self.look_for_plugins(cx);
            }
            _ => return,
        };
        if self.running.is_empty() {
            return;
        }
        let mut notes = Vec::new();
        for change in changes {
            let path = match change {
                vault::Change::Added(entry)
                | vault::Change::Modified { entry, .. }
                | vault::Change::Removed(entry) => entry.path(),
                vault::Change::Renamed { to, .. } => to,
            };
            if path.is_markdown() {
                notes.extend(plugin_path(path));
            }
            if let Some(change) = vault_change(change, snapshot) {
                self.broadcast(&HostEvent::VaultChanged(change));
            }
        }
        let settled = LiveIndex::of(vault, cx).update(cx, |index, _| index.settled());
        cx.spawn(async move |this, cx| {
            let Ok(index) = settled.await else {
                return;
            };
            this.update(cx, |this, _| {
                this.shared.set_index(index);
                for path in notes {
                    this.broadcast(&HostEvent::MetadataChanged { path });
                }
            })
            .ok();
        })
        .detach();
    }

    fn follow_bookmarks(&mut self, bookmarks: &Arc<Bookmarks>) {
        if Arc::ptr_eq(&self.bookmarks, bookmarks) {
            return;
        }
        self.bookmarks = bookmarks.clone();
        self.broadcast(&HostEvent::BookmarksChanged {
            bookmarks: plugin_bookmarks(bookmarks),
        });
    }

    fn theme_changed(&mut self, cx: &mut Context<Self>) {
        let look = look(cx);
        for running in self.running.values() {
            let environment = self.environment(running.viewport, cx);
            running.document.update(cx, |document, cx| {
                document.set_style_sheets(&look.sheets, environment, cx);
            });
        }
        let event = HostEvent::ThemeChanged {
            name: look.name.clone(),
            dark_mode: cx.theme().is_dark(),
        };
        self.shared.set_look(look);
        self.broadcast(&event);
    }

    fn platform(&self, cx: &App) -> Platform {
        let vault = self.shared.files().vault();
        let name = vault.location().file_name().unwrap_or_default();
        Platform {
            os: if cfg!(target_os = "macos") {
                OperatingSystem::Macos
            } else if cfg!(windows) {
                OperatingSystem::Windows
            } else {
                OperatingSystem::Linux
            },
            form_factor: FormFactor::Desktop,
            language: "en".to_owned(),
            time_zone: jiff::tz::TimeZone::system()
                .iana_name()
                .unwrap_or("UTC")
                .to_owned(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            obsidian_version: OBSIDIAN_VERSION.to_owned(),
            vault_name: name.to_string_lossy().into_owned(),
            vault_path: Some(vault.location().to_owned()),
            dark_mode: cx.theme().is_dark(),
            viewport: self.viewport,
        }
    }
}

/// The sections of notes that plugins draw.
impl Plugins {
    pub(crate) fn has_processors(&self) -> bool {
        let mut running = self.running.values();
        running.any(|running| !running.processors.is_empty())
    }

    /// Ends when everything that plugins said until now has arrived. The answer to a call takes a
    /// shorter way than the changes of the document that belong to it.
    pub(crate) fn caught_up(&self) -> impl Future<Output = ()> + use<> {
        let (sender, arrived) = async_channel::bounded(1);
        let sent = self.shared.send(Message::Run(Box::new(move |_, _| {
            sender.try_send(()).ok();
        })));
        async move {
            if sent {
                arrived.recv().await.ok();
            }
        }
    }

    /// The plugins that process a block with this language, in the order in which they get it.
    pub(crate) fn processors_of(&self, language: Option<&str>) -> Vec<PluginId> {
        let mut found: Vec<_> = self
            .running
            .iter()
            .filter_map(|(id, running)| {
                let orders = running.processors.iter().filter_map(|processor| {
                    let applies = match &processor.language {
                        Some(own) => Some(own.as_str()) == language,
                        None => true,
                    };
                    applies.then_some(processor.sort_order)
                });
                Some((orders.min_by(f64::total_cmp)?, id))
            })
            .collect();
        found.sort_by(|(left, _), (right, _)| left.total_cmp(right));
        found.into_iter().map(|(_, id)| id.clone()).collect()
    }

    /// The plugins that may have something to suggest while a person types.
    pub(crate) fn suggesting(&self) -> Vec<(PluginId, Arc<Plugin>)> {
        self.plugins_where(|running| running.suggests)
    }

    /// The plugins that may have items for a context menu.
    pub(crate) fn adding_to(&self, menu: MenuKind) -> Vec<(PluginId, Arc<Plugin>)> {
        self.plugins_where(|running| match menu {
            MenuKind::File => running.adds_to_file_menu,
            MenuKind::Editor => running.adds_to_editor_menu,
        })
    }

    /// The items that plugins declare for a menu.
    pub(crate) fn declared_items(&self, location: &str) -> Vec<(PluginId, DeclaredItem)> {
        let running = self.running.iter();
        let items = running.flat_map(|(id, running)| {
            let items = running.menu_items.iter();
            items.map(move |item| (id.clone(), item.clone()))
        });
        items.filter(|(_, item)| item.is_in(location)).collect()
    }

    /// In the order of the ids, so that it is the same however the plugins started.
    pub(crate) fn declared_callouts(&self) -> Vec<DeclaredCallout> {
        let mut running: Vec<_> = self.running.iter().collect();
        running.sort_by_key(|(id, _)| id.as_str());
        let callouts = running.into_iter().flat_map(|(_, it)| &it.callouts);
        callouts.cloned().collect()
    }

    /// Gives the properties of the vault the types of the plugins that run now.
    fn share_property_types(&self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.upgrade() else {
            return;
        };
        let mut running: Vec<_> = self.running.iter().collect();
        running.sort_by_key(|(id, _)| id.as_str());
        let declared = running.into_iter().filter_map(|(_, running)| {
            let plugin = running.plugin.as_ref()?;
            Some((plugin, running.property_types.as_slice()))
        });
        let types = property_types(declared);
        VaultProperties::of(&vault, cx).update(cx, |properties, cx| {
            properties.set_types(types, cx);
        });
    }

    /// The plugins that fold notes, each with the number of its run.
    pub(crate) fn folding(&self) -> Vec<(u32, Arc<Plugin>)> {
        let running = self.running.values().filter(|running| running.folds);
        running
            .filter_map(|running| Some((running.run, running.plugin.clone()?)))
            .collect()
    }

    pub(crate) fn are_starting(&self) -> bool {
        let mut running = self.running.values();
        running.any(|running| running.state == PluginState::Starting)
    }

    /// Whether some plugin draws the code blocks in this language.
    pub fn draw_code(&self, language: &str) -> bool {
        let mut processors = self
            .running
            .values()
            .flat_map(|running| &running.processors);
        processors.any(|processor| processor.language.as_deref() == Some(language))
    }

    /// Whether some plugin changes what an exported file or a public page of a note shows.
    pub fn change_pages(&self) -> bool {
        let mut running = self.running.values();
        running.any(|running| running.text_rules.is_some() || !running.callouts.is_empty())
    }

    /// The plugins that show other texts in notes, each with the name of its rules.
    pub(crate) fn text_writers(&self) -> Vec<TextWriter> {
        let running = self.running.values();
        running
            .filter_map(|running| {
                Some(TextWriter {
                    rules: running.text_rules?,
                    plugin: running.plugin.clone()?,
                    styles: running.styles.clone(),
                })
            })
            .collect()
    }

    fn plugins_where(
        &self,
        matches: impl Fn(&RunningPlugin) -> bool,
    ) -> Vec<(PluginId, Arc<Plugin>)> {
        let running = self.running.iter().filter(|(_, running)| matches(running));
        running
            .filter_map(|(id, running)| Some((id.clone(), running.plugin.clone()?)))
            .collect()
    }

    /// Clicks an element that the app shows in its own way, such as an icon of the ribbon.
    pub(crate) fn click(&self, id: &PluginId, node: NodeId) {
        if let Some(plugin) = self.running.get(id).and_then(|it| it.plugin.as_ref()) {
            plugin.send(HostEvent::Dom(DomEvent::new("click", node)));
        }
    }

    /// Lets a plugin put one of its last suggestions into the active note.
    pub(crate) fn choose_suggestion(
        &self,
        id: &PluginId,
        index: usize,
        range: Range<usize>,
        cx: &Context<Self>,
    ) {
        let Some(plugin) = self.running.get(id).and_then(|it| it.plugin.as_ref()) else {
            return;
        };
        let chosen = plugin.choose_suggestion(index, range.start, range.end);
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = chosen.wait().await {
                log::warn!("{id} could not insert its suggestion: {error}");
                let text = format!("{id} could not insert its suggestion");
                this.update(cx, |this, cx| {
                    this.show_toast(Toast::new(ToastKind::Error, text), cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Sends a section to a plugin. It stays in the plugin's document until the answer's
    /// [`Section`] is dropped.
    pub(crate) fn render_section(
        &mut self,
        plugin: &PluginId,
        note: u32,
        path: VaultPath,
        html: String,
        blocks: WeakEntity<PluginBlocks>,
    ) -> Option<(Section, plugin_host::Call<plugin_host::RenderedSection>)> {
        let id = self.next_id();
        let running = self.running.get(plugin)?;
        let (handle, document) = (running.plugin.as_ref()?, running.document.clone());
        self.sections.retain(|_, blocks| blocks.upgrade().is_some());
        self.sections.insert(id, blocks);
        let call = handle.render_section(&PreviewSection {
            id,
            document: note,
            path,
            html,
        });
        let section = Section {
            id,
            document,
            plugin: Arc::downgrade(handle),
        };
        Some((section, call))
    }

    pub(crate) fn resources(&self, id: &PluginId) -> Option<Rc<dyn Resources>> {
        Some(self.running.get(id)?.resources.clone())
    }

    /// What plugins draw in the app now.
    pub fn shown_views(&self) -> impl Iterator<Item = Entity<DomView>> {
        let views = self.running.values().flat_map(|running| &running.views);
        views.filter_map(WeakEntity::upgrade)
    }

    pub(crate) fn note_id(&mut self) -> u32 {
        self.next_id()
    }

    pub(crate) fn shows(
        &mut self,
        plugin: &PluginId,
        view: &Entity<DomView>,
        cx: &mut Context<Self>,
    ) {
        let id = plugin.clone();
        cx.subscribe(view, move |this, _, _: &LayoutChanged, _| {
            if let Some(running) = this.running.get(&id)
                && running.observes_layout
                && let Some(plugin) = &running.plugin
            {
                plugin.send(HostEvent::LayoutChanged);
            }
        })
        .detach();
        if let Some(running) = self.running.get_mut(plugin) {
            running.views.retain(|view| view.upgrade().is_some());
            running.views.push(view.downgrade());
        }
    }
}

/// A section in the document of a plugin, for as long as this lives.
pub(crate) struct Section {
    pub(crate) id: u32,
    pub(crate) document: Entity<PluginDocument>,
    plugin: Weak<Plugin>,
}

impl Drop for Section {
    fn drop(&mut self) {
        if let Some(plugin) = self.plugin.upgrade() {
            drop(plugin.release_section(self.id));
        }
    }
}

/// What the threads of plugins ask for.
impl Plugins {
    fn active_editor(&self, cx: &App) -> Option<(Entity<Editor>, vault::VaultPath)> {
        let (workspace, _) = self.workspace.as_ref()?;
        let workspace = workspace.upgrade()?;
        let note = workspace.read(cx).pane().read(cx).active_note()?;
        let note = note.read(cx);
        let path = note.document().read(cx).path().clone();
        Some((note.editor().clone(), path))
    }

    pub(crate) fn shown_text(&mut self, cx: &Context<Self>) -> Option<ShownText> {
        let (editor, path) = self.active_editor(cx)?;
        let editor = editor.read(cx);
        let text = editor.buffer().read(cx).snapshot();
        let now = (editor.buffer().entity_id(), text.version());
        if self.text_version.0 != Some(now) {
            self.text_version = (Some(now), self.text_version.1 + 1);
        }
        Some(ShownText {
            path: plugin_path(&path),
            version: self.text_version.1,
            selections: editor.selections().clone(),
            text,
            is_focused: true,
        })
    }

    pub(crate) fn edit(
        &mut self,
        edit: &EditorEdit,
        cx: &mut Context<Self>,
    ) -> HostResult<ShownText> {
        let shown = self.shown_text(cx).ok_or_else(no_editor)?;
        if shown.version != edit.version {
            return Err(HostError::Conflict);
        }
        let (editor, _) = self.active_editor(cx).ok_or_else(no_editor)?;
        shown_text::edit(&editor, edit, cx)?;
        self.shown_text(cx).ok_or_else(no_editor)
    }

    pub(crate) fn insert_text(
        &mut self,
        text: &str,
        replace_selection: bool,
        cx: &mut Context<Self>,
    ) -> HostResult<()> {
        let (editor, _) = self.active_editor(cx).ok_or_else(no_editor)?;
        editor.update(cx, |editor, cx| {
            if !replace_selection {
                let carets = editor
                    .selections()
                    .transform(|selection| editor::Selection::caret(selection.range().end));
                editor.set_selections(carets, cx);
            }
            editor.insert(text, editor::EditKind::Other, cx);
        });
        Ok(())
    }

    pub(crate) fn run_editor_command(
        &mut self,
        command: EditorCommand,
        cx: &mut Context<Self>,
    ) -> HostResult<()> {
        let (editor, _) = self.active_editor(cx).ok_or_else(no_editor)?;
        match command {
            EditorCommand::Undo => editor.update(cx, Editor::undo),
            EditorCommand::Redo => editor.update(cx, Editor::redo),
            EditorCommand::Focus | EditorCommand::Blur => {
                return Err(HostError::Unsupported("focus changes by plugins yet"));
            }
        }
        Ok(())
    }

    pub(crate) fn reveal_text(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> HostResult<()> {
        let (editor, _) = self.active_editor(cx).ok_or_else(no_editor)?;
        editor.update(cx, |editor, cx| {
            let offset = editor.snapshot().offset_from_utf16(range.start);
            editor.scroll_to_offset(offset, cx);
        });
        Ok(())
    }

    pub(crate) fn workspace_state(&self, cx: &App) -> WorkspaceState {
        let workspace = self
            .workspace
            .as_ref()
            .and_then(|(workspace, _)| workspace.upgrade());
        let Some(workspace) = workspace else {
            return WorkspaceState::default();
        };
        let workspace = workspace.read(cx);
        let open_files = workspace.panes().flat_map(|pane| {
            let paths: Vec<_> = pane.read(cx).paths().filter_map(plugin_path).collect();
            paths
        });
        WorkspaceState {
            active_file: workspace
                .pane()
                .read(cx)
                .active_path()
                .and_then(plugin_path),
            open_files: open_files.collect(),
        }
    }

    /// Where elements are in the window, as of the last frame.
    pub(crate) fn layout_boxes(
        &self,
        plugin: &PluginId,
        nodes: &[NodeId],
        cx: &App,
    ) -> Vec<Option<LayoutBox>> {
        let running = self.running.get(plugin);
        let views = running.iter().flat_map(|running| &running.views);
        let views: Vec<_> = views.filter_map(WeakEntity::upgrade).collect();
        let boxes = nodes.iter().map(|node| {
            let page = running.filter(|running| {
                let document = running.document.read(cx).document();
                let element = document.element(*node);
                element.is_some_and(|element| matches!(&*element.tag, "html" | "body"))
            });
            if let Some(RunningPlugin { viewport, .. }) = page {
                let Viewport { width, height, .. } = *viewport;
                return Some(LayoutBox {
                    width,
                    height,
                    client_width: width,
                    client_height: height,
                    content_width: width,
                    content_height: height,
                    scroll_width: width,
                    scroll_height: height,
                    ..LayoutBox::default()
                });
            }
            views.iter().find_map(|view| {
                let view = view.read(cx);
                let (bounds, sizes) = (view.bounds_of(*node)?, view.sizes_of(*node)?);
                Some(LayoutBox {
                    x: bounds.origin.x.into(),
                    y: bounds.origin.y.into(),
                    width: bounds.size.width.into(),
                    height: bounds.size.height.into(),
                    client_width: sizes.client.width.into(),
                    client_height: sizes.client.height.into(),
                    content_width: sizes.content.width.into(),
                    content_height: sizes.content.height.into(),
                    scroll_width: sizes.scroll.width.into(),
                    scroll_height: sizes.scroll.height.into(),
                })
            })
        });
        boxes.collect()
    }

    /// Calls back once what the plugin changed is on the screen. Drops `then` when that is so
    /// already, or when the plugin had to wait too often.
    pub(crate) fn after_frame(
        &mut self,
        plugin: &PluginId,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let Some((_, window)) = self.workspace else {
            return;
        };
        let Some(running) = self.running.get_mut(plugin) else {
            return;
        };
        if !std::mem::take(&mut running.has_undrawn) || !running.frames.take(Instant::now()) {
            return;
        }
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let waiting = window.update(cx, |_, window, _| {
                // The first callback comes before that frame is drawn.
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |_, cx| {
                        this.update(cx, then).ok();
                    });
                    window.refresh();
                });
            });
            waiting.unwrap_or_else(|error| log::debug!("the window is gone: {error}"));
        });
    }

    pub(crate) fn running_ids(&self) -> Vec<PluginId> {
        self.running.keys().cloned().collect()
    }

    pub(crate) fn section_info(&self, _: &PluginId, section: u32, cx: &App) -> Option<SectionInfo> {
        let blocks = self.sections.get(&section)?.upgrade()?;
        blocks.read(cx).section_info(section, cx)
    }

    /// Writes a file of the vault. An open note is saved first, and shows the new text afterwards.
    pub(crate) fn write(
        &mut self,
        path: VaultPath,
        contents: Contents,
        mode: WriteMode,
        times: FileTimes,
        reply: Reply<()>,
        cx: &mut Context<Self>,
    ) {
        let files = self.shared.files().clone();
        let location = match files.locate(&path) {
            Ok(location) => location,
            Err(error) => return reply.send(Err(error)),
        };
        let written = self.vault.update(cx, |vault, cx| {
            vault.while_held(
                vec![location],
                move |_| files.write(&path, &contents, mode, times),
                cx,
            )
        });
        let Ok(written) = written else {
            return;
        };
        cx.background_spawn(async move {
            reply.send(written.await.map_err(|error| match error {
                HeldError::Action(error) => error,
                error => HostError::Failed(error.to_string()),
            }));
        })
        .detach();
    }

    /// Toggles the bookmark of a note when `bookmarked` is `None`.
    pub(crate) fn set_bookmark(
        &mut self,
        path: VaultPath,
        bookmarked: Option<bool>,
        reply: Reply<Option<Bookmark>>,
        cx: &mut Context<Self>,
    ) {
        let files = self.shared.files();
        let location = match files.locate(&path) {
            Ok(location) => location,
            Err(error) => return reply.send(Err(error)),
        };
        if bookmarked != Some(false) && !files.vault().snapshot().contains(&location) {
            return reply.send(Err(HostError::NotFound(path)));
        }
        let Some(vault) = self.vault.upgrade() else {
            return;
        };
        let (sender, set) = async_channel::bounded(1);
        let change = move |vault: &vault::Vault| {
            let is_bookmarked = match bookmarked {
                Some(is_bookmarked) => is_bookmarked,
                None => !Bookmarks::read(vault)?.contains(&location),
            };
            let bookmarks = Bookmarks::set(vault, &location, is_bookmarked)?;
            sender.try_send(bookmarks).ok();
            Ok(())
        };
        let changed =
            LiveIndex::of(&vault, cx).update(cx, |index, cx| index.change_bookmarks(change, cx));
        cx.background_spawn(async move {
            if let Err(error) = changed.await {
                return reply.send(Err(HostError::Failed(error.to_string())));
            }
            if let Ok(bookmarks) = set.recv().await {
                let mut bookmarks = plugin_bookmarks(&bookmarks).into_iter();
                reply.send(Ok(bookmarks.find(|bookmark| bookmark.path == path)));
            }
        })
        .detach();
    }

    /// Renames or moves a file or folder. An open note keeps its tab and its text.
    pub(crate) fn rename(
        &mut self,
        from: VaultPath,
        to: &VaultPath,
        reply: Reply<()>,
        cx: &mut Context<Self>,
    ) {
        let files = self.shared.files();
        let (source, target) = match (files.locate(&from), files.locate(to)) {
            (Ok(source), Ok(target)) => (source, target),
            (Err(error), _) | (_, Err(error)) => return reply.send(Err(error)),
        };
        let rename = move |vault: &mut OpenVault, cx: &mut Context<OpenVault>| {
            vault.rename(source, target, cx)
        };
        self.move_checked(from, rename, reply, cx);
    }

    /// Renames as the app does, which asks the user before it changes links. The app does one such
    /// rename at a time, so those of plugins wait for each other.
    pub(crate) fn rename_with_links(
        &mut self,
        from: VaultPath,
        to: &VaultPath,
        reply: Reply<()>,
        cx: &mut Context<Self>,
    ) {
        let files = self.shared.files();
        let (source, target) = match (files.locate(&from), files.locate(to)) {
            (Ok(source), Ok(target)) => (source, target),
            (Err(error), _) | (_, Err(error)) => return reply.send(Err(error)),
        };
        let Some((workspace, window)) = self.workspace.clone() else {
            return reply.send(Err(HostError::Failed("the vault has no window".to_owned())));
        };
        let (files, turn) = (files.clone(), self.renames.clone());
        cx.spawn(async move |_, cx| {
            let _turn = turn.lock().await;
            let checked = from.clone();
            let check = cx.background_spawn(async move { files.check_movable(&checked) });
            if let Err(error) = check.await {
                return reply.send(Err(error));
            }
            let moved = window.update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.move_file(source, target, window, cx)
                })
            });
            // Dropping the reply fails the request, so a closed window needs nothing here.
            let Ok(moved) = moved.flatten() else {
                return;
            };
            reply.send(if moved.await {
                Ok(())
            } else {
                Err(HostError::Failed(format!("\"{from}\" was not renamed")))
            });
        })
        .detach();
    }

    /// Moves a file or folder to the trash of the vault, wherever the plugin wants it to go,
    /// because people can get it back from there.
    pub(crate) fn delete(&mut self, path: VaultPath, reply: Reply<()>, cx: &mut Context<Self>) {
        let location = match self.shared.files().locate(&path) {
            Ok(location) => location,
            Err(error) => return reply.send(Err(error)),
        };
        let trash =
            move |vault: &mut OpenVault, cx: &mut Context<OpenVault>| vault.trash(location, cx);
        self.move_checked(path, trash, reply, cx);
    }

    fn move_checked<R: 'static>(
        &self,
        path: VaultPath,
        action: impl FnOnce(&mut OpenVault, &mut Context<OpenVault>) -> Task<Result<R, vault::Error>>
        + 'static,
        reply: Reply<()>,
        cx: &Context<Self>,
    ) {
        let (files, checked) = (self.shared.files().clone(), path.clone());
        let check = cx.background_spawn(async move { files.check_movable(&checked) });
        let vault = self.vault.clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = check.await {
                return reply.send(Err(error));
            }
            // Dropping the reply fails the request, so a closed vault needs nothing here.
            let Ok(done) = vault.update(cx, action) else {
                return;
            };
            let done = done.await.map(drop);
            reply.send(done.map_err(|error| failure(&path, error)));
        })
        .detach();
    }

    /// A file that has a tab shows there instead of in a new pane, unless the plugin wants another.
    pub(crate) fn open_file(
        &mut self,
        path: &VaultPath,
        target: OpenTarget,
        is_new: bool,
        reply: Reply<()>,
        cx: &mut Context<Self>,
    ) {
        let place = self.place_to_open(path);
        let (location, (workspace, window)) = match place {
            Ok(place) => place,
            Err(error) => return reply.send(Err(error)),
        };
        let this = cx.weak_entity();
        // Opening a note asks this entity for its blocks, so it has to be free again.
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        let item = workspace.location_of(&location, cx);
                        let Some((edge, item)) = edge(target).zip(item) else {
                            return workspace.open_path(location, None, window, cx);
                        };
                        if is_new || !workspace.show_tab_of(&item, window, cx) {
                            workspace.open_at_edge(item, edge, window, cx);
                        }
                    })
                })
                .flatten()
                .unwrap_or_else(|error| log::debug!("the window is gone: {error}"));
            this.update(cx, |this, cx| {
                this.opening.push(reply);
                this.answer_opened(cx);
            })
            .ok();
        });
    }

    fn place_to_open(&self, path: &VaultPath) -> HostResult<Place> {
        let files = self.shared.files();
        let location = files.locate(path)?;
        if !files.vault().snapshot().contains(&location) {
            return Err(HostError::NotFound(path.clone()));
        }
        let window = self.workspace.clone();
        let window =
            window.ok_or_else(|| HostError::Failed("no window shows the vault".to_owned()))?;
        Ok((location, window))
    }
}

type Place = (vault::VaultPath, (WeakEntity<Workspace>, AnyWindowHandle));

fn no_editor() -> HostError {
    HostError::Failed("no editor is active".to_owned())
}

fn send(plugin: &Weak<Plugin>, event: HostEvent) {
    if let Some(plugin) = plugin.upgrade() {
        plugin.send(event);
    }
}

fn look(cx: &App) -> Look {
    let theme = cx.theme();
    Look {
        name: String::new(),
        sheets: application_sheets(theme),
    }
}
