//! What plugins need from the screens of the app.

use plugin_host::{
    EditorState, HostResult, Notification, NotificationPermission, PluginEvent, PluginId, Reply,
    WorkspaceState,
};
use vault::VaultPath;

/// The app around the plugins. Its calls come from the threads of plugins, so none of them may wait
/// for a plugin. What takes the main thread answers through its [`Reply`].
pub trait App: Send + Sync + 'static {
    /// The note on the screen, with the text that the person sees. `None` when there is none.
    fn editor(&self) -> HostResult<Option<EditorState>>;
    /// Types into the note on the screen. It has to fail when the person may only read that note.
    fn insert_text(&self, text: &str, replace_selection: bool) -> HostResult<()>;
    fn workspace(&self) -> HostResult<WorkspaceState>;
    fn theme_name(&self) -> HostResult<String>;
    /// Runs `change`, which writes or removes the file. When the note is open the app saves it first,
    /// and shows what the file holds afterwards.
    /// [`PhonePlugins::save`](crate::PhonePlugins::save) waits for this call, so it cannot wait for
    /// the thread that saves.
    fn while_saved(&self, path: &VaultPath, change: &mut dyn FnMut());
    fn open_file(&self, path: VaultPath, reply: Reply<()>);
    /// Shows a text that is no file of the vault.
    fn open_markdown(&self, title: String, content: String, reply: Reply<()>);
    /// A plugin changed the bookmarks.
    fn bookmarks_changed(&self);
    fn read_clipboard(&self, reply: Reply<String>);
    fn write_clipboard(&self, text: String, reply: Reply<()>);
    fn open_external(&self, url: String, reply: Reply<()>);
    fn notification_permission(&self, reply: Reply<NotificationPermission>);
    fn notify(&self, plugin: &PluginId, notification: Notification, reply: Reply<()>);
    /// What a plugin did or wants to show. After [`PluginEvent::Stopped`] it no longer runs.
    fn event(&self, plugin: &PluginId, event: PluginEvent);
}
