use std::{
    fmt,
    marker::PhantomData,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::{
    bridge::{Bridge, Context, Side},
    dom::{Document, DomError, NodeId},
    engine::{Interrupt, Limits},
    host::{
        EditorSuggestions, EncodedProperty, FoundFolds, Host, HostError, HostEvent, Menu,
        PreviewSection, RenderedSection, TextReplacement, TextSurface, Viewport,
    },
    permission::{Permission, Permissions},
    protocol::Method,
    reply::Answer,
    session::{self, Program},
    vault_path::PluginId,
    worker::WorkerSignal,
};

/// Hermes keeps its own margin, so this only bounds how deep plugin code may recurse.
pub(crate) const STACK_SIZE: usize = 8 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Obsidian,
    Pitaya,
}

/// What a plugin says about itself: `pitaya.json`, or the `manifest.json` of one for Obsidian. What
/// only Obsidian knows stays in `other`, so that the plugin finds it there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: PluginId,
    pub name: String,
    pub version: String,
    /// The oldest version of Pitaya that can run it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    /// The file with the code. Obsidian plugins do not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    /// The file with the stylesheet. Obsidian plugins do not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub styles: Option<String>,
    #[serde(default)]
    pub is_desktop_only: bool,
    /// Only Pitaya plugins declare permissions.
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Manifest {
    pub const FILE: &str = "pitaya.json";

    /// The path of the code in the folder of the plugin.
    pub fn main_file(&self) -> &str {
        self.main.as_deref().unwrap_or("main.js")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OperatingSystem {
    Macos,
    Windows,
    Linux,
    Ios,
    Android,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FormFactor {
    Desktop,
    Phone,
    Tablet,
}

/// What the plugin sees of the device and the application.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Platform {
    pub os: OperatingSystem,
    pub form_factor: FormFactor,
    /// A BCP 47 tag.
    pub language: String,
    /// An IANA name.
    pub time_zone: String,
    pub app_version: String,
    /// The Obsidian API version that plugins compare against.
    pub obsidian_version: String,
    pub vault_name: String,
    /// The vault's folder, for desktop plugins that show it or hand it to other programs.
    pub vault_path: Option<PathBuf>,
    pub dark_mode: bool,
    pub viewport: Viewport,
}

pub struct PluginSpec {
    pub kind: PluginKind,
    pub manifest: Manifest,
    /// The bundle, a CommonJS script.
    pub source: String,
    /// The text of the plugin's stylesheet. It is a sheet of its document while it is enabled.
    pub styles: Option<String>,
    pub granted: Permissions,
    pub limits: Limits,
    pub platform: Platform,
}

#[derive(Debug, Error)]
pub enum SpawnError {
    #[error("the plugin asks for permissions that were not granted: {}", names(.0))]
    NotGranted(Vec<Permission>),
    #[error("the plugin's thread did not start")]
    Thread(#[from] std::io::Error),
}

fn names(permissions: &[Permission]) -> String {
    let names: Vec<_> = permissions.iter().map(|it| it.name()).collect();
    names.join(", ")
}

/// Why a runtime ended. A stopped plugin has to be spawned again.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StopReason {
    #[error("the plugin used the processor for more than {0:?} without a pause")]
    TimedOut(Duration),
    #[error("the plugin used too much memory")]
    OutOfMemory,
    #[error("the plugin was dropped")]
    Dropped,
    #[error("the plugin's messages are not valid: {0}")]
    Protocol(String),
    #[error("the JavaScript engine failed: {0}")]
    Engine(String),
}

impl From<DomError> for StopReason {
    fn from(error: DomError) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// An exception that plugin code threw.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub name: String,
    pub message: String,
    pub stack: Option<String>,
    /// The missing API that caused the exception, as far as the guest can tell.
    pub missing_api: Option<String>,
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.name, self.message)?;
        if let Some(api) = &self.missing_api {
            write!(formatter, " (missing API: {api})")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PluginError {
    #[error("{0}")]
    Thrown(Failure),
    #[error("{0}")]
    Stopped(StopReason),
    #[error("{0}")]
    Denied(HostError),
}

pub(crate) type CallResult = Result<Value, PluginError>;

/// How a plugin shows its settings.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Settings {
    /// An Obsidian settings tab, drawn below `node` in the plugin's document.
    Tab { node: NodeId },
    /// The fields of a Pitaya plugin, which the application draws.
    Fields {
        schema: Map<String, Value>,
        values: Map<String, Value>,
    },
}

pub(crate) enum Input {
    Call {
        id: u32,
        method: Method,
        args: Value,
    },
    Event(HostEvent),
    Answer {
        id: u32,
        answer: Answer,
    },
    /// What the owner of a worker posted to it.
    Message(Vec<u8>),
    /// What one of the plugin's workers did.
    Worker {
        id: u32,
        signal: WorkerSignal,
    },
    Dropped,
}

/// The calls that nobody answered yet, until the plugin ends.
#[derive(Default)]
pub(crate) struct Calls {
    waiting: Mutex<FxHashMap<u32, async_channel::Sender<CallResult>>>,
    ended: OnceLock<StopReason>,
}

impl Calls {
    fn waiting(&self) -> MutexGuard<'_, FxHashMap<u32, async_channel::Sender<CallResult>>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, id: u32, call: async_channel::Sender<CallResult>) {
        let mut waiting = self.waiting();
        if self.ended.get().is_none() {
            waiting.insert(id, call);
        }
    }

    pub(crate) fn answer(&self, id: u32, result: CallResult) {
        if let Some(call) = self.waiting().remove(&id) {
            // The caller may have stopped waiting.
            let _ = call.try_send(result);
        }
    }

    pub(crate) fn have_ended(&self) -> bool {
        self.ended.get().is_some()
    }

    /// Lets every caller go. `false` when the plugin had ended before.
    pub(crate) fn end(&self, reason: StopReason) -> bool {
        let mut waiting = self.waiting();
        let is_first = self.ended.set(reason).is_ok();
        waiting.clear();
        is_first
    }
}

/// Ends the plugin with its thread, also when the thread panics.
struct Ending(Arc<Context>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0
            .end(StopReason::Engine("its thread ended early".to_owned()));
    }
}

