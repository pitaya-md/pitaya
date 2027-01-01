use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, Weak},
};

use notes_index::Bookmarks;
use plugin_host::{
    Bookmark, Contents, DatabaseLocation, DeleteTarget, EditorCommand, EditorEdit, EditorState,
    FileMetadata, FileTimes, Host, HostError, HostEvent, HostResult, HttpRequest, HttpResponse,
    LayoutBox, Links, Notification, NotificationPermission, OpenTarget, PluginEvent, PluginId,
    Reply, SectionInfo, VaultEntry, VaultPath, WorkspaceState, WriteMode, dom::NodeId,
};
use plugin_vault::{Files, Notes, Storage, Web, failure, plugin_bookmarks};

use crate::{app::App, queue::Queue, running::Running};

pub(crate) struct Shared {
    pub(crate) app: Arc<dyn App>,
    pub(crate) files: Arc<Files>,
    pub(crate) notes: Notes,
    pub(crate) storage: Storage,
    pub(crate) web: Web,
    pub(crate) queue: Queue,
}

/// Answers one run of a plugin. What only the plugins of Obsidian or a document could ask for does
/// not exist on a phone.
pub(crate) struct PhoneHost {
    shared: Arc<Shared>,
    running: Weak<Running>,
    run: u32,
}

fn missing<T>(what: &'static str) -> HostResult<T> {
    Err(HostError::Unsupported(what))
}

impl PhoneHost {
    pub(crate) fn new(shared: Arc<Shared>, running: Weak<Running>, run: u32) -> Self {
        Self {
            shared,
            running,
            run,
        }
    }

    fn with_files<T: 'static>(
        &self,
        reply: Reply<T>,
        work: impl FnOnce(&Files) -> HostResult<T> + Send + 'static,
    ) {
        let files = self.shared.files.clone();
        self.shared.queue.add(move || reply.send(work(&files)));
    }

    /// Changes a file that the person may have open.
    fn change(
        &self,
        path: VaultPath,
        reply: Reply<()>,
        mut change: impl FnMut(&Files, &VaultPath) -> HostResult<()> + Send + 'static,
    ) {
        let shared = self.shared.clone();
        self.shared.queue.add(move || {
            let location = match shared.files.locate(&path) {
                Ok(location) => location,
                Err(error) => return reply.send(Err(error)),
            };
            let mut changed = Err(HostError::Failed("the note could not be saved".to_owned()));
            shared
                .app
                .while_saved(&location, &mut || changed = change(&shared.files, &path));
            reply.send(changed);
        });
    }
}

impl Host for PhoneHost {
    fn vault_entries(&self) -> HostResult<Vec<VaultEntry>> {
        Ok(self.shared.files.entries())
    }

    fn metadata(&self, path: &VaultPath) -> HostResult<Option<FileMetadata>> {
        self.shared.notes.metadata(path)
    }

    fn links(&self) -> HostResult<Links> {
        self.shared.notes.links()
    }

    fn tags(&self) -> HostResult<BTreeMap<String, u32>> {
        self.shared.notes.tags()
    }

    fn editor(&self) -> HostResult<Option<EditorState>> {
        self.shared.app.editor()
    }

    fn edit(&self, _: EditorEdit) -> HostResult<EditorState> {
        missing("edits of the whole note")
    }

    fn insert_text(&self, text: &str, replace_selection: bool) -> HostResult<()> {
        self.shared.app.insert_text(text, replace_selection)
    }

    fn run_editor_command(&self, _: EditorCommand) -> HostResult<()> {
        missing("commands of the editor")
    }

    fn reveal_text(&self, _: Range<usize>, _: bool) -> HostResult<()> {
        missing("scrolling the editor")
    }

    fn icon_names(&self) -> HostResult<Vec<String>> {
        missing("icons in a document")
    }

    fn workspace(&self) -> HostResult<WorkspaceState> {
        self.shared.app.workspace()
    }

    fn theme_name(&self) -> HostResult<String> {
        self.shared.app.theme_name()
    }

    fn bookmarks(&self) -> HostResult<Vec<Bookmark>> {
        self.shared.notes.bookmarks()
    }

    fn layout_boxes(&self, _: &PluginId, _: &[NodeId]) -> HostResult<Vec<Option<LayoutBox>>> {
        missing("a document")
    }

    fn enabled_plugins(&self) -> HostResult<Vec<PluginId>> {
        let running = self.running.upgrade();
        Ok(running.map(|running| running.ids()).unwrap_or_default())
    }

    fn database_location(&self, plugin: &PluginId) -> HostResult<DatabaseLocation> {
        let location = self.shared.storage.database(plugin);
        location.map(DatabaseLocation::File)
    }

    fn style_sheets(&self) -> HostResult<Vec<Arc<str>>> {
        missing("a document")
    }

    fn section_info(&self, _: &PluginId, _: u32) -> HostResult<Option<SectionInfo>> {
        missing("sections that plugins draw")
    }

