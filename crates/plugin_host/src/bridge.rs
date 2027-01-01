//! Answers the guest. Everything that plugin code can ask for passes through here, so this is where
//! permissions and paths are checked.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

use plugin_manifest::{Permission, Permissions, PluginId};
use rustc_hash::FxHashMap;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    computed_style::{self, Styles},
    database::{Database, DatabaseClient},
    dom::{Document, NodeId},
    engine::Limits,
    host::{
        Contents, DeleteTarget, FileTimes, Host, HostError, HostEvent, HostResult, HttpRequest,
        Notification, PluginEvent, VaultEntry, Viewport, WriteMode,
    },
    plugin::{Calls, Input, Platform, PluginError, PluginKind, StopReason},
    protocol::{GuestMessage, Query, Request, Topic},
    reply::{self, Payload, Reply},
    session::Program,
    timers::Timers,
    vault_path::VaultPath,
    worker::{MAX_WORKERS, Worker, WorkerSignal},
};

const NOTIFICATION_WINDOW: Duration = Duration::from_secs(30);
const NOTIFICATIONS_PER_WINDOW: usize = 3;
const MAX_NOTIFICATION_TITLE: usize = 500;

/// What a plugin's runtime and its workers share.
pub(crate) struct Context {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) permissions: Permissions,
    pub(crate) limits: Limits,
    pub(crate) platform: Platform,
    pub(crate) host: Arc<dyn Host>,
    /// Opened when one of the runtimes first uses `indexedDB`.
    pub(crate) database: Mutex<Option<Arc<Database>>>,
    pub(crate) calls: Arc<Calls>,
}

impl Context {
    /// Ends the plugin for the application, once. Its threads may still run for a while, but they
    /// reach nothing any more, and its databases are free for its next start.
    pub(crate) fn end(&self, reason: StopReason) {
        if !self.calls.end(reason.clone()) {
            return;
        }
        let database = self.database.lock();
        if let Some(database) = &*database.unwrap_or_else(PoisonError::into_inner) {
            database.close();
        }
        self.host.event(&self.id, PluginEvent::Stopped(reason));
    }

    fn require_running(&self) -> HostResult<()> {
        if self.calls.have_ended() {
            return Err(HostError::Failed("the plugin has stopped".to_owned()));
        }
        Ok(())
    }

    fn database(&self) -> HostResult<Arc<Database>> {
        let mut database = self.database.lock().unwrap_or_else(PoisonError::into_inner);
        self.require_running()?;
        if let Some(database) = &*database {
            return Ok(database.clone());
        }
        let opened = Arc::new(Database::open(self.host.database_location(&self.id)?)?);
        Ok(database.insert(opened).clone())
    }
}

/// Which runtime a bridge serves.
pub(crate) enum Side {
    Plugin {
        document: Arc<Mutex<Document>>,
        styles: Box<RefCell<Styles>>,
    },
    Worker {
        id: u32,
        owner: mpsc::Sender<Input>,
    },
}

pub(crate) struct Bridge {
    pub(crate) context: Arc<Context>,
    side: Side,
    folder: VaultPath,
    inbox: mpsc::Sender<Input>,
    workers: RefCell<FxHashMap<u32, Worker>>,
    closing: Cell<bool>,
    started: Instant,
    pub(crate) timers: RefCell<Timers>,
    subscriptions: RefCell<Vec<Topic>>,
    notifications: RefCell<VecDeque<Instant>>,
    violation: Cell<Option<StopReason>>,
    database: OnceCell<DatabaseClient>,
    dark_mode: Cell<bool>,
    viewport: Cell<Viewport>,
}

impl Bridge {
    pub(crate) fn new(context: Arc<Context>, side: Side, inbox: mpsc::Sender<Input>) -> Self {
        Self {
            folder: VaultPath::of_plugin(&context.id),
            database: OnceCell::new(),
            dark_mode: Cell::new(context.platform.dark_mode),
            viewport: Cell::new(context.platform.viewport),
            context,
            side,
            inbox,
            workers: RefCell::default(),
            closing: Cell::new(false),
            started: Instant::now(),
            timers: RefCell::default(),
            subscriptions: RefCell::default(),
            notifications: RefCell::default(),
            violation: Cell::new(None),
        }
    }