/// A running plugin. Each one has a thread and a JavaScript runtime of its own, so a plugin that
/// hangs or fails leaves the others alone. Dropping this stops the plugin without waiting for it.
pub struct Plugin {
    id: PluginId,
    inbox: mpsc::Sender<Input>,
    interrupt: Interrupt,
    document: Arc<Mutex<Document>>,
    calls: Arc<Calls>,
    next_call: AtomicU32,
}

impl Plugin {
    /// Starts the runtime. The plugin's code does not run before [`Plugin::load`].
    pub fn spawn(spec: PluginSpec, host: Arc<dyn Host>) -> Result<Self, SpawnError> {
        let permissions = match spec.kind {
            PluginKind::Obsidian => spec.granted,
            PluginKind::Pitaya => {
                let declared: Permissions = spec.manifest.permissions.iter().copied().collect();
                let missing: Vec<_> = declared.missing_from(spec.granted).collect();
                if !missing.is_empty() {
                    return Err(SpawnError::NotGranted(missing));
                }
                declared
            }
        };
        let (inbox, receiver) = mpsc::channel();
        let id = spec.manifest.id.clone();
        let plugin = Self {
            id: id.clone(),
            inbox: inbox.clone(),
            interrupt: Interrupt::default(),
            document: Arc::default(),
            calls: Arc::default(),
            next_call: AtomicU32::new(1),
        };
        let interrupt = plugin.interrupt.clone();
        let document = Arc::clone(&plugin.document);
        let context = Arc::new(Context {
            id: id.clone(),
            kind: spec.kind,
            permissions,
            limits: spec.limits,
            platform: spec.platform,
            host,
            database: Mutex::default(),
            calls: Arc::clone(&plugin.calls),
        });
        let timed_out = Arc::clone(&context);
        interrupt.on_timeout(move |reason| timed_out.end(reason));
        thread::Builder::new()
            .name(format!("plugin {id}"))
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let _ending = Ending(Arc::clone(&context));
                let side = Side::Plugin {
                    document,
                    styles: Box::default(),
                };
                let bridge = Bridge::new(Arc::clone(&context), side, inbox);
                let bridge = Rc::new(bridge);
                let program = Program::Plugin {
                    manifest: Box::new(spec.manifest),
                    source: spec.source,
                    styles: spec.styles,
                };
                let reason = session::run(program, &bridge, &receiver, &interrupt);
                bridge.stop_workers();
                context.end(reason);
            })?;
        Ok(plugin)
    }

    pub fn id(&self) -> &PluginId {
        &self.id
    }

    /// The plugin's DOM. The plugin's thread takes this lock only while it applies a batch.
    pub fn document(&self) -> &Arc<Mutex<Document>> {
        &self.document
    }

    /// Why the plugin is no longer running, if it is not.
    pub fn stop_reason(&self) -> Option<&StopReason> {
        self.calls.ended.get()
    }

    /// Evaluates the bundle and creates the plugin.
    pub fn load(&self) -> Call<()> {
        self.call(Method::Load, Value::Null)
    }

    pub fn enable(&self) -> Call<()> {
        self.call(Method::Enable, Value::Null)
    }

    /// Shows the plugin's settings. The answer is `None` when it has none.
    pub fn open_settings(&self) -> Call<Option<Settings>> {
        self.call(Method::OpenSettings, Value::Null)
    }

    pub fn close_settings(&self) -> Call<()> {
        self.call(Method::CloseSettings, Value::Null)
    }

    /// Changes a field of a Pitaya plugin's settings.
    pub fn set_setting(&self, key: &str, value: &Value) -> Call<()> {
        self.call(Method::SetSetting, json!({ "key": key, "value": value }))
    }

    /// The answer is false when the command does not apply right now.
    pub fn run_command(&self, id: &str) -> Call<bool> {
        self.call(Method::RunCommand, json!({ "id": id }))
    }

    /// The ids of the commands that do not apply right now.
    pub fn unavailable_commands(&self) -> Call<Vec<String>> {
        self.call(Method::UnavailableCommands, Value::Null)
    }

    /// Runs a command of a Pitaya plugin that an item of a menu stands for.
    pub fn run_command_on(&self, id: &str, payload: &Value) -> Call<bool> {
        self.call(Method::RunCommand, json!({ "id": id, "payload": payload }))
    }

    /// What the plugin shows in place of parts of each text. The changes of one text can overlap
    /// and have no order.
    pub fn replace_texts(
        &self,
        texts: &[&str],
        surface: TextSurface,
    ) -> Call<Vec<Vec<TextReplacement>>> {
        self.call(
            Method::ReplaceTexts,
            json!({ "texts": texts, "surface": surface }),
        )
    }

    /// What the plugin folds in the note at `path`, which has this text, from a line on. It takes
    /// a turn of the plugin at most, and the answer says where to go on.
    pub fn find_folds(
        &self,
        path: &crate::VaultPath,
        text: &str,
        from_line: usize,
    ) -> Call<FoundFolds> {
        self.call(
            Method::FindFolds,
            json!({ "path": path, "text": text, "fromLine": from_line }),
        )
    }

    /// Checks a value for a property of a type that the plugin declares, by its name there.
    pub fn encode_property(&self, kind: &str, value: &Value) -> Call<EncodedProperty> {
        self.call(
            Method::EncodeProperty,
            json!({ "type": kind, "value": value }),
        )
    }

    /// Opens a pane with one of the plugin's views. The answer is the id of its [`crate::Leaf`].
    pub fn open_view(&self, view_type: &str, state: &Map<String, Value>) -> Call<String> {
        self.call(
            Method::OpenView,
            json!({ "viewType": view_type, "state": state }),
        )
    }

    /// Runs the plugin's processors on a section. The section stays in the plugin's document, and
    /// what the processors started stays alive, until [`Plugin::release_section`].
    pub fn render_section(&self, section: &PreviewSection) -> Call<RenderedSection> {
        self.call(Method::RenderSection, json!({ "section": section }))
    }

    /// Ends a section that is no longer shown.
    pub fn release_section(&self, id: u32) -> Call<()> {
        self.call(Method::ReleaseSection, json!({ "id": id }))
    }

    /// Asks what the text at the caret of the active note at `path` could go on with. `None` when
    /// the plugin has nothing for it.
    pub fn suggest(&self, path: &crate::VaultPath) -> Call<Option<EditorSuggestions>> {
        self.call(Method::Suggest, json!({ "path": path }))
    }

    /// Lets the plugin put one of its last suggestions in the place of the text from `from` to
    /// `to`, in UTF-16 code units.
    pub fn choose_suggestion(&self, index: usize, from: usize, to: usize) -> Call<()> {
        let args = json!({ "index": index, "from": from, "to": to });
        self.call(Method::ChooseSuggestion, args)
    }

    /// What the plugin adds to the context menu of a file or folder. `Plugin::close_menu` ends it.
    pub fn file_menu(&self, path: &crate::VaultPath) -> Call<Option<Menu>> {
        self.call(Method::FileMenu, json!({ "path": path }))
    }

    /// What the plugin adds to the context menu of the text of the note at `path`.
    pub fn editor_menu(&self, path: &crate::VaultPath) -> Call<Option<Menu>> {
        self.call(Method::EditorMenu, json!({ "path": path }))
    }

    /// Tells the plugin that its menu is closed, with the index of the item that the user chose.
    pub fn close_menu(&self, id: u32, chosen: Option<usize>) -> Call<()> {
        self.call(Method::CloseMenu, json!({ "id": id, "chosen": chosen }))
    }

    pub fn disable(&self) -> Call<()> {
        self.call(Method::Disable, Value::Null)
    }

    /// Tells the plugin what happened. Events that it has no permission for do not reach it.
    pub fn send(&self, event: HostEvent) {
        self.post(Input::Event(event));
    }

    fn post(&self, input: Input) {
        if self.inbox.send(input).is_err() {
            log::debug!("plugin {} has stopped", self.id);
        }
    }

    fn call<T>(&self, method: Method, args: Value) -> Call<T> {
        let (result, receiver) = async_channel::bounded(1);
        let id = self.next_call.fetch_add(1, Ordering::Relaxed);
        self.calls.add(id, result);
        self.post(Input::Call { id, method, args });
        Call {
            receiver,
            calls: Arc::clone(&self.calls),
            marker: PhantomData,
        }
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.interrupt.drop_plugin();
        self.post(Input::Dropped);
    }
}

