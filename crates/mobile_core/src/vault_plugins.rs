use std::{
    collections::HashMap,
    sync::{
        Arc, Weak,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Sender},
    },
    time::Duration,
};

use parking_lot::Mutex;
use phone_plugins::{App, Device, PhonePlugins, StartError};
use plugin_host::{
    Command, EditorState, FormFactor, HostError, HostResult, Manifest, Notification,
    NotificationPermission, OperatingSystem, Permission, Plugin, PluginError, PluginEvent,
    PluginId, Reply, Selection, Settings, StatusItem, StatusSide, StopReason, ViewContent,
    Viewport, WorkspaceState,
};
use plugin_looks::{DeclaredCallout, DeclaredType, TextWriter, property_types};
use plugin_vault::{Found, Unaccepted, are_among_own, plugin_path};
use properties::{PropertyType, PropertyTypes};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use vault::{VaultEvent, VaultPath};

use crate::{
    CoreError, OpenVault,
    error::{failed, json as to_json, read, refused},
    vault_properties::base_name,
    vault_sync::{changes_in, spawn},
};

/// How long a plugin waits for an answer that JavaScript gives without the person.
const PATIENCE: Duration = Duration::from_secs(3);

/// Hears what the plugins of a vault did and what they ask for, as JSON, from any thread.
#[uniffi::export(with_foreign)]
pub trait PluginListener: Send + Sync {
    fn tell(&self, event: String);
}

/// The plugins of a vault while they may run.
#[derive(Default)]
pub(crate) struct PluginsSlot {
    open: Mutex<Option<Arc<VaultPlugins>>>,
    notes: Arc<Watchers>,
}

/// The open notes, which hear when plugins may show something else in them.
#[derive(Default)]
struct Watchers(Mutex<Vec<Sender<()>>>);

impl Watchers {
    fn tell(&self) {
        self.0.lock().retain(|note| note.send(()).is_ok());
    }
}

impl PluginsSlot {
    fn current(&self) -> Option<Arc<VaultPlugins>> {
        self.open.lock().clone()
    }

    pub(crate) fn watch(&self, note: Sender<()>) {
        self.notes.0.lock().push(note);
    }

    /// The plugins that show other texts in notes.
    pub(crate) fn text_writers(&self) -> Vec<TextWriter> {
        let Some(plugins) = self.current() else {
            return Vec::new();
        };
        let shown = plugins.screens.shown.lock();
        let writers = shown.iter().filter_map(|(id, shown)| {
            Some(TextWriter {
                rules: shown.text_rules?,
                plugin: plugins.running.plugin(id)?,
                styles: plugins.running.styles(id),
            })
        });
        writers.collect()
    }

    /// The plugins that fold notes.
    pub(crate) fn folding(&self) -> Vec<Arc<Plugin>> {
        let Some(plugins) = self.current() else {
            return Vec::new();
        };
        let shown = plugins.screens.shown.lock();
        let folding = shown.iter().filter(|(_, shown)| shown.folds);
        let folding = folding.filter_map(|(id, _)| plugins.running.plugin(id));
        folding.collect()
    }

    /// The types of callouts that plugins declare.
    pub(crate) fn callouts(&self) -> Vec<DeclaredCallout> {
        let Some(plugins) = self.current() else {
            return Vec::new();
        };
        let shown = plugins.screens.shown.lock();
        let mut shown: Vec<_> = shown.iter().collect();
        shown.sort_by_key(|(id, _)| id.as_str());
        let shown = shown.into_iter();
        shown
            .flat_map(|(_, shown)| DeclaredCallout::all(&shown.contributed["callouts"]))
            .collect()
    }

    /// The built-in types of properties and those that plugins declare.
    pub(crate) fn property_types(&self) -> PropertyTypes {
        self.current()
            .map_or_else(PropertyTypes::default, |plugins| plugins.property_types())
    }

    pub(crate) fn vault_changed(&self, event: VaultEvent) {
        if let Some(plugins) = self.current()
            && plugins.changes.send(event).is_err()
        {
            log::error!("the thread that tells plugins about the vault has ended");
        }
    }
}

struct VaultPlugins {
    running: PhonePlugins,
    screens: Arc<Screens>,
    found: Mutex<Found>,
    changes: Sender<VaultEvent>,
}

/// What the phone knows and the files do not.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Phone {
    is_android: bool,
    is_tablet: bool,
    language: String,
    time_zone: String,
    app_version: String,
    viewport: Size,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Size {
    width: f64,
    height: f64,
    pixel_ratio: f64,
}

/// What decides whether plugins may run. The ones of a vault are all from other people.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rules {
    allows_plugins: bool,
    blocked: Vec<Blocked>,
}

#[derive(Deserialize)]
struct Blocked {
    id: String,
    reason: String,
    versions: Option<Vec<String>>,
}