    pub(crate) fn event(&self, event: PluginEvent) {
        if self.context.calls.have_ended() {
            return;
        }
        match &self.side {
            Side::Plugin { .. } => self.context.host.event(&self.context.id, event),
            Side::Worker { .. } => self.signal(WorkerSignal::Event(event)),
        }
    }

    fn signal(&self, signal: WorkerSignal) {
        let Side::Worker { id, owner } = &self.side else {
            return self.violate("only a worker has an owner".to_owned());
        };
        if owner.send(Input::Worker { id: *id, signal }).is_err() {
            log::debug!("worker {id} outlived its plugin");
        }
    }

    pub(crate) fn is_worker(&self) -> bool {
        matches!(self.side, Side::Worker { .. })
    }

    /// Whether a worker asked to end.
    pub(crate) fn is_closing(&self) -> bool {
        self.closing.get()
    }

    /// Carries a serialized value to a worker, or to the owner of this one.
    pub(crate) fn post(&self, to: u32, message: Vec<u8>) {
        if self.is_worker() {
            self.signal(WorkerSignal::Message(message));
        } else if let Some(worker) = self.workers.borrow().get(&to) {
            worker.post(message);
        }
    }

    pub(crate) fn has_worker(&self, id: u32) -> bool {
        self.workers.borrow().contains_key(&id)
    }

    pub(crate) fn forget_worker(&self, id: u32) {
        self.workers.borrow_mut().remove(&id);
    }

    pub(crate) fn stop_workers(&self) {
        self.workers.borrow_mut().clear();
    }

    fn start_worker(&self, id: u32, program: Program) -> HostResult<Value> {
        let mut workers = self.workers.borrow_mut();
        if workers.len() >= MAX_WORKERS {
            return Err(HostError::Invalid(format!(
                "a plugin can have {MAX_WORKERS} workers at once"
            )));
        }
        if workers.contains_key(&id) {
            return Err(HostError::Invalid(format!("worker {id} already runs")));
        }
        let context = Arc::clone(&self.context);
        let worker = Worker::spawn(context, id, program, self.inbox.clone())
            .map_err(|error| HostError::Failed(error.to_string()))?;
        workers.insert(id, worker);
        Ok(Value::Null)
    }

