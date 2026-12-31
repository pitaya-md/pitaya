//! The application as plugins see it. Everything here runs on the threads of plugins: it answers
//! from memory and the disk, or asks the main thread and waits for a moment. The main thread never
//! waits for a plugin.

use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, mpsc},
    time::Duration,
};

use async_channel::Sender;
use gpui::{App, AppContext, BackgroundExecutor, Context};
use native_ui::NotificationPermission as SystemPermission;
use notes_index::{Bookmarks, Snapshot};
use parking_lot::RwLock;
use plugin_host::{
    Bookmark, Contents, DatabaseLocation, DeleteTarget, EditorCommand, EditorEdit, EditorState,
    FileMetadata, FileTimes, Host, HostError, HostResult, HttpRequest, HttpResponse, LayoutBox,
    Links, Notification, NotificationPermission, OpenTarget, PluginEvent, PluginId, Reply,
    SectionInfo, VaultEntry, VaultPath, WorkspaceState, WriteMode, dom::NodeId,
};
use vault::Vault;

use crate::{
    files::{Files, failure, plugin_path},
    plugins::Plugins,
    secrets::{SecretKeeper, Secrets},
    storage::Storage,
    web::Web,
};

/// How long a plugin waits for an answer of the main thread, which may be busy with a frame.
const PATIENCE: Duration = Duration::from_secs(2);

/// How long a plugin waits for a frame. None comes while the window is hidden.
const FRAME_PATIENCE: Duration = Duration::from_millis(250);

type Action = dyn FnOnce(&mut Plugins, &mut Context<Plugins>) + Send;

/// Something for the main thread, in the order in which plugins asked for it.
pub(crate) enum Message {
    /// The number tells the runs of a plugin apart that was stopped and started again.
    Event(PluginId, u32, PluginEvent),
    Run(Box<Action>),
}

/// What the hosts of all plugins of a vault have in common.
pub(crate) struct Shared {
    files: Arc<Files>,
    /// The one place where plugins learn about links and tags.
    index: RwLock<Option<Snapshot>>,
    look: RwLock<Look>,
    storage: Storage,
    secrets: Secrets,
    web: Web,
    messages: Sender<Message>,
    executor: BackgroundExecutor,
}

/// The host of one run of a plugin.
pub(crate) struct AppHost {
    shared: Arc<Shared>,
    run: u32,
}

/// The theme as plugins read it.
#[derive(Clone, Default)]
pub(crate) struct Look {
    pub(crate) name: String,
    pub(crate) sheets: Vec<Arc<str>>,
}

impl Shared {
    pub(crate) fn new(
        vault: Vault,
        keeper: SecretKeeper,
        look: Look,
        messages: Sender<Message>,
        executor: BackgroundExecutor,
    ) -> Self {
        Self {
            storage: Storage::new(vault.clone(), executor.clone()),
            secrets: Secrets::new(vault.clone(), keeper),
            web: Web::default(),
            files: Arc::new(Files::new(vault)),
            index: RwLock::default(),
            look: RwLock::new(look),
            messages,
            executor,
        }
    }

    pub(crate) fn storage(&self) -> &Storage {
        &self.storage
    }

    pub(crate) fn files(&self) -> &Arc<Files> {
        &self.files
    }

    /// Whether the vault is still open.
    pub(crate) fn send(&self, message: Message) -> bool {
        self.messages.try_send(message).is_ok()
    }

    pub(crate) fn set_index(&self, index: Snapshot) {
        *self.index.write() = Some(index);
    }

    fn index(&self) -> HostResult<Snapshot> {
        let index = self.index.read().clone();
        index.ok_or(HostError::Unsupported("links before the vault is read"))
    }

    pub(crate) fn set_look(&self, look: Look) {
        *self.look.write() = look;
    }
}

impl AppHost {
    pub(crate) fn new(shared: Arc<Shared>, run: u32) -> Self {
        Self { shared, run }
    }

    fn tell(&self, message: Message) -> HostResult<()> {
        if self.shared.send(message) {
            Ok(())
        } else {
            Err(HostError::Failed("the vault is closed".to_owned()))
        }
    }

    fn run(
        &self,
        action: impl FnOnce(&mut Plugins, &mut Context<Plugins>) + Send + 'static,
    ) -> HostResult<()> {
        self.tell(Message::Run(Box::new(action)))
    }