/// What is on the screen. Paths are relative to the vault.
#[derive(Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Screen {
    active_file: Option<String>,
    open_files: Vec<String>,
    theme: String,
    is_dark: bool,
}

/// The note on the screen. Offsets count UTF-16 code units.
#[derive(Deserialize)]
struct ShownNote {
    path: String,
    text: String,
    from: usize,
    to: usize,
}

impl Rules {
    fn refusal(&self, manifest: &Manifest) -> Option<String> {
        if !self.allows_plugins {
            return Some("Plugins from other people are off.".to_owned());
        }
        let plain = |version: &str| version.trim().trim_start_matches('v').to_owned();
        let version = plain(&manifest.version);
        let is_blocked = |blocked: &&Blocked| {
            let versions = blocked.versions.as_ref();
            blocked.id == manifest.id.as_str()
                && versions.is_none_or(|all| all.iter().any(|each| plain(each) == version))
        };
        let blocked = self.blocked.iter().find(is_blocked)?;
        Some(format!("It was blocked: {}", blocked.reason))
    }
}

type Answer = Box<dyn FnOnce(HostResult<Value>) + Send>;

/// What a plugin put on the screens, and how it is.
#[derive(Default)]
struct Shown {
    contributed: Value,
    property_types: Vec<DeclaredType>,
    commands: Vec<Command>,
    status_items: Vec<StatusItem>,
    folds: bool,
    /// Names the rules that it has for texts now, while any is on.
    text_rules: Option<u32>,
    waits_for: Option<Vec<&'static str>>,
    problem: Option<String>,
}

/// The screens of the app, which JavaScript has.
struct Screens {
    listener: Arc<dyn PluginListener>,
    screen: Mutex<Screen>,
    asked: Mutex<Asked>,
    shown: Mutex<HashMap<PluginId, Shown>>,
    rules: AtomicU32,
    notes: Arc<Watchers>,
}

#[derive(Default)]
struct Asked {
    last: u32,
    waiting: HashMap<u32, Answer>,
}

impl Screens {
    fn tell(&self, event: &Value) {
        self.listener.tell(event.to_string());
    }

    fn tell_changed(&self) {
        self.tell(&json!({ "type": "changed" }));
        self.notes.tell();
    }

    fn change(&self, plugin: &PluginId, change: impl FnOnce(&mut Shown)) {
        change(self.shown.lock().entry(plugin.clone()).or_default());
        self.tell_changed();
    }

    fn ask(&self, what: &str, details: Value, answer: Answer) -> u32 {
        let mut asked = self.asked.lock();
        asked.last = asked.last.wrapping_add(1);
        let id = asked.last;
        asked.waiting.insert(id, answer);
        drop(asked);
        self.tell(&json!({ "type": "asked", "id": id, "what": what, "details": details }));
        id
    }

    fn answer(&self, id: u32, answer: HostResult<Value>) {
        let waiting = self.asked.lock().waiting.remove(&id);
        if let Some(waiting) = waiting {
            waiting(answer);
        }
    }

    /// Only for what JavaScript answers by itself.
    fn ask_now<T: DeserializeOwned>(&self, what: &str, details: Value) -> HostResult<T> {
        let (sender, answer) = mpsc::channel();
        let send = move |answer| {
            sender.send(answer).ok();
        };
        let id = self.ask(what, details, Box::new(send));
        let Ok(answer) = answer.recv_timeout(PATIENCE) else {
            self.asked.lock().waiting.remove(&id);
            return Err(HostError::Failed("the app did not answer".to_owned()));
        };
        parsed(answer)
    }

    fn ask_for<T: DeserializeOwned + 'static>(&self, what: &str, details: Value, reply: Reply<T>) {
        self.ask(what, details, Box::new(|answer| reply.send(parsed(answer))));
    }
}

fn parsed<T: DeserializeOwned>(answer: HostResult<Value>) -> HostResult<T> {
    serde_json::from_value(answer?).map_err(|error| HostError::Failed(error.to_string()))
}

impl App for Screens {
    fn editor(&self) -> HostResult<Option<EditorState>> {
        let note: Option<ShownNote> = self.ask_now("note", Value::Null)?;
        let state = |note: ShownNote| EditorState {
            path: VaultPath::parse(&note.path)
                .ok()
                .and_then(|path| plugin_path(&path)),
            version: 0,
            text: note.text,
            selections: vec![Selection {
                anchor: note.from,
                head: note.to,
            }],
            focused: true,
        };
        Ok(note.map(state))
    }

    fn insert_text(&self, text: &str, replaces: bool) -> HostResult<()> {
        self.ask_now("insertText", json!({ "text": text, "replaces": replaces }))
    }

