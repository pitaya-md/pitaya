//! The JSON messages that cross between Rust and the guest. `packages/plugin-guest/src/host.ts` is
//! the other half.

use std::collections::BTreeMap;

use plugin_manifest::Permission;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    database::Operation,
    dom::{Batch, NodeId},
    host::{
        Bookmark, Command, ConsoleLevel, DeleteTarget, DomEvent, EditorCommand, EditorEdit,
        FileTimes, Leaf, Menu, MenuKind, Notification, OpenTarget, Processor, StatusItem,
        StatusSide, VaultChange, ViewContent, Viewport, WriteMode,
    },
    plugin::Failure,
    vault_path::VaultPath,
};

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum Query {
    #[serde(rename = "vault.entries")]
    VaultEntries,
    #[serde(rename = "metadata.file")]
    Metadata { path: VaultPath },
    #[serde(rename = "metadata.links")]
    Links,
    #[serde(rename = "metadata.tags")]
    Tags,
    #[serde(rename = "link.target")]
    LinkTarget { link: String, source: VaultPath },
    #[serde(rename = "link.text")]
    LinkText { path: VaultPath },
    #[serde(rename = "editor.state")]
    EditorState,
    #[serde(rename = "editor.edit")]
    Edit { edit: EditorEdit },
    #[serde(rename = "editor.insert", rename_all = "camelCase")]
    Insert {
        text: String,
        replace_selection: bool,
    },
    #[serde(rename = "editor.command")]
    EditorCommand { command: EditorCommand },
    #[serde(rename = "editor.reveal")]
    Reveal {
        from: usize,
        to: usize,
        center: bool,
    },
    #[serde(rename = "icons.names")]
    IconNames,
    #[serde(rename = "workspace.state")]
    WorkspaceState,
    #[serde(rename = "theme.name")]
    ThemeName,
    #[serde(rename = "bookmarks.list")]
    Bookmarks,
    #[serde(rename = "events.subscribe")]
    Subscribe { topic: Topic },
    #[serde(rename = "layout.boxes")]
    LayoutBoxes { nodes: Vec<NodeId> },
    #[serde(rename = "plugins.enabled")]
    EnabledPlugins,
    #[serde(rename = "secret.get")]
    Secret { id: String },
    #[serde(rename = "secret.set")]
    SetSecret { id: String, secret: String },
    #[serde(rename = "secret.ids")]
    SecretIds,
    #[serde(rename = "storage.get")]
    StoredValue { key: String },
    #[serde(rename = "storage.set")]
    StoreValue { key: String, value: Option<String> },
    #[serde(rename = "storage.keys")]
    StoredKeys,
    #[serde(rename = "processor.add")]
    AddProcessor(Processor),
    #[serde(rename = "theme.sheets")]
    ThemeSheets,
    #[serde(rename = "style.property")]
    StyleProperty { node: NodeId, name: String },
    #[serde(rename = "style.names")]
    StyleNames,
    #[serde(rename = "section.info")]
    SectionInfo { id: u32 },
    #[serde(rename = "worker.start")]
    StartWorker {
        id: u32,
        url: String,
        name: String,
        source: String,
    },
    #[serde(rename = "worker.terminate")]
    TerminateWorker { id: u32 },
}

/// Events that a plugin only receives with a permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Topic {
    Vault,
    ActiveFile,
    Theme,
    Bookmarks,
}

impl Topic {
    pub(crate) const fn permission(self) -> Permission {
        match self {
            Self::Vault => Permission::VaultWatch,
            Self::ActiveFile => Permission::WorkspaceTabs,
            Self::Theme => Permission::ThemeRead,
            Self::Bookmarks => Permission::BookmarksRead,
        }
    }
}