    /// Asks the main thread, and holds up only the plugin until the answer is there.
    fn ask<R: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Plugins, &mut Context<Plugins>) -> HostResult<R> + Send + 'static,
    ) -> HostResult<R> {
        let (sender, answer) = mpsc::sync_channel(1);
        self.run(move |plugins, cx| {
            if sender.send(question(plugins, cx)).is_err() {
                log::warn!("a plugin did not wait for an answer");
            }
        })?;
        answer
            .recv_timeout(PATIENCE)
            .map_err(|_| HostError::Failed("the application did not answer in time".to_owned()))?
    }

    /// Lets the main thread start something, and answers when it cannot.
    fn hand_over<R: Send + 'static>(
        &self,
        reply: Reply<R>,
        action: impl FnOnce(Reply<R>, &mut Plugins, &mut Context<Plugins>) + Send + 'static,
    ) {
        // Dropping the reply fails the request, so a closed vault needs nothing here.
        self.run(move |plugins, cx| action(reply, plugins, cx)).ok();
    }

    /// Works on files away from the plugin's thread.
    fn with_files<R: Send + 'static>(
        &self,
        reply: Reply<R>,
        work: impl FnOnce(&Files) -> HostResult<R> + Send + 'static,
    ) {
        let files = Arc::clone(&self.shared.files);
        let work = async move { reply.send(work(&files)) };
        self.shared.executor.spawn(work).detach();
    }

    fn text(&self, path: &VaultPath) -> HostResult<Option<Arc<str>>> {
        if path.is_config() || !path.name().to_ascii_lowercase().ends_with(".md") {
            return Ok(None);
        }
        match self
            .shared
            .files
            .vault()
            .read(&self.shared.files.locate(path)?)
        {
            Ok(note) => Ok(Some(note.text)),
            Err(vault::Error::NotFound(_) | vault::Error::NotUtf8(_)) => Ok(None),
            Err(error) => Err(failure(path, error)),
        }
    }
}

const fn missing<R>(what: &'static str) -> HostResult<R> {
    Err(HostError::Unsupported(what))
}

pub(crate) fn plugin_bookmarks(bookmarks: &Bookmarks) -> Vec<Bookmark> {
    let bookmarks = bookmarks.items().iter().filter_map(|bookmark| {
        let added_at = bookmark.added_at.as_f64().unwrap_or_default();
        Some(Bookmark {
            path: plugin_path(&bookmark.path)?,
            added_at: added_at as u64,
        })
    });
    bookmarks.collect()
}

impl Host for AppHost {
    fn vault_entries(&self) -> HostResult<Vec<VaultEntry>> {
        Ok(self.shared.files.entries())
    }

    fn metadata(&self, path: &VaultPath) -> HostResult<Option<FileMetadata>> {
        let text = self.text(path)?;
        Ok(text.map(|text| plugin_notes::metadata(&text)))
    }

    fn links(&self) -> HostResult<Links> {
        let mut links = Links::default();
        let index = self.shared.index.read().clone();
        for (path, note) in index.iter().flat_map(Snapshot::notes) {
            let Some(source) = plugin_path(path) else {
                continue;
            };
            let mut resolved = BTreeMap::new();
            let mut unresolved = BTreeMap::new();
            for link in note.links() {
                let target = index.as_ref().and_then(|index| index.follow(&link, path));
                let count: &mut u32 = match target {
                    Some(target) => resolved.entry(target.to_string()).or_default(),
                    None if link.target.contains("://") => continue,
                    None => unresolved.entry(link.target.to_owned()).or_default(),
                };
                *count += 1;
            }
            links.resolved.insert(source.clone(), resolved);
            links.unresolved.insert(source, unresolved);
        }
        Ok(links)
    }

    fn link_target(&self, link: &str, source: &VaultPath) -> HostResult<Option<VaultPath>> {
        let index = self.shared.index()?;
        let source = self.shared.files.locate(source)?;
        let target = index.follow_wiki_link(link, &source);
        Ok(target.and_then(plugin_path))
    }

    fn link_text(&self, path: &VaultPath) -> HostResult<Option<String>> {
        let path = self.shared.files.locate(path)?;
        Ok(self.shared.index()?.link_text(&path))
    }