    fn workspace(&self) -> HostResult<WorkspaceState> {
        let screen = self.screen.lock();
        let path = |path: &String| plugin_path(&VaultPath::parse(path).ok()?);
        Ok(WorkspaceState {
            active_file: screen.active_file.as_ref().and_then(path),
            open_files: screen.open_files.iter().filter_map(path).collect(),
        })
    }

    fn theme_name(&self) -> HostResult<String> {
        Ok(self.screen.lock().theme.clone())
    }

    fn while_saved(&self, path: &VaultPath, change: &mut dyn FnMut()) {
        if let Err(error) = self.ask_now::<()>("saveNotes", Value::Null) {
            log::warn!("a plugin did not change {path}: {error}");
            return;
        }
        change();
    }

    fn open_file(&self, path: VaultPath, reply: Reply<()>) {
        self.ask_for("openFile", json!({ "path": path.as_str() }), reply);
    }

    fn open_markdown(&self, title: String, content: String, reply: Reply<()>) {
        let details = json!({ "title": title, "content": content });
        self.ask_for("openMarkdown", details, reply);
    }

    fn bookmarks_changed(&self) {
        self.tell(&json!({ "type": "bookmarksChanged" }));
    }

    fn read_clipboard(&self, reply: Reply<String>) {
        self.ask_for("readClipboard", Value::Null, reply);
    }

    fn write_clipboard(&self, text: String, reply: Reply<()>) {
        self.ask_for("writeClipboard", json!({ "text": text }), reply);
    }

    fn open_external(&self, url: String, reply: Reply<()>) {
        self.ask_for("openExternal", json!({ "url": url }), reply);
    }

    fn notification_permission(&self, reply: Reply<NotificationPermission>) {
        let answer = move |answer: HostResult<Value>| {
            reply.send(answer.map(|answer| match answer.as_str() {
                Some("granted") => NotificationPermission::Granted,
                Some("denied") => NotificationPermission::Denied,
                Some("prompt") => NotificationPermission::Prompt,
                _ => NotificationPermission::Unsupported,
            }));
        };
        self.ask("notificationPermission", Value::Null, Box::new(answer));
    }

    fn notify(&self, plugin: &PluginId, notification: Notification, reply: Reply<()>) {
        let details = json!({
            "plugin": plugin.as_str(),
            "title": notification.title,
            "body": notification.body,
            "details": notification.details,
        });
        self.ask_for("notify", details, reply);
    }

    fn event(&self, plugin: &PluginId, event: PluginEvent) {
        let id = plugin.as_str();
        match event {
            PluginEvent::Contributed(contributed) => {
                self.change(plugin, |shown| {
                    shown.property_types = DeclaredType::all(&contributed["propertyTypes"]);
                    shown.contributed = contributed;
                });
            }
            PluginEvent::CommandAdded(command) => self.change(plugin, |shown| {
                shown.commands.retain(|known| known.id != command.id);
                shown.commands.push(command);
            }),
            PluginEvent::CommandRemoved { id } => {
                self.change(plugin, |shown| {
                    shown.commands.retain(|known| known.id != id)
                });
            }
            PluginEvent::StatusItemsChanged(items) => {
                self.change(plugin, |shown| shown.status_items = items);
            }
            PluginEvent::TextRulesChanged { are_on } => {
                let rules = are_on.then(|| self.rules.fetch_add(1, Ordering::Relaxed));
                let mut shown = self.shown.lock();
                shown.entry(plugin.clone()).or_default().text_rules = rules;
                drop(shown);
                self.notes.tell();
            }
            PluginEvent::FoldsAdded => {
                (self.shown.lock().entry(plugin.clone()).or_default()).folds = true;
                self.notes.tell();
            }
            PluginEvent::ViewRequested { view, .. } => {
                self.tell(&json!({ "type": "viewRequested", "plugin": id, "view": view }));
            }
            PluginEvent::ModalOpened {
                id: modal,
                view,
                title,
            } => self.tell(&json!({
                "type": "modalOpened", "plugin": id, "id": modal, "view": view, "title": title,
            })),
            PluginEvent::ViewChanged { id: view, content } => {
                let content = match content {
                    ViewContent::Loading => json!({ "status": "loading" }),
                    ViewContent::Ready { descriptor } => {
                        json!({ "status": "ready", "descriptor": descriptor })
                    }
                    ViewContent::Failed { message } => {
                        json!({ "status": "failed", "message": message })
                    }
                };
                self.tell(&json!({
                    "type": "viewChanged", "plugin": id, "id": view, "content": content,
                }));
            }
            PluginEvent::ViewClosed { id: view } => {
                self.tell(&json!({ "type": "viewClosed", "plugin": id, "id": view }));
            }
            PluginEvent::CommandFailed { name, reason } => {
                self.tell(&json!({
                    "type": "commandFailed", "plugin": id, "name": name, "reason": reason,
                }));
            }
            PluginEvent::Failed(failure) => log::warn!("plugin {id} failed: {failure}"),
            PluginEvent::MissingApi { name } => {
                log::warn!("plugin {id} uses {name}, which Pitaya does not have");
            }
            PluginEvent::Console { level, text } => {
                log::debug!("plugin {id} ({level:?}): {text}");
            }
            PluginEvent::Stopped(reason) => self.stopped(plugin, &reason),
            _ => {}
        }
    }
}