    fn secret(&self, _: &str) -> HostResult<Option<String>> {
        missing("secrets of plugins")
    }

    fn set_secret(&self, _: &str, _: String) -> HostResult<()> {
        missing("secrets of plugins")
    }

    fn secret_ids(&self) -> HostResult<Vec<String>> {
        missing("secrets of plugins")
    }

    fn stored_value(&self, plugin: &PluginId, key: &str) -> HostResult<Option<String>> {
        self.shared.storage.value(plugin, key)
    }

    fn store_value(&self, plugin: &PluginId, key: &str, value: Option<String>) -> HostResult<()> {
        if let Some(due) = self.shared.storage.store(plugin, key, value)? {
            self.shared.queue.save_later(due);
        }
        Ok(())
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
        self.change(path, reply, move |files, path| {
            files.write(path, &contents, mode, times)
        });
    }

    fn create_folder(&self, path: VaultPath, reply: Reply<()>) {
        self.with_files(reply, move |files| files.create_folder(&path));
    }

    fn rename(&self, _: VaultPath, _: VaultPath, reply: Reply<()>) {
        reply.send(missing("moving files"));
    }

    /// Moves it to the trash of the vault, because people can get it back from there.
    fn delete(&self, path: VaultPath, _: DeleteTarget, reply: Reply<()>) {
        self.change(path, reply, |files, path| {
            files.check_movable(path)?;
            let deleted = files.vault().delete(&files.locate(path)?);
            deleted.map(drop).map_err(|error| failure(path, error))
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

    fn render_markdown(&self, _: String, _: VaultPath, reply: Reply<String>) {
        reply.send(missing("Markdown as elements"));
    }

    fn open_file(&self, path: VaultPath, _: OpenTarget, _: bool, reply: Reply<()>) {
        let files = &self.shared.files;
        match files.locate(&path) {
            Ok(location) if files.vault().snapshot().contains(&location) => {
                self.shared.app.open_file(location, reply);
            }
            Ok(_) => reply.send(Err(HostError::NotFound(path))),
            Err(error) => reply.send(Err(error)),
        }
    }

    fn open_markdown(
        &self,
        title: String,
        content: String,
        _: OpenTarget,
        _: bool,
        reply: Reply<()>,
    ) {
        self.shared.app.open_markdown(title, content, reply);
    }

    fn set_bookmark(
        &self,
        path: VaultPath,
        bookmarked: Option<bool>,
        reply: Reply<Option<Bookmark>>,
    ) {
        let (shared, running) = (self.shared.clone(), self.running.clone());
        self.shared.queue.add(move || {
            let set = set_bookmark(&shared.files, &path, bookmarked);
            let bookmarks = match set {
                Ok(bookmarks) => bookmarks,
                Err(error) => return reply.send(Err(error)),
            };
            let own = bookmarks.iter().find(|bookmark| bookmark.path == path);
            reply.send(Ok(own.cloned()));
            if let Some(running) = running.upgrade() {
                running.send(&HostEvent::BookmarksChanged { bookmarks });
            }
            shared.app.bookmarks_changed();
        });
    }

    fn read_clipboard(&self, reply: Reply<String>) {
        self.shared.app.read_clipboard(reply);
    }

    fn write_clipboard(&self, text: String, reply: Reply<()>) {
        self.shared.app.write_clipboard(text, reply);
    }

    fn open_external(&self, url: String, reply: Reply<()>) {
        self.shared.app.open_external(url, reply);
    }

    fn notification_permission(&self, reply: Reply<NotificationPermission>) {
        self.shared.app.notification_permission(reply);
    }

    fn notify(&self, plugin: &PluginId, notification: Notification, reply: Reply<()>) {
        self.shared.app.notify(plugin, notification, reply);
    }

    fn event(&self, plugin: &PluginId, event: PluginEvent) {
        let Some(running) = self.running.upgrade() else {
            return;
        };
        if running.takes(plugin, self.run, &event) {
            self.shared.app.event(plugin, event);
        }
    }
}

/// Toggles the bookmark of a note when `bookmarked` is `None`. Answers with all of them.
fn set_bookmark(
    files: &Files,
    path: &VaultPath,
    bookmarked: Option<bool>,
) -> HostResult<Vec<Bookmark>> {
    let (location, vault) = (files.locate(path)?, files.vault());
    if bookmarked != Some(false) && !vault.snapshot().contains(&location) {
        return Err(HostError::NotFound(path.clone()));
    }
    let set = || {
        let is_bookmarked = match bookmarked {
            Some(is_bookmarked) => is_bookmarked,
            None => !Bookmarks::read(vault)?.contains(&location),
        };
        Bookmarks::set(vault, &location, is_bookmarked)
    };
    let bookmarks = set().map_err(|error| HostError::Failed(error.to_string()))?;
    Ok(plugin_bookmarks(&bookmarks))
}