    fn tags(&self) -> HostResult<BTreeMap<String, u32>> {
        let index = self.shared.index.read();
        let tags = index.iter().flat_map(Snapshot::tags);
        Ok(tags
            .map(|(tag, count)| {
                let count = u32::try_from(count).unwrap_or(u32::MAX);
                (format!("#{}", tag.trim_start_matches('#')), count)
            })
            .collect())
    }

    fn editor(&self) -> HostResult<Option<EditorState>> {
        let Some(shown) = self.ask(|plugins, cx| Ok(plugins.shown_text(cx)))? else {
            return Ok(None);
        };
        Ok(Some(shown.state()))
    }

    fn edit(&self, edit: EditorEdit) -> HostResult<EditorState> {
        let shown = self.ask(move |plugins, cx| plugins.edit(&edit, cx))?;
        Ok(shown.state())
    }

    fn insert_text(&self, text: &str, replace_selection: bool) -> HostResult<()> {
        let text = text.to_owned();
        self.ask(move |plugins, cx| plugins.insert_text(&text, replace_selection, cx))
    }

    fn run_editor_command(&self, command: EditorCommand) -> HostResult<()> {
        self.ask(move |plugins, cx| plugins.run_editor_command(command, cx))
    }

    fn reveal_text(&self, range: Range<usize>, _center: bool) -> HostResult<()> {
        self.ask(move |plugins, cx| plugins.reveal_text(range, cx))
    }

    fn icon_names(&self) -> HostResult<Vec<String>> {
        let icons = ui::IconName::ALL.iter();
        let names = icons.flat_map(|icon| icon.lucide_names());
        Ok(names.map(|name| (*name).to_owned()).collect())
    }

    fn workspace(&self) -> HostResult<WorkspaceState> {
        self.ask(|plugins, cx| Ok(plugins.workspace_state(cx)))
    }

    fn theme_name(&self) -> HostResult<String> {
        Ok(self.shared.look.read().name.clone())
    }

    fn bookmarks(&self) -> HostResult<Vec<Bookmark>> {
        let bookmarks = Bookmarks::read(self.shared.files.vault());
        let bookmarks = bookmarks.map_err(|error| HostError::Failed(error.to_string()))?;
        Ok(plugin_bookmarks(&bookmarks))
    }

    fn layout_boxes(
        &self,
        plugin: &PluginId,
        nodes: &[NodeId],
    ) -> HostResult<Vec<Option<LayoutBox>>> {
        let measure = |plugin: &PluginId| {
            let (plugin, nodes) = (plugin.clone(), nodes.to_vec());
            move |plugins: &Plugins, cx: &App| plugins.layout_boxes(&plugin, &nodes, cx)
        };
        let first = measure(plugin);
        let boxes = self.ask(move |plugins, cx| Ok(first(plugins, cx)))?;
        if boxes.iter().all(Option::is_some) {
            return Ok(boxes);
        }
        // What the plugin has just changed has a place only after a frame.
        let (sender, drawn) = mpsc::sync_channel(1);
        let (again, plugin) = (measure(plugin), plugin.clone());
        self.run(move |plugins, cx| {
            plugins.after_frame(&plugin, cx, move |plugins, cx| {
                sender.send(again(plugins, cx)).ok();
            });
        })?;
        Ok(drawn.recv_timeout(FRAME_PATIENCE).unwrap_or(boxes))
    }

    fn enabled_plugins(&self) -> HostResult<Vec<PluginId>> {
        self.ask(|plugins, _| Ok(plugins.running_ids()))
    }

    fn database_location(&self, plugin: &PluginId) -> HostResult<DatabaseLocation> {
        self.shared
            .storage
            .database(plugin)
            .map(DatabaseLocation::File)
    }

    fn style_sheets(&self) -> HostResult<Vec<Arc<str>>> {
        Ok(self.shared.look.read().sheets.clone())
    }

    fn section_info(&self, plugin: &PluginId, id: u32) -> HostResult<Option<SectionInfo>> {
        let plugin = plugin.clone();
        self.ask(move |plugins, cx| Ok(plugins.section_info(&plugin, id, cx)))
    }

    fn secret(&self, id: &str) -> HostResult<Option<String>> {
        self.shared.secrets.get(id)
    }

    fn set_secret(&self, id: &str, secret: String) -> HostResult<()> {
        self.shared.secrets.set(id, &secret)
    }

    fn secret_ids(&self) -> HostResult<Vec<String>> {
        self.shared.secrets.ids()
    }