impl Screens {
    fn stopped(&self, plugin: &PluginId, reason: &StopReason) {
        self.change(plugin, |shown| {
            *shown = Shown {
                problem: Some(reason.to_string()),
                ..Shown::default()
            };
        });
    }

    fn could_not_start(&self, plugin: &PluginId, error: &StartError) {
        let (waits_for, problem) = match error {
            StartError::Unaccepted(Unaccepted::Everything) => (Some(Vec::new()), None),
            StartError::Unaccepted(Unaccepted::More(more)) => {
                (Some(more.iter().map(|more| more.name()).collect()), None)
            }
            error => (None, Some(error.to_string())),
        };
        self.change(plugin, |shown| {
            *shown = Shown {
                waits_for,
                problem,
                ..Shown::default()
            };
        });
    }
}

impl VaultPlugins {
    fn start(&self) {
        *self.found.lock() = self.running.installed();
        {
            let mut shown = self.screens.shown.lock();
            shown.retain(|id, _| self.running.plugin(id).is_some());
        }
        for (manifest, error) in self.running.start() {
            self.screens.could_not_start(&manifest.id, &error);
        }
        let mut shown = self.screens.shown.lock();
        shown.retain(|id, shown| {
            self.running.plugin(id).is_some()
                || shown.problem.is_some()
                || shown.waits_for.is_some()
        });
        drop(shown);
        self.screens.tell_changed();
    }

    fn property_types(&self) -> PropertyTypes {
        let shown = self.screens.shown.lock();
        let declared = shown.iter().filter(|(_, it)| !it.property_types.is_empty());
        let declared = declared
            .filter_map(|(id, it)| Some((self.running.plugin(id)?, it.property_types.as_slice())));
        let mut declared: Vec<_> = declared.collect();
        declared.sort_by(|(left, _), (right, _)| left.id().as_str().cmp(right.id().as_str()));
        property_types(declared.iter().map(|(plugin, types)| (plugin, *types)))
    }

    /// Every plugin of the vault with what it shows now.
    fn state(&self) -> Value {
        let types = self.property_types();
        let types = types
            .iter()
            .filter(|(kind, _)| matches!(kind, PropertyType::Custom(_)))
            .map(|(kind, info)| {
                json!({
                    "kind": kind.name(),
                    "name": info.display_name,
                    "base": base_name(info.base),
                })
            });
        let types: Vec<_> = types.collect();
        let (found, shown) = (self.found.lock(), self.screens.shown.lock());
        let nothing = Shown::default();
        let plugins = found.plugins.iter().map(|plugin| {
            let id = &plugin.manifest.id;
            let shown = shown.get(id).unwrap_or(&nothing);
            let commands = shown.commands.iter().map(|command| {
                let hotkey = command.hotkeys.first().map(|hotkey| {
                    let keys = hotkey.modifiers.iter().chain([&hotkey.key]);
                    keys.map(String::as_str).collect::<Vec<_>>().join("+")
                });
                json!({
                    "id": command.id,
                    "name": command.name,
                    "icon": command.icon,
                    "hotkey": hotkey,
                })
            });
            let items = shown.status_items.iter().map(|item| {
                json!({
                    "id": item.id,
                    "text": item.text,
                    "icon": item.icon,
                    "tooltip": item.tooltip,
                    "command": item.command,
                    "isLeft": item.side == StatusSide::Left,
                })
            });
            json!({
                "manifest": plugin.manifest,
                "isOn": found.switches.is_on(id.as_str()),
                "isRunning": self.running.plugin(id).is_some(),
                "waitsFor": shown.waits_for,
                "problem": shown.problem,
                "contributed": shown.contributed,
                "commands": commands.collect::<Vec<_>>(),
                "statusItems": items.collect::<Vec<_>>(),
            })
        });
        let broken = found.broken.iter().map(|broken| {
            let folder = broken.folder.as_str();
            let name = folder.rsplit_once('/').map_or(folder, |(_, name)| name);
            json!({ "id": name, "reason": broken.reason })
        });
        json!({
            "plugins": plugins.collect::<Vec<_>>(),
            "broken": broken.collect::<Vec<_>>(),
            "propertyTypes": types,
        })
    }