    pub(crate) fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1_000.0
    }

    /// The reason to stop a plugin whose messages cannot be trusted any more.
    pub(crate) fn take_violation(&self) -> Option<StopReason> {
        self.violation.take()
    }

    pub(crate) fn receives(&self, topic: Topic) -> bool {
        self.has(topic.permission())
            && (self.context.kind == PluginKind::Obsidian
                || self.subscriptions.borrow().contains(&topic))
    }

    pub(crate) fn has(&self, permission: Permission) -> bool {
        self.context.permissions.contains(permission)
    }

    pub(crate) fn require(&self, permission: Permission) -> HostResult<()> {
        if self.has(permission) {
            Ok(())
        } else {
            Err(HostError::PermissionDenied(permission))
        }
    }

    /// Other plugins' code and data and the state of Pitaya are closed to a plugin.
    fn reachable(&self, path: VaultPath) -> HostResult<VaultPath> {
        if self.is_reachable(&path) {
            Ok(path)
        } else {
            Err(HostError::Protected(path))
        }
    }

    /// For everything that changes a file or a folder. Hermes keeps the code of plugins in, and git
    /// must not run it outside.
    fn changeable(&self, path: VaultPath) -> HostResult<VaultPath> {
        if path.is_run_by_git() {
            return Err(HostError::RunByGit(path));
        }
        self.reachable(path)
    }

    /// For a file. One with the name `.git` leads git to another repository.
    fn writable(&self, path: VaultPath) -> HostResult<VaultPath> {
        if path.is_repository() {
            return Err(HostError::RunByGit(path));
        }
        self.changeable(path)
    }

    fn movable(&self, from: VaultPath, to: VaultPath) -> HostResult<(VaultPath, VaultPath)> {
        if to.can_become_run_by_git() {
            return Err(HostError::RunByGit(to));
        }
        Ok((self.writable(from)?, self.reachable(to)?))
    }

    fn is_reachable(&self, path: &VaultPath) -> bool {
        path.is_open_to(&self.context.id)
    }

    pub(crate) fn query(&self, message: &str) -> String {
        let answer = serde_json::from_str(message)
            .map_err(|error| HostError::Invalid(error.to_string()))
            .and_then(|query| self.answer(query));
        match answer {
            Ok(value) => json!({ "ok": value }).to_string(),
            Err(error) => reply::failure(&error).to_string(),
        }
    }

    fn answer(&self, query: Query) -> HostResult<Value> {
        self.context.require_running()?;
        for &permission in query.permissions() {
            self.require(permission)?;
        }
        if self.is_worker() {
            return Err(HostError::Unsupported("this in a worker"));
        }
        let Context {
            id: plugin, host, ..
        } = &*self.context;
        match query {
            Query::VaultEntries => {
                let mut entries = host.vault_entries()?;
                entries.retain(|entry| !entry.path.is_config());
                to_value(entries)
            }
            Query::Metadata { path } => to_value(host.metadata(&self.reachable(path)?)?),
            Query::Links => to_value(host.links()?),
            Query::LinkTarget { link, source } => to_value(host.link_target(&link, &source)?),
            Query::LinkText { path } => to_value(host.link_text(&path)?),
            Query::Tags => to_value(host.tags()?),
            Query::EditorState => to_value(host.editor()?),
            Query::Edit { edit } => to_value(host.edit(edit)?),
            Query::Insert {
                text,
                replace_selection,
            } => to_value(host.insert_text(&text, replace_selection)?),
            Query::EditorCommand { command } => to_value(host.run_editor_command(command)?),
            Query::Reveal { from, to, center } => to_value(host.reveal_text(from..to, center)?),
            Query::IconNames => to_value(host.icon_names()?),
            Query::WorkspaceState => to_value(host.workspace()?),
            Query::ThemeName => to_value(host.theme_name()?),
            Query::Bookmarks => to_value(host.bookmarks()?),
            Query::Subscribe { topic } => {
                self.subscriptions.borrow_mut().push(topic);
                Ok(Value::Null)
            }
            Query::LayoutBoxes { nodes } => to_value(host.layout_boxes(plugin, &nodes)?),
            Query::EnabledPlugins => to_value(host.enabled_plugins()?),
            Query::Secret { id } => to_value(host.secret(&id)?),
            Query::SetSecret { id, secret } => {
                if !is_secret_id(&id) {
                    return Err(HostError::Invalid(format!(
                        "\"{id}\" has to be lowercase letters, digits and dashes"
                    )));
                }
                to_value(host.set_secret(&id, secret)?)
            }
            Query::SecretIds => to_value(host.secret_ids()?),
            Query::StoredValue { key } => to_value(host.stored_value(plugin, &key)?),
            Query::StoreValue { key, value } => to_value(host.store_value(plugin, &key, value)?),
            Query::StoredKeys => to_value(host.stored_keys(plugin)?),
            Query::AddProcessor(processor) => {
                self.event(PluginEvent::ProcessorAdded(processor));
                Ok(Value::Null)
            }
            Query::ThemeSheets => to_value(host.style_sheets()?),
            Query::StyleProperty { node, name } => to_value(self.style_property(node, &name)?),
            Query::StyleNames => to_value(computed_style::names().collect::<Vec<_>>()),
            Query::SectionInfo { id } => to_value(host.section_info(plugin, id)?),
            Query::StartWorker {
                id,
                url,
                name,
                source,
            } => self.start_worker(id, Program::Worker { url, name, source }),
            Query::TerminateWorker { id } => {
                self.forget_worker(id);
                Ok(Value::Null)
            }
        }
    }

    /// Remembers what the plugin's styles depend on.
    pub(crate) fn follow(&self, event: &HostEvent) {
        match event {
            HostEvent::ThemeChanged { dark_mode, .. } => self.dark_mode.set(*dark_mode),
            HostEvent::ViewportChanged(viewport) => self.viewport.set(*viewport),
            _ => return,
        }
        if let Side::Plugin { styles, .. } = &self.side {
            styles.borrow_mut().forget_application();
        }
    }

    /// Without `theme:read` the values come from the plugin's own sheets alone.
    fn style_property(&self, node: NodeId, name: &str) -> HostResult<Option<String>> {
        let Side::Plugin { document, styles } = &self.side else {
            return Err(HostError::Unsupported("styles in a worker"));
        };
        let mut styles = styles.borrow_mut();
        if !styles.has_application_sheets() {
            let sheets = if self.has(Permission::ThemeRead) {
                self.context.host.style_sheets()?
            } else {
                Vec::new()
            };
            styles.set_application_sheets(sheets);
        }
        let document = document.lock().unwrap_or_else(PoisonError::into_inner);
        let environment = computed_style::environment(self.viewport.get(), self.dark_mode.get());
        Ok(styles.property(&document, node, name, environment))
    }

    pub(crate) fn request(&self, id: u32, message: &str, body: Option<Vec<u8>>) {
        let result = serde_json::from_str(message)
            .map_err(|error| HostError::Invalid(error.to_string()))
            .and_then(|request| self.start(id, request, body));
        if let Err(error) = result {
            self.reply::<()>(id, reply::json_value).send(Err(error));
        }
    }

    fn database(&self) -> HostResult<&DatabaseClient> {
        if self.database.get().is_none() {
            let client = DatabaseClient::new(self.context.database()?);
            return Ok(self.database.get_or_init(|| client));
        }
        self.database
            .get()
            .ok_or_else(|| HostError::Failed("the database is gone".to_owned()))
    }

    fn reply<T>(
        &self,
        id: u32,
        convert: impl FnOnce(HostResult<T>) -> HostResult<Payload> + Send + 'static,
    ) -> Reply<T> {
        Reply::new(id, self.inbox.clone(), convert)
    }

    fn start(&self, id: u32, request: Request, body: Option<Vec<u8>>) -> HostResult<()> {
        self.context.require_running()?;
        if let Some(permission) = request.permission() {
            self.require(permission)?;
        }
        let is_for_workers = matches!(
            request,
            Request::Http { .. }
                | Request::BeginTransaction { .. }
                | Request::RunTransaction { .. }
                | Request::FinishTransaction { .. }
        );
        if self.is_worker() && !is_for_workers {
            return Err(HostError::Unsupported("this in a worker"));
        }
        let host = &self.context.host;
        match request {
            Request::Read { path } => {
                host.read(self.reachable(path)?, self.reply(id, reply::text));
            }
            Request::ReadBinary { path } => {
                host.read(self.reachable(path)?, self.reply(id, reply::binary));
            }
            Request::Write {
                path,
                text,
                mode,
                times,
            } => host.write(
                self.writable(path)?,
                Contents::Text(text),
                mode,
                times,
                self.reply(id, reply::json_value),
            ),
            Request::WriteBinary { path, mode, times } => host.write(
                self.writable(path)?,
                Contents::Binary(body.unwrap_or_default()),
                mode,
                times,
                self.reply(id, reply::json_value),
            ),
            Request::CreateFolder { path } => {
                host.create_folder(self.changeable(path)?, self.reply(id, reply::json_value));
            }
            Request::Rename { from, to } => {
                let (from, to) = self.movable(from, to)?;
                host.rename(from, to, self.reply(id, reply::json_value));
            }
            Request::Move { from, to } => {
                let (from, to) = self.movable(from, to)?;
                host.rename_with_links(from, to, self.reply(id, reply::json_value));
            }
            Request::Delete { path, to } => {
                let path = self.writable(path)?;
                if path.is_root() {
                    return Err(HostError::Invalid("the vault cannot be deleted".to_owned()));
                }
                host.delete(path, to, self.reply(id, reply::json_value));
            }
            // Like `vault.list`, this hides Pitaya's files. The folders above the plugin's own are
            // no secret, and plugins look for them before they create a file.
            Request::Stat { path } => {
                if self.folder.starts_with(&path) || self.is_reachable(&path) {
                    host.stat(path, self.reply(id, reply::json_value));
                } else {
                    self.reply::<()>(id, reply::json_value).send(Ok(()));
                }
            }
            Request::List { path } => {
                let hides_config = path.is_root();
                let convert = move |result: HostResult<Vec<VaultEntry>>| {
                    let mut entries = result?;
                    entries.retain(|entry| !(hides_config && entry.path.is_config()));
                    reply::json_value(Ok(entries))
                };
                host.list(self.reachable(path)?, self.reply(id, convert));
            }
            Request::ReadData { name } => {
                host.read(self.data_file(&name)?, self.reply(id, reply::optional_text));
            }
            Request::WriteData { name, text } => {
                self.save(id, self.writable(self.data_file(&name)?)?, text);
            }
            Request::DeleteData { name } => host.delete(
                self.writable(self.data_file(&name)?)?,
                DeleteTarget::Nowhere,
                self.reply(id, |result| match result {
                    Err(HostError::NotFound(_)) => reply::json_value(Ok(())),
                    result => reply::json_value(result),
                }),
            ),
            Request::ReadSettings => {
                host.read(self.settings_file()?, self.reply(id, reply::optional_json))
            }
            Request::WriteSettings { values } => {
                let text = serde_json::to_string_pretty(&values)
                    .map_err(|error| HostError::Failed(error.to_string()))?;
                self.save(id, self.settings_file()?, text);
            }
            Request::BeginTransaction { transaction, write } => {
                let reply = self.reply(id, reply::json_value);
                self.database()?.begin(transaction, write, reply);
            }
            Request::RunTransaction {
                transaction,
                operations,
            } => {
                let body = body.unwrap_or_default();
                let reply = self.reply(id, reply::payload);
                self.database()?.run(transaction, operations, body, reply);
            }
            Request::FinishTransaction {
                transaction,
                commit,
            } => {
                let reply = self.reply(id, reply::json_value);
                self.database()?.finish(transaction, commit, reply);
            }
            Request::Http {
                url,
                method,
                headers,
            } => {
                require_scheme(&url, &["http", "https"])?;
                let request = HttpRequest {
                    url,
                    method,
                    headers,
                    body,
                };
                host.send_http(request, self.reply(id, reply::http));
            }
            Request::RenderMarkdown {
                markdown,
                source_path,
            } => host.render_markdown(markdown, source_path, self.reply(id, reply::json_value)),
            Request::OpenFile {
                path,
                target,
                new_tab,
            } => host.open_file(
                self.reachable(path)?,
                target,
                new_tab,
                self.reply(id, reply::json_value),
            ),
            Request::OpenMarkdown {
                title,
                content,
                target,
                new_tab,
            } => host.open_markdown(
                title,
                content,
                target,
                new_tab,
                self.reply(id, reply::json_value),
            ),
            Request::SetBookmark { path, bookmarked } => {
                let is_note = path
                    .name()
                    .rsplit_once('.')
                    .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("md"));
                if path.is_config() || !is_note {
                    return Err(HostError::Invalid(
                        "only Markdown files inside the vault can be bookmarked".to_owned(),
                    ));
                }
                host.set_bookmark(path, bookmarked, self.reply(id, reply::json_value));
            }
            Request::ReadClipboard => host.read_clipboard(self.reply(id, reply::json_value)),
            Request::WriteClipboard { text } => {
                host.write_clipboard(text, self.reply(id, reply::json_value));
            }
            Request::OpenExternal { url } => {
                require_scheme(&url, &["http", "https", "mailto", "obsidian"])?;
                host.open_external(url, self.reply(id, reply::json_value));
            }
            Request::NotificationPermission => {
                host.notification_permission(self.reply(id, reply::json_value));
            }
            Request::Notify { notification } => self.notify(id, notification),
        }
        Ok(())
    }

    fn save(&self, id: u32, path: VaultPath, text: String) {
        self.context.host.write(
            path,
            Contents::Text(text),
            WriteMode::Upsert,
            FileTimes::default(),
            self.reply(id, reply::json_value),
        );
    }

    /// Obsidian plugins keep one `data.json` beside the bundle. Pitaya plugins get a folder.
    fn data_file(&self, name: &str) -> HostResult<VaultPath> {
        let folder = match self.context.kind {
            PluginKind::Obsidian => self.folder.clone(),
            PluginKind::Pitaya => self.join("data")?,
        };
        let path = folder
            .join(name)
            .map_err(|error| HostError::Invalid(error.to_string()))?;
        if path == folder {
            return Err(HostError::Invalid("the data file has no name".to_owned()));
        }
        Ok(path)
    }

    fn settings_file(&self) -> HostResult<VaultPath> {
        self.join("settings.json")
    }

    fn join(&self, name: &str) -> HostResult<VaultPath> {
        self.folder
            .join(name)
            .map_err(|error| HostError::Invalid(error.to_string()))
    }

    fn notify(&self, id: u32, notification: Notification) {
        if notification.title.trim().is_empty() || notification.title.len() > MAX_NOTIFICATION_TITLE
        {
            self.refuse_notification(id, "invalid");
            return;
        }
        let now = Instant::now();
        let mut sent = self.notifications.borrow_mut();
        while sent
            .front()
            .is_some_and(|&at| now.duration_since(at) >= NOTIFICATION_WINDOW)
        {
            sent.pop_front();
        }
        if sent.len() >= NOTIFICATIONS_PER_WINDOW {
            self.refuse_notification(id, "rate-limited");
            return;
        }
        sent.push_back(now);
        self.context.host.notify(
            &self.context.id,
            notification,
            self.reply(id, move |result| match result {
                Ok(()) => Ok((json!({ "delivered": true }), None)),
                Err(HostError::Unsupported(_)) => {
                    Ok((json!({ "delivered": false, "reason": "unsupported" }), None))
                }
                Err(error) => Err(error),
            }),
        );
    }

    fn refuse_notification(&self, id: u32, reason: &str) {
        let result = json!({ "delivered": false, "reason": reason });
        self.reply(id, reply::json_value).send(Ok(result));
    }

    pub(crate) fn emit(&self, message: &str) {
        match serde_json::from_str(message) {
            Ok(message) => self.receive(message),
            Err(error) => self.violate(format!("a message is malformed: {error}")),
        }
    }

    pub(crate) fn deny(&self, call: u32, error: HostError) {
        self.context
            .calls
            .answer(call, Err(PluginError::Denied(error)));
    }

    fn violate(&self, message: String) {
        self.violation.set(Some(StopReason::Protocol(message)));
    }

    fn receive(&self, message: GuestMessage) {
        let Side::Plugin { document, .. } = &self.side else {
            return self.receive_from_worker(message);
        };
        self.event(match message {
            GuestMessage::Result { id, ok, error } => {
                let result = error.map_or(Ok(ok), |failure| Err(PluginError::Thrown(failure)));
                self.context.calls.answer(id, result);
                return;
            }
            GuestMessage::Dom { ops } => {
                let mutations = match ops.decode() {
                    Ok(mutations) => mutations,
                    Err(error) => return self.violate(error.to_string()),
                };
                let mut document = document.lock().unwrap_or_else(PoisonError::into_inner);
                for mutation in &mutations {
                    if let Err(error) = document.apply(mutation) {
                        return self.violate(error.to_string());
                    }
                }
                drop(document);
                PluginEvent::DomChanged(mutations)
            }
            GuestMessage::CommandAdded { command } => PluginEvent::CommandAdded(command),
            GuestMessage::CommandRemoved { id } => PluginEvent::CommandRemoved { id },
            GuestMessage::RibbonAdded { icon, title, node } => {
                PluginEvent::RibbonIconAdded { icon, title, node }
            }
            GuestMessage::StatusBarAdded { node, side } => {
                PluginEvent::StatusBarItemAdded { node, side }
            }
            GuestMessage::MenuShown { menu } => PluginEvent::MenuShown(menu),
            GuestMessage::SettingTabAdded { name } => PluginEvent::SettingTabAdded { name },
            GuestMessage::SettingsRequested => PluginEvent::SettingsRequested,
            GuestMessage::LayoutObserved { is_observing } => {
                PluginEvent::LayoutObserved { is_observing }
            }
            GuestMessage::LinkHandlerAdded { action } => PluginEvent::LinkHandlerAdded { action },
            GuestMessage::ViewAdded { view_type } => PluginEvent::ViewAdded { view_type },
            GuestMessage::ViewRemoved { view_type } => PluginEvent::ViewRemoved { view_type },
            GuestMessage::ExtensionsAdded {
                extensions,
                view_type,
            } => PluginEvent::ExtensionsAdded {
                extensions,
                view_type,
            },
            GuestMessage::SuggestsAdded => PluginEvent::SuggestsAdded,
            GuestMessage::AddsToMenu { menu } => PluginEvent::AddsToMenu(menu),
            GuestMessage::ProcessorRemoved { id } => PluginEvent::ProcessorRemoved { id },
            GuestMessage::LeafOpened { leaf } => PluginEvent::LeafOpened(leaf),
            GuestMessage::LeafRevealed { id } => PluginEvent::LeafRevealed { id },
            GuestMessage::LeafClosed { id } => PluginEvent::LeafClosed { id },
            GuestMessage::ViewRequested { view, target } => {
                PluginEvent::ViewRequested { view, target }
            }
            GuestMessage::ModalOpened { id, view, title } => {
                PluginEvent::ModalOpened { id, view, title }
            }
            GuestMessage::ViewChanged { id, content } => PluginEvent::ViewChanged { id, content },
            GuestMessage::ViewClosed { id } => PluginEvent::ViewClosed { id },
            GuestMessage::StatusItemsChanged { items } => PluginEvent::StatusItemsChanged(items),
            GuestMessage::Contributions { contributions } => {
                PluginEvent::Contributed(contributions)
            }
            GuestMessage::TextRulesChanged { are_on } => PluginEvent::TextRulesChanged { are_on },
            GuestMessage::SectionChanged { id } => PluginEvent::SectionChanged { id },
            GuestMessage::FoldsAdded => PluginEvent::FoldsAdded,
            GuestMessage::CommandFailed { name, reason } => {
                PluginEvent::CommandFailed { name, reason }
            }
            GuestMessage::Notice { id, text, duration } => {
                PluginEvent::NoticeShown { id, text, duration }
            }
            GuestMessage::NoticeHidden { id } => PluginEvent::NoticeHidden { id },
            GuestMessage::MissingApi { name } => PluginEvent::MissingApi { name },
            GuestMessage::Error { failure } => PluginEvent::Failed(failure),
            GuestMessage::Console { level, text } => PluginEvent::Console { level, text },
            GuestMessage::Close => {
                return self.violate("only a worker can close itself".to_owned());
            }
        });
    }

    /// A worker has no document, commands or views, so few messages make sense from it.
    fn receive_from_worker(&self, message: GuestMessage) {
        match message {
            GuestMessage::MissingApi { name } => self.event(PluginEvent::MissingApi { name }),
            GuestMessage::Console { level, text } => {
                self.event(PluginEvent::Console { level, text });
            }
            GuestMessage::Error { failure } => self.signal(WorkerSignal::Failed(failure)),
            GuestMessage::Close => self.closing.set(true),
            _ => self.violate("a worker sent a message of a plugin".to_owned()),
        }
    }
}

fn is_secret_id(id: &str) -> bool {
    id.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

fn to_value(value: impl Serialize) -> HostResult<Value> {
    serde_json::to_value(value).map_err(|error| HostError::Failed(error.to_string()))
}

fn require_scheme(url: &str, allowed: &[&str]) -> HostResult<()> {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme);
    if scheme.is_some_and(|scheme| allowed.iter().any(|name| scheme.eq_ignore_ascii_case(name))) {
        Ok(())
    } else {
        Err(HostError::Invalid(format!("\"{url}\" cannot be opened")))
    }
}