/// The result of a call into a plugin, which arrives when the plugin's code settles.
#[must_use = "a call reports failures only through its result"]
pub struct Call<T> {
    receiver: async_channel::Receiver<CallResult>,
    calls: Arc<Calls>,
    marker: PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned> Call<T> {
    pub async fn wait(self) -> Result<T, PluginError> {
        let received = self.receiver.recv().await;
        self.finish(received)
    }

    /// Must not run on a thread that draws the interface.
    pub fn wait_blocking(self) -> Result<T, PluginError> {
        let received = self.receiver.recv_blocking();
        self.finish(received)
    }

    fn finish(
        &self,
        received: Result<CallResult, async_channel::RecvError>,
    ) -> Result<T, PluginError> {
        let Ok(result) = received else {
            let reason = self.calls.ended.get().cloned();
            return Err(PluginError::Stopped(reason.unwrap_or(StopReason::Dropped)));
        };
        serde_json::from_value(result?)
            .map_err(|error| PluginError::Stopped(StopReason::Protocol(error.to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_that_panics_lets_its_callers_go() {
        let calls = Arc::new(Calls::default());
        let (sender, receiver) = async_channel::bounded(1);
        calls.add(1, sender);
        let call = Call::<()> {
            receiver,
            calls: Arc::clone(&calls),
            marker: PhantomData,
        };
        let ending = Ending(Arc::new(Context {
            id: PluginId::parse("test").unwrap(),
            kind: PluginKind::Obsidian,
            permissions: Permissions::all(),
            limits: Limits::default(),
            platform: crate::plugin_tests::platform(),
            host: Arc::new(crate::MemoryHost::default()),
            database: Mutex::default(),
            calls,
        }));
        let thread = thread::spawn(move || {
            let _ending = ending;
            panic!("on purpose");
        });
        assert!(thread.join().is_err());
        assert!(matches!(
            call.wait_blocking(),
            Err(PluginError::Stopped(StopReason::Engine(_)))
        ));
    }
}