    fn follow(&self, event: &VaultEvent, vault: &OpenVault) {
        // While sync is on, it tells the app.
        if !vault.sync.is_active() && self.running.is_any_on() {
            let changes = changes_in(event);
            if !changes.is_empty() {
                let changes = json!({ "type": "files", "changes": changes });
                self.screens.tell(&changes);
            }
        }
        match event {
            VaultEvent::Changed {
                changes, snapshot, ..
            } if !changes.is_empty() && self.running.is_any_on() => match vault.notes() {
                Ok(index) => self.running.vault_changed(changes, snapshot, index),
                Err(error) => log::error!("plugins did not hear of a change: {error}"),
            },
            VaultEvent::ConfigChanged(paths) if are_among_own(paths) => self.start(),
            _ => {}
        }
    }
}

fn id(id: &str) -> Result<PluginId, CoreError> {
    PluginId::parse(id).map_err(failed)
}

fn stopped_or<T: Default>(result: Result<T, PluginError>) -> Result<T, CoreError> {
    match result {
        Err(PluginError::Stopped(_)) => Ok(T::default()),
        result => result.map_err(failed),
    }
}

/// All of these but `plugin_state` wait for the code of plugins.
#[uniffi::export]
impl OpenVault {
    /// Lets the plugins of the vault run until `close_plugins`, and starts those that are on. The
    /// app then asks for [`OpenVault::plugin_state`] each time that it hears `changed`.
    pub fn open_plugins(
        self: Arc<Self>,
        phone: &str,
        rules: &str,
        screen: &str,
        listener: Arc<dyn PluginListener>,
    ) -> Result<(), CoreError> {
        self.close_plugins();
        let (phone, screen): (Phone, Screen) = (read(phone)?, read(screen)?);
        let device = Device {
            os: if phone.is_android {
                OperatingSystem::Android
            } else {
                OperatingSystem::Ios
            },
            form_factor: if phone.is_tablet {
                FormFactor::Tablet
            } else {
                FormFactor::Phone
            },
            language: phone.language,
            time_zone: phone.time_zone,
            app_version: phone.app_version,
            dark_mode: screen.is_dark,
            viewport: phone.viewport.into(),
        };
        let screens = Arc::new(Screens {
            listener,
            screen: Mutex::new(screen),
            asked: Mutex::default(),
            shown: Mutex::default(),
            rules: AtomicU32::default(),
            notes: self.plugins.notes.clone(),
        });
        let running = PhonePlugins::new(self.vault.clone(), self.notes()?, screens.clone(), device);
        let (changes, events) = mpsc::channel();
        let plugins = Arc::new(VaultPlugins {
            running: running.map_err(failed)?,
            screens,
            found: Mutex::default(),
            changes,
        });
        plugins.follow_rules(rules)?;
        let (vault, followed) = (Arc::downgrade(&self), Arc::downgrade(&plugins));
        spawn("plugin events", move || {
            for event in events {
                let (Some(vault), Some(plugins)) = (Weak::upgrade(&vault), followed.upgrade())
                else {
                    break;
                };
                plugins.follow(&event, &vault);
            }
        })?;
        *self.plugins.open.lock() = Some(plugins.clone());
        plugins.start();
        Ok(())
    }

    /// Ends every plugin. They stay turned on.
    pub fn close_plugins(&self) {
        let open = self.plugins.open.lock().take();
        if let Some(plugins) = open {
            plugins.running.stop();
            self.plugins.notes.tell();
        }
    }

    /// Takes what decides whether plugins may run, and starts or ends them.
    pub fn set_plugin_rules(&self, rules: &str) -> Result<(), CoreError> {
        let plugins = self.open_plugin_host()?;
        plugins.follow_rules(rules)?;
        plugins.start();
        Ok(())
    }

    /// Every plugin of the vault and what it adds to the screens, as JSON.
    pub fn plugin_state(&self) -> Result<String, CoreError> {
        to_json(&self.open_plugin_host()?.state())
    }

    /// Reads the folders of the plugins again, and starts those that are on.
    pub fn look_for_plugins(&self) -> Result<(), CoreError> {
        self.open_plugin_host()?.start();
        Ok(())
    }

    /// The person agreed to these permissions.
    pub fn turn_plugin_on(&self, plugin: &str, accepted: Vec<String>) -> Result<(), CoreError> {
        let (plugins, id) = (self.open_plugin_host()?, id(plugin)?);
        let accepted = Permission::ALL
            .into_iter()
            .filter(|permission| accepted.iter().any(|name| name == permission.name()));
        plugins.screens.shown.lock().remove(&id);
        let started = plugins.running.turn_on(&id, accepted.collect());
        *plugins.found.lock() = plugins.running.installed();
        if let Err(error) = &started {
            plugins.screens.could_not_start(&id, error);
        }
        plugins.screens.tell_changed();
        started.map_err(failed)
    }