impl Query {
    pub(crate) fn permissions(&self) -> &'static [Permission] {
        match self {
            Self::VaultEntries
            | Self::Metadata { .. }
            | Self::Links
            | Self::LinkTarget { .. }
            | Self::LinkText { .. }
            | Self::Tags
            | Self::AddProcessor(_)
            | Self::SectionInfo { .. } => &[Permission::VaultRead],
            Self::EditorState => &[Permission::EditorRead],
            Self::Edit { .. } => &[Permission::EditorRead, Permission::EditorWrite],
            Self::Insert { .. } | Self::EditorCommand { .. } | Self::Reveal { .. } => {
                &[Permission::EditorWrite]
            }
            Self::WorkspaceState => &[Permission::WorkspaceTabs],
            Self::ThemeName | Self::ThemeSheets => &[Permission::ThemeRead],
            Self::Bookmarks => &[Permission::BookmarksRead],
            Self::Subscribe { topic } => match topic {
                Topic::Vault => &[Permission::VaultWatch],
                Topic::ActiveFile => &[Permission::WorkspaceTabs],
                Topic::Theme => &[Permission::ThemeRead],
                Topic::Bookmarks => &[Permission::BookmarksRead],
            },
            Self::Secret { .. } | Self::SetSecret { .. } | Self::SecretIds => {
                &[Permission::Secrets]
            }
            Self::EnabledPlugins => &[Permission::PluginsRead],
            Self::StartWorker { .. } => &[Permission::Workers],
            Self::LayoutBoxes { .. }
            | Self::IconNames
            | Self::StyleProperty { .. }
            | Self::StyleNames
            | Self::StoredValue { .. }
            | Self::StoreValue { .. }
            | Self::StoredKeys
            | Self::TerminateWorker { .. } => &[],
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum Request {
    #[serde(rename = "vault.read")]
    Read { path: VaultPath },
    #[serde(rename = "vault.read-binary")]
    ReadBinary { path: VaultPath },
    #[serde(rename = "vault.write")]
    Write {
        path: VaultPath,
        text: String,
        mode: WriteMode,
        times: FileTimes,
    },
    #[serde(rename = "vault.write-binary")]
    WriteBinary {
        path: VaultPath,
        mode: WriteMode,
        times: FileTimes,
    },
    #[serde(rename = "vault.create-folder")]
    CreateFolder { path: VaultPath },
    #[serde(rename = "vault.rename")]
    Rename { from: VaultPath, to: VaultPath },
    #[serde(rename = "vault.move")]
    Move { from: VaultPath, to: VaultPath },
    #[serde(rename = "vault.delete")]
    Delete { path: VaultPath, to: DeleteTarget },
    #[serde(rename = "vault.stat")]
    Stat { path: VaultPath },
    #[serde(rename = "vault.list")]
    List { path: VaultPath },
    #[serde(rename = "data.read")]
    ReadData { name: String },
    #[serde(rename = "data.write")]
    WriteData { name: String, text: String },
    #[serde(rename = "data.delete")]
    DeleteData { name: String },
    #[serde(rename = "settings.read")]
    ReadSettings,
    #[serde(rename = "settings.write")]
    WriteSettings { values: Map<String, Value> },
    #[serde(rename = "database.begin")]
    BeginTransaction { transaction: u32, write: bool },
    #[serde(rename = "database.run")]
    RunTransaction {
        transaction: u32,
        operations: Vec<Operation>,
    },
    #[serde(rename = "database.finish")]
    FinishTransaction { transaction: u32, commit: bool },
    #[serde(rename = "http")]
    Http {
        url: String,
        method: String,
        headers: BTreeMap<String, String>,
    },
    #[serde(rename = "markdown.render", rename_all = "camelCase")]
    RenderMarkdown {
        markdown: String,
        source_path: VaultPath,
    },
    #[serde(rename = "workspace.open-file", rename_all = "camelCase")]
    OpenFile {
        path: VaultPath,
        target: OpenTarget,
        new_tab: bool,
    },
    #[serde(rename = "workspace.open-markdown", rename_all = "camelCase")]
    OpenMarkdown {
        title: String,
        content: String,
        target: OpenTarget,
        new_tab: bool,
    },
    #[serde(rename = "bookmarks.set")]
    SetBookmark {
        path: VaultPath,
        bookmarked: Option<bool>,
    },
    #[serde(rename = "clipboard.read")]
    ReadClipboard,
    #[serde(rename = "clipboard.write")]
    WriteClipboard { text: String },
    #[serde(rename = "open-external")]
    OpenExternal { url: String },
    #[serde(rename = "notification.permission")]
    NotificationPermission,
    #[serde(rename = "notification.send")]
    Notify { notification: Notification },
}

impl Request {
    pub(crate) const fn permission(&self) -> Option<Permission> {
        Some(match self {
            Self::Read { .. } | Self::ReadBinary { .. } | Self::Stat { .. } | Self::List { .. } => {
                Permission::VaultRead
            }
            Self::Write { .. }
            | Self::WriteBinary { .. }
            | Self::CreateFolder { .. }
            | Self::Rename { .. }
            | Self::Move { .. } => Permission::VaultWrite,
            Self::Delete { .. } => Permission::VaultDelete,
            Self::ReadData { .. }
            | Self::WriteData { .. }
            | Self::DeleteData { .. }
            | Self::BeginTransaction { .. }
            | Self::RunTransaction { .. }
            | Self::FinishTransaction { .. } => Permission::Data,
            Self::Http { .. } => Permission::Network,
            Self::OpenFile { .. } | Self::OpenMarkdown { .. } => Permission::WorkspaceTabs,
            Self::SetBookmark { .. } => Permission::BookmarksWrite,
            Self::ReadClipboard | Self::WriteClipboard { .. } => Permission::Clipboard,
            Self::OpenExternal { .. } => Permission::External,
            Self::NotificationPermission | Self::Notify { .. } => Permission::Notifications,
            Self::ReadSettings | Self::WriteSettings { .. } | Self::RenderMarkdown { .. } => {
                return None;
            }
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(crate) enum GuestMessage {
    Result {
        id: u32,
        #[serde(default)]
        ok: Value,
        error: Option<Failure>,
    },
    Dom {
        ops: Batch,
    },
    CommandAdded {
        command: Command,
    },
    CommandRemoved {
        id: String,
    },
    RibbonAdded {
        icon: String,
        title: String,
        node: NodeId,
    },
    StatusBarAdded {
        node: NodeId,
        #[serde(default)]
        side: StatusSide,
    },
    MenuShown {
        menu: Menu,
    },
    SettingTabAdded {
        name: String,
    },
    SettingsRequested,
    #[serde(rename_all = "camelCase")]
    LayoutObserved {
        is_observing: bool,
    },
    LinkHandlerAdded {
        action: String,
    },
    #[serde(rename_all = "camelCase")]
    ViewAdded {
        view_type: String,
    },
    #[serde(rename_all = "camelCase")]
    ViewRemoved {
        view_type: String,
    },
    #[serde(rename_all = "camelCase")]
    ExtensionsAdded {
        extensions: Vec<String>,
        view_type: String,
    },
    SuggestsAdded,
    AddsToMenu {
        menu: MenuKind,
    },
    ProcessorRemoved {
        id: u32,
    },
    LeafOpened {
        leaf: Leaf,
    },
    LeafRevealed {
        id: String,
    },
    LeafClosed {
        id: String,
    },
    ViewRequested {
        view: String,
        #[serde(default)]
        target: OpenTarget,
    },
    ModalOpened {
        id: String,
        view: String,
        title: String,
    },
    ViewChanged {
        id: String,
        content: ViewContent,
    },
    ViewClosed {
        id: String,
    },
    StatusItemsChanged {
        items: Vec<StatusItem>,
    },
    Contributions {
        contributions: Value,
    },
    #[serde(rename_all = "camelCase")]
    TextRulesChanged {
        are_on: bool,
    },
    SectionChanged {
        id: u32,
    },
    FoldsAdded,
    CommandFailed {
        name: String,
        reason: String,
    },
    Notice {
        id: u32,
        text: String,
        duration: f64,
    },
    NoticeHidden {
        id: u32,
    },
    MissingApi {
        name: String,
    },
    Error {
        failure: Failure,
    },
    Console {
        level: ConsoleLevel,
        text: String,
    },
    Close,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Method {
    Load,
    Enable,
    OpenSettings,
    CloseSettings,
    Disable,
    OpenView,
    ShowView,
    ActInView,
    HideView,
    RenderSection,
    ReleaseSection,
    Suggest,
    ChooseSuggestion,
    FileMenu,
    EditorMenu,
    CloseMenu,
    RunCommand,
    UnavailableCommands,
    SetSetting,
    ReplaceTexts,
    FindFolds,
    EncodeProperty,
}

impl Method {
    /// What the plugin needs before the application may show it the arguments.
    pub(crate) const fn permission(self) -> Option<Permission> {
        match self {
            Self::RenderSection | Self::FileMenu | Self::ReplaceTexts | Self::FindFolds => {
                Some(Permission::VaultRead)
            }
            Self::Suggest | Self::ChooseSuggestion | Self::EditorMenu => {
                Some(Permission::EditorRead)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(crate) enum HostMessage<'a> {
    Call {
        id: u32,
        method: Method,
        args: Value,
    },
    Reply {
        id: u32,
        result: &'a Value,
    },
    Vault {
        change: &'a VaultChange,
    },
    Metadata {
        path: &'a VaultPath,
    },
    ActiveFile {
        path: Option<&'a VaultPath>,
    },
    EditorChanged {
        edited: bool,
    },
    LayoutChanged,
    #[serde(rename_all = "camelCase")]
    LayoutReady {
        is_opening: bool,
    },
    #[serde(rename_all = "camelCase")]
    Theme {
        name: &'a str,
        dark_mode: bool,
    },
    Bookmarks {
        bookmarks: &'a [Bookmark],
    },
    DomEvent {
        event: &'a DomEvent,
    },
    Viewport(&'a Viewport),
    LeafClosed {
        id: &'a str,
    },
    LeafShown {
        id: &'a str,
    },
    LeafFocused {
        id: &'a str,
    },
    LinkOpened {
        action: &'a str,
        parameters: &'a BTreeMap<String, String>,
    },
    Message {
        from: u32,
    },
    WorkerFailed {
        id: u32,
        failure: &'a Failure,
    },
    WorkerStopped {
        id: u32,
        reason: Option<String>,
    },
    RunScript {
        source: &'a str,
        url: &'a str,
    },
}