    fn stored_value(&self, plugin: &PluginId, key: &str) -> HostResult<Option<String>> {
        self.shared.storage.value(plugin, key)
    }

    fn store_value(&self, plugin: &PluginId, key: &str, value: Option<String>) -> HostResult<()> {
        self.shared.storage.store(plugin, key, value)
    }

    fn stored_keys(&self, plugin: &PluginId) -> HostResult<Vec<String>> {
        self.shared.storage.keys(plugin)
    }

    fn read(&self, path: VaultPath, reply: Reply<Vec<u8>>) {
        self.with_files(reply, move |files| files.read(&path));
    }

    fn write(
        &self,
        path: VaultPath,
        contents: Contents,
        mode: WriteMode,
        times: FileTimes,
        reply: Reply<()>,
    ) {
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.write(path, contents, mode, times, reply, cx);
        });
    }

    fn create_folder(&self, path: VaultPath, reply: Reply<()>) {
        self.with_files(reply, move |files| files.create_folder(&path));
    }

    fn rename(&self, from: VaultPath, to: VaultPath, reply: Reply<()>) {
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.rename(from, &to, reply, cx);
        });
    }

    fn rename_with_links(&self, from: VaultPath, to: VaultPath, reply: Reply<()>) {
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.rename_with_links(from, &to, reply, cx);
        });
    }

    fn delete(&self, path: VaultPath, _: DeleteTarget, reply: Reply<()>) {
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.delete(path, reply, cx);
        });
    }

    fn stat(&self, path: VaultPath, reply: Reply<Option<VaultEntry>>) {
        self.with_files(reply, move |files| files.stat(&path));
    }

    fn list(&self, path: VaultPath, reply: Reply<Vec<VaultEntry>>) {
        self.with_files(reply, move |files| files.list(&path));
    }

    fn send_http(&self, request: HttpRequest, reply: Reply<HttpResponse>) {
        self.shared.web.send(request, reply);
    }

    fn render_markdown(&self, markdown: String, _: VaultPath, reply: Reply<String>) {
        reply.send(Ok(plugin_notes::html(&markdown)));
    }

    fn open_file(&self, path: VaultPath, target: OpenTarget, new_tab: bool, reply: Reply<()>) {
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.open_file(&path, target, new_tab, reply, cx);
        });
    }

    fn open_markdown(&self, _: String, _: String, _: OpenTarget, _: bool, reply: Reply<()>) {
        reply.send(missing("notes without a file yet"));
    }

    fn set_bookmark(
        &self,
        path: VaultPath,
        bookmarked: Option<bool>,
        reply: Reply<Option<Bookmark>>,
    ) {
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.set_bookmark(path, bookmarked, reply, cx);
        });
    }

    fn read_clipboard(&self, reply: Reply<String>) {
        self.hand_over(reply, |reply, _, cx| {
            let item = cx.read_from_clipboard();
            reply.send(Ok(item.and_then(|item| item.text()).unwrap_or_default()));
        });
    }

    fn write_clipboard(&self, text: String, reply: Reply<()>) {
        self.hand_over(reply, move |reply, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            reply.send(Ok(()));
        });
    }

    fn open_external(&self, url: String, reply: Reply<()>) {
        self.hand_over(reply, move |reply, _, cx| {
            cx.open_url(&url);
            reply.send(Ok(()));
        });
    }

    fn notification_permission(&self, reply: Reply<NotificationPermission>) {
        self.hand_over(reply, move |reply, _, cx| {
            let permission = SystemPermission::read(cx);
            cx.background_spawn(async move {
                reply.send(Ok(match permission.await {
                    SystemPermission::Allowed | SystemPermission::Unknown => {
                        NotificationPermission::Granted
                    }
                    SystemPermission::Denied => NotificationPermission::Denied,
                    SystemPermission::NotAsked => NotificationPermission::Prompt,
                }));
            })
            .detach();
        });
    }

    fn notify(&self, plugin: &PluginId, notification: Notification, reply: Reply<()>) {
        let plugin = plugin.clone();
        self.hand_over(reply, move |reply, plugins, cx| {
            plugins.notify(&plugin, notification, cx);
            reply.send(Ok(()));
        });
    }

    fn event(&self, plugin: &PluginId, event: PluginEvent) {
        if self
            .tell(Message::Event(plugin.clone(), self.run, event))
            .is_err()
        {
            log::debug!("the vault of plugin {plugin} is closed");
        }
    }
}