    pub fn turn_plugin_off(&self, plugin: &str) -> Result<(), CoreError> {
        let (plugins, id) = (self.open_plugin_host()?, id(plugin)?);
        plugins.running.turn_off(&id).map_err(failed)?;
        plugins.screens.shown.lock().remove(&id);
        *plugins.found.lock() = plugins.running.installed();
        plugins.screens.tell_changed();
        Ok(())
    }

    /// Ends a plugin while its files change, until `look_for_plugins`.
    pub fn pause_plugin(&self, plugin: &str) -> Result<(), CoreError> {
        self.open_plugin_host()?.running.pause(&id(plugin)?);
        Ok(())
    }

    /// Deletes what a plugin kept on this phone, and turns it off. For one that leaves the vault.
    pub fn forget_plugin(&self, plugin: &str) -> Result<(), CoreError> {
        let (plugins, id) = (self.open_plugin_host()?, id(plugin)?);
        plugins.running.forget(&id).map_err(failed)?;
        plugins.running.turn_off(&id).map_err(failed)
    }

    /// The fields of its settings with their values, as JSON. `null` when it has none or is off.
    pub fn plugin_settings(&self, plugin: &str) -> Result<String, CoreError> {
        let plugin = self.open_plugin_host()?.running.plugin(&id(plugin)?);
        let Some(plugin) = plugin else {
            return to_json(&Value::Null);
        };
        let settings = stopped_or(plugin.open_settings().wait_blocking())?;
        to_json(&match settings {
            Some(Settings::Fields { schema, values }) => {
                json!({ "schema": schema, "values": values })
            }
            Some(Settings::Tab { .. }) | None => Value::Null,
        })
    }

    /// `value` is JSON.
    pub fn set_plugin_setting(
        &self,
        plugin: &str,
        key: &str,
        value: &str,
    ) -> Result<(), CoreError> {
        let value: Value = read(value)?;
        let plugin = self.open_plugin_host()?.running.plugin(&id(plugin)?);
        let plugin = plugin.ok_or_else(|| refused("the plugin is off"))?;
        plugin
            .set_setting(key, &value)
            .wait_blocking()
            .map_err(failed)
    }

    /// `payload` is JSON, such as the file whose menu the command was in.
    pub fn run_plugin_command(
        &self,
        plugin: &str,
        command: &str,
        payload: &str,
    ) -> Result<(), CoreError> {
        let payload: Value = read(payload)?;
        let plugin = self.open_plugin_host()?.running.plugin(&id(plugin)?);
        let plugin = plugin.ok_or_else(|| refused("the plugin is off"))?;
        let ran = plugin.run_command_on(command, &payload).wait_blocking();
        ran.map(drop).map_err(failed)
    }

    /// Opens a view under an id that the app chooses. What it shows comes as `viewChanged`.
    pub fn show_plugin_view(&self, plugin: &str, shown: &str, view: &str) -> Result<(), CoreError> {
        let plugins = self.open_plugin_host()?;
        stopped_or(plugins.running.show_view(&id(plugin)?, shown, view))
    }

    /// `payload` is JSON.
    pub fn act_in_plugin_view(
        &self,
        plugin: &str,
        shown: &str,
        action: &str,
        payload: &str,
    ) -> Result<(), CoreError> {
        let payload: Value = read(payload)?;
        let Some(plugin) = self.open_plugin_host()?.running.plugin(&id(plugin)?) else {
            return Ok(());
        };
        let acted = plugin.act_in_view(shown, action, &payload);
        stopped_or(acted.wait_blocking())
    }

    /// The view or the dialog is no longer on the screen.
    pub fn hide_plugin_view(&self, plugin: &str, shown: &str) -> Result<(), CoreError> {
        let plugins = self.open_plugin_host()?;
        stopped_or(plugins.running.hide_view(&id(plugin)?, shown))
    }

    /// Takes what is on the screen now, as JSON.
    pub fn set_plugin_screen(&self, screen: &str) -> Result<(), CoreError> {
        let plugins = self.open_plugin_host()?;
        let next: Screen = read(screen)?;
        let before = std::mem::replace(&mut *plugins.screens.screen.lock(), next.clone());
        if before.active_file != next.active_file {
            let path = next.active_file.as_deref().map(VaultPath::parse);
            let path = path.transpose()?;
            plugins.running.active_file_changed(path.as_ref());
        }
        if (&before.theme, before.is_dark) != (&next.theme, next.is_dark) {
            plugins.running.theme_changed(next.theme, next.is_dark);
        }
        Ok(())
    }

    /// Settles what the event `asked` with this id asked for. `answer` is JSON.
    pub fn answer_plugin(
        &self,
        id: u32,
        answer: &str,
        error: Option<String>,
    ) -> Result<(), CoreError> {
        let Some(plugins) = self.plugins.current() else {
            return Ok(());
        };
        let answer = match error {
            Some(error) => Err(HostError::Failed(error)),
            None => Ok(read(answer)?),
        };
        plugins.screens.answer(id, answer);
        Ok(())
    }

    /// Puts on the disk what plugins kept and change now, before the app goes to the background.
    /// Returns whether everything is there.
    pub fn save_plugins(&self) -> bool {
        let plugins = self.plugins.current();
        plugins.is_none_or(|plugins| plugins.running.save())
    }
}

impl OpenVault {
    fn open_plugin_host(&self) -> Result<Arc<VaultPlugins>, CoreError> {
        let plugins = self.plugins.current();
        plugins.ok_or_else(|| refused("the plugins of this vault are not open"))
    }
}

impl VaultPlugins {
    fn follow_rules(&self, rules: &str) -> Result<(), CoreError> {
        let rules: Rules = read(rules)?;
        self.running
            .follow_rules(move |manifest| rules.refusal(manifest));
        Ok(())
    }
}

impl From<Size> for Viewport {
    fn from(size: Size) -> Self {
        Self {
            width: size.width,
            height: size.height,
            pixel_ratio: size.pixel_ratio,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Instant};

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::{
        LiveNoteListener, NoteEdit, NoteLook, NotePatch, NoteRange, OpenNote, SpanContent,
    };

    /// JavaScript, with the note `Open.md` on the screen.
    #[derive(Default)]
    struct Script {
        vault: Mutex<Weak<OpenVault>>,
        heard: Mutex<Vec<Value>>,
    }

    impl PluginListener for Script {
        fn tell(&self, event: String) {
            let event: Value = read(&event).unwrap();
            if event["type"] == "asked" {
                let answer = match event["what"].as_str().unwrap() {
                    "note" => json!({ "path": "Open.md", "text": "typed", "from": 1, "to": 2 }),
                    _ => Value::Null,
                };
                let id = event["id"].as_u64().unwrap() as u32;
                let vault = self.vault.lock().upgrade().unwrap();
                vault.answer_plugin(id, &answer.to_string(), None).unwrap();
            }
            self.heard.lock().push(event);
        }
    }

    impl LiveNoteListener for Script {
        fn wake(&self) {}
    }

    impl Script {
        fn wait_for(&self, what: &str, is_it: impl Fn(&Value) -> bool) -> Value {
            let start = Instant::now();
            loop {
                if let Some(event) = self.heard.lock().iter().find(|event| is_it(event)) {
                    return event.clone();
                }
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "no {what} in {:#?}",
                    self.heard.lock()
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    const PERMISSIONS: [&str; 3] = ["vault:read", "vault:write", "editor:read"];

    #[test]
    fn a_plugin_runs_for_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let plugin = folder.path().join(".pitaya/plugins/test");
        fs::create_dir_all(&plugin).unwrap();
        let manifest = json!({
            "id": "test", "name": "Test", "version": "1.0.0", "main": "main.js",
            "permissions": PERMISSIONS,
        });
        fs::write(plugin.join("pitaya.json"), manifest.to_string()).unwrap();
        let source = format!(
            "module.exports.default = {{
                manifest: {manifest},
                settings: {{ loud: {{ type: 'boolean', default: false, label: 'Loud' }} }},
                contributes: {{
                    commands: [{{ id: 'copy', label: 'Copy', run: (ctx) =>
                        ctx.vault.writeFile('Copy.md', ctx.editor.getActiveFileContent()) }}],
                    views: [{{ id: 'clock', label: 'Clock', icon: 'x', location: 'tab',
                        initialState: {{}}, render: () => ({{ type: 'text', value: 'now' }}) }}],
                    markdown: {{
                        inline: [{{ id: 'arrow', pattern: '->',
                            replacement: {{ type: 'text', content: '→' }} }}],
                        callouts: [{{ type: 'decision', label: 'Decided', color: '#102030' }}],
                    }},
                    propertyTypes: [{{ type: 'score', baseType: 'number', displayName: 'Score',
                        icon: 'star', validate: (value) => ({{ valid: value <= 5 }}),
                        serialize: (value) => value }}],
                    foldProviders: [{{ id: 'first', getFoldRange: ({{ lineNumber }}) =>
                        lineNumber === 1 ? {{ toLine: 2 }} : null }}],
                }},
            }};"
        );
        fs::write(plugin.join("main.js"), source).unwrap();
        fs::write(
            folder.path().join(".pitaya/local.json"),
            r#"{ "enabledPlugins": ["test"] }"#,
        )
        .unwrap();

        let vault = Arc::new(OpenVault::new(folder.path().to_str().unwrap()).unwrap());
        let script = Arc::<Script>::default();
        *script.vault.lock() = Arc::downgrade(&vault);
        let phone = json!({
            "isAndroid": true, "isTablet": false, "language": "en", "timeZone": "UTC",
            "appVersion": "0.1.0", "viewport": { "width": 400, "height": 800, "pixelRatio": 3 },
        });
        let screen =
            json!({ "activeFile": "Open.md", "openFiles": [], "theme": "Paper", "isDark": false });
        let rules = |allows: bool, blocked: Value| {
            json!({ "allowsPlugins": allows, "blocked": blocked }).to_string()
        };
        let state = || -> Value {
            let state: Value = read(&vault.plugin_state().unwrap()).unwrap();
            state["plugins"][0].clone()
        };
        vault
            .clone()
            .open_plugins(
                &phone.to_string(),
                &rules(false, json!([])),
                &screen.to_string(),
                script.clone(),
            )
            .unwrap();
        assert_eq!(state()["isRunning"], false);
        assert_eq!(state()["problem"], "Plugins from other people are off.");

        vault.set_plugin_rules(&rules(true, json!([]))).unwrap();
        assert_eq!(state()["isOn"], true);
        assert_eq!(state()["isRunning"], false);
        assert_eq!(state()["waitsFor"], json!([]));

        let accepted = PERMISSIONS.map(ToOwned::to_owned).to_vec();
        vault.turn_plugin_on("test", accepted).unwrap();
        let running = state();
        assert_eq!(running["isRunning"], true);
        assert_eq!(running["waitsFor"], Value::Null);
        assert_eq!(running["commands"][0]["id"], "test:copy");
        assert_eq!(running["contributed"]["views"][0]["label"], "Clock");

        assert_eq!(vault.plugins.callouts().len(), 1);
        let look = NoteLook::new("{}", None, false, false, "[]");
        let note = Arc::new(OpenNote::new("a -> b\nc\n\nd -> e\n", Arc::new(look)).unwrap());
        let shown = vault
            .clone()
            .show_plugins("Open.md", note.clone(), script.clone());
        let shown = shown.unwrap();
        let patches = || {
            let start = Instant::now();
            loop {
                let patches = shown.take();
                if !patches.is_empty() {
                    return patches;
                }
                assert!(start.elapsed() < Duration::from_secs(10), "nothing shows");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let added = |patches: &[NotePatch]| {
            let spans = patches.iter().flat_map(|patch| &patch.spans);
            spans
                .filter(|span| matches!(span.content, SpanContent::Added { .. }))
                .count()
        };
        assert_eq!(added(&patches()), 2);
        assert!(
            note.fold(
                "editor.fold-all",
                NoteRange {
                    start: 0,
                    length: 0
                }
            )
            .is_some()
        );
        let typed = NoteEdit {
            start: 16,
            length: 0,
            text: " ->".to_owned(),
        };
        note.edit(typed, false).unwrap();
        assert_eq!(added(&patches()), 1);
        assert_eq!(added(&note.select(None)), 2);
        shown.stop();

        let state_of_all: Value = read(&vault.plugin_state().unwrap()).unwrap();
        assert_eq!(state_of_all["propertyTypes"][0]["kind"], "test:score");
        let key = vault.define_property("Stars", "test:score").unwrap();
        let scored = vault.edit_property("a", &key, r#"{ "draft": "4" }"#);
        assert!(scored.unwrap().contains("stars: 4"));
        let refused = vault.edit_property("a", &key, r#"{ "draft": "9" }"#);
        assert!(refused.is_err());

        vault.run_plugin_command("test", "copy", "null").unwrap();
        let copy = folder.path().join("Copy.md");
        assert_eq!(fs::read_to_string(copy).unwrap(), "typed");
        script.wait_for("new file", |event| {
            event["type"] == "files" && event["changes"][0]["path"] == "Copy.md"
        });

        vault.show_plugin_view("test", "1", "clock").unwrap();
        let shown = script.wait_for("view", |event| event["content"]["status"] == "ready");
        assert_eq!(shown["content"]["descriptor"]["value"], "now");

        vault.set_plugin_setting("test", "loud", "true").unwrap();
        let settings: Value = read(&vault.plugin_settings("test").unwrap()).unwrap();
        assert_eq!(settings["values"], json!({ "loud": true }));

        let blocked = json!([{ "id": "test", "reason": "It steals.", "versions": ["v1.0.0"] }]);
        vault.set_plugin_rules(&rules(true, blocked)).unwrap();
        assert_eq!(state()["isRunning"], false);
        assert_eq!(state()["problem"], "It was blocked: It steals.");
        vault.close_plugins();
    }
}
