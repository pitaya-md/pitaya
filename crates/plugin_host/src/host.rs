//! What a plugin can ask of the application, and what the application tells a plugin.

use std::{collections::BTreeMap, ops::Range, sync::Arc};

use indexmap::IndexMap;
use plugin_manifest::PluginId;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::{
    database::DatabaseLocation,
    dom::{FieldSelection, Mutation, NodeId},
    plugin::{Failure, StopReason},
    reply::Reply,
    vault_path::VaultPath,
};

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum HostError {
    #[error("the plugin needs the {0} permission")]
    PermissionDenied(crate::Permission),
    #[error("Pitaya keeps \"{0}\" out of the reach of plugins")]
    Protected(VaultPath),
    #[error("git runs programs that \"{0}\" holds or names, so plugins cannot change it")]
    RunByGit(VaultPath),
    #[error("\"{0}\" does not exist")]
    NotFound(VaultPath),
    #[error("\"{0}\" already exists")]
    AlreadyExists(VaultPath),
    #[error("{0}")]
    Invalid(String),
    #[error("this device does not support {0}")]
    Unsupported(&'static str),
    #[error("the document changed since the plugin read it")]
    Conflict,
    #[error("{0}")]
    Failed(String),
}

impl HostError {
    /// Plugins get every error in English.
    pub fn failed(error: impl ToString) -> Self {
        Self::Failed(language::in_english(|| error.to_string()))
    }

    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::PermissionDenied(_) | Self::Protected(_) | Self::RunByGit(_) => {
                "permission-denied"
            }
            Self::NotFound(_) => "not-found",
            Self::AlreadyExists(_) => "already-exists",
            Self::Invalid(_) => "invalid",
            Self::Unsupported(_) => "unsupported",
            Self::Conflict => "conflict",
            Self::Failed(_) => "failed",
        }
    }
}

pub type HostResult<T> = Result<T, HostError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    File,
    Folder,
}

/// Times are milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VaultEntry {
    pub path: VaultPath,
    pub kind: EntryKind,
    pub ctime: u64,
    pub mtime: u64,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum VaultChange {
    Created { entry: VaultEntry },
    Modified { entry: VaultEntry },
    Deleted { path: VaultPath },
    Renamed { from: VaultPath, entry: VaultEntry },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WriteMode {
    /// Fails when the file exists.
    Create,
    /// Fails when the file does not exist.
    Replace,
    Upsert,
    Append,
}

/// The times that a file gets when it is written, in milliseconds since the Unix epoch. `None`
/// is the time of the write, or for `ctime` the one that the file already has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct FileTimes {
    pub ctime: Option<u64>,
    pub mtime: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contents {
    Text(String),
    Binary(Vec<u8>),
}

impl Contents {
    pub fn into_bytes(self) -> Vec<u8> {
        match self {
            Self::Text(text) => text.into_bytes(),
            Self::Binary(bytes) => bytes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeleteTarget {
    SystemTrash,
    VaultTrash,
    Nowhere,
}

/// Editor offsets count UTF-16 code units, as JavaScript strings do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EditorState {
    pub path: Option<VaultPath>,
    pub version: u64,
    pub text: String,
    pub selections: Vec<Selection>,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TextChange {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// Changes are sorted, do not overlap, and refer to the text of `version`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct EditorEdit {
    pub version: u64,
    pub changes: Vec<TextChange>,
    pub selections: Option<Vec<Selection>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EditorCommand {
    Focus,
    Blur,
    Undo,
    Redo,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceState {
    pub active_file: Option<VaultPath>,
    pub open_files: Vec<VaultPath>,
}

/// The active pane, or a new one at an edge of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenTarget {
    #[default]
    Active,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub path: VaultPath,
    pub added_at: u64,
}

/// The box of an element. The sizes are those of `getBoundingClientRect`, then inside the border,
/// inside the padding, and with what is scrolled out of view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub client_width: f64,
    pub client_height: f64,
    pub content_width: f64,
    pub content_height: f64,
    pub scroll_width: f64,
    pub scroll_height: f64,
}

pub type LinkCounts = BTreeMap<VaultPath, BTreeMap<String, u32>>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Links {
    pub resolved: LinkCounts,
    pub unresolved: LinkCounts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Loc {
    pub line: usize,
    pub col: usize,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Position {
    pub start: Loc,
    pub end: Loc,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkReference {
    pub link: String,
    pub original: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_text: Option<String>,
    pub position: Position,
}

/// A property whose whole text is a link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontmatterLink {
    /// The name of the property. The place in a list or the key in a map follows after a dot.
    pub key: String,
    pub link: String,
    pub original: String,
    pub display_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TagReference {
    pub tag: String,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Heading {
    pub heading: String,
    pub level: u8,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Section {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The line of the parent item, or the negated line of the list for a top-level item.
    pub parent: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<char>,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Block {
    pub id: String,
    pub position: Position,
}

/// What the index knows about one note, in the shape that Obsidian documents.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMetadata {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkReference>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<LinkReference>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagReference>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<Heading>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub list_items: Vec<ListItem>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub blocks: IndexMap<String, Block>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontmatter: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontmatter_position: Option<Position>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub frontmatter_links: Vec<FrontmatterLink>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    pub method: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationPermission {
    Granted,
    Denied,
    Prompt,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Notification {
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    /// The rest of the published notification fields, for hosts that can show them.
    #[serde(flatten)]
    pub details: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hotkey {
    pub modifiers: Vec<String>,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Command {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub hotkeys: Vec<Hotkey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeafSide {
    Main,
    Left,
    Right,
}

/// A pane that shows one of the plugin's views. `node` holds the view.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leaf {
    pub id: String,
    pub side: LeafSide,
    pub view_type: String,
    pub title: String,
    pub icon: String,
    pub node: NodeId,
    pub active: bool,
    /// The file that the view is about.
    pub file: Option<VaultPath>,
    /// Where a tab goes that is new.
    #[serde(default)]
    pub target: OpenTarget,
    /// Whether it takes the place of the tab that shows its file.
    #[serde(default)]
    pub replaces_file: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// What a plugin did that the application shows or records.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginEvent {
    /// The plugin's document already holds these changes.
    DomChanged(Vec<Mutation>),
    CommandAdded(Command),
    CommandRemoved {
        id: String,
    },
    RibbonIconAdded {
        icon: String,
        title: String,
        node: NodeId,
    },
    StatusBarItemAdded {
        node: NodeId,
        side: StatusSide,
    },
    MenuShown(Menu),
    SettingTabAdded {
        name: String,
    },
    /// The plugin asks to show its settings. The application answers with `Plugin::open_settings`.
    SettingsRequested,
    /// Whether the plugin wants [`HostEvent::LayoutChanged`].
    LayoutObserved {
        is_observing: bool,
    },
    /// Links to `action` go to this plugin as `HostEvent::LinkOpened`.
    LinkHandlerAdded {
        action: String,
    },
    /// The plugin can show views of this type. `Plugin::open_view` opens one, for example when the
    /// application restores its panes.
    ViewAdded {
        view_type: String,
    },
    ViewRemoved {
        view_type: String,
    },
    /// Files with these extensions open in a view of the plugin.
    ExtensionsAdded {
        extensions: Vec<String>,
        view_type: String,
    },
    /// The plugin processes sections of reading view. The application sends each section that a
    /// processor is for with `Plugin::render_section`.
    ProcessorAdded(Processor),
    /// The plugin has something to suggest while a person types, for `Plugin::suggest`.
    SuggestsAdded,
    /// The plugin has items for a menu of the application, which asks for them from now on with
    /// `Plugin::file_menu` or `Plugin::editor_menu`.
    AddsToMenu(MenuKind),
    ProcessorRemoved {
        id: u32,
    },
    LeafOpened(Leaf),
    LeafRevealed {
        id: String,
    },
    LeafClosed {
        id: String,
    },
    /// The plugin wants one of its views on the screen of a phone, which answers with
    /// `Plugin::show_view`.
    ViewRequested {
        view: String,
        target: OpenTarget,
    },
    /// A dialog of the plugin for a phone. What it shows follows as `ViewChanged`.
    ModalOpened {
        id: String,
        view: String,
        title: String,
    },
    /// What a view or a dialog shows on a phone from now on.
    ViewChanged {
        id: String,
        content: ViewContent,
    },
    /// The plugin took a view or a dialog off the screen of a phone.
    ViewClosed {
        id: String,
    },
    /// The items of the status bar that a phone shows from now on.
    StatusItemsChanged(Vec<StatusItem>),
    /// The static contributions of a Pitaya plugin.
    Contributed(Value),
    /// `Plugin::replace_texts` answers something else from now on. While `are_on` is false it changes
    /// nothing.
    TextRulesChanged {
        are_on: bool,
    },
    /// The plugin did something with a section after `Plugin::render_section` had said that it did
    /// not change. Comes once for each section.
    SectionChanged {
        id: u32,
    },
    /// The plugin has folds for notes, which `Plugin::find_folds` finds from now on.
    FoldsAdded,
    /// A command that something of the plugin ran, such as an item of the status bar.
    CommandFailed {
        name: String,
        reason: String,
    },
    NoticeShown {
        id: u32,
        text: String,
        /// Milliseconds. Zero keeps the notice until the user closes it.
        duration: f64,
    },
    NoticeHidden {
        id: u32,
    },
    /// The plugin used an API that Pitaya does not have. Each name is sent once per plugin.
    MissingApi {
        name: String,
    },
    /// Something the plugin started failed outside a call that the application is waiting for.
    Failed(Failure),
    Console {
        level: ConsoleLevel,
        text: String,
    },
    /// The plugin's runtime is gone. No event follows this one.
    Stopped(StopReason),
}

/// What the application tells a plugin.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    VaultChanged(VaultChange),
    MetadataChanged {
        path: VaultPath,
    },
    ActiveFileChanged {
        path: Option<VaultPath>,
    },
    /// The text or the selection of the active editor changed outside the plugin.
    /// Another text or selection in the active editor.
    EditorChanged {
        /// Whether the text is another one, and not only the selection.
        edited: bool,
    },
    /// Elements of the plugin have moved or have another size. Only for a plugin that asked for it
    /// with [`PluginEvent::LayoutObserved`].
    LayoutChanged,
    LayoutReady {
        /// Whether the vault opens now. Otherwise the user turned the plugin on later.
        is_opening: bool,
    },
    ThemeChanged {
        name: String,
        dark_mode: bool,
    },
    BookmarksChanged {
        bookmarks: Vec<Bookmark>,
    },
    ViewportChanged(Viewport),
    /// The user closed the pane of a leaf.
    LeafClosed {
        id: String,
    },
    /// The pane of a leaf is on the screen for the first time.
    LeafShown {
        id: String,
    },
    /// The user went to the pane of a leaf. `ActiveFileChanged` says when they leave it for a file.
    LeafFocused {
        id: String,
    },
    /// The user followed a link to an action that the plugin handles.
    LinkOpened {
        action: String,
        parameters: BTreeMap<String, String>,
    },
    /// What the user did on the rendering of a node. A click runs the default action of its element,
    /// so a click on a checkbox or on its label changes it without another event.
    Dom(DomEvent),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
    pub pixel_ratio: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DomEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub node: NodeId,
    /// What a text control holds after the user's edit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// What [`dom::Document::edit_value`](crate::dom::Document::edit_value) answered for the edit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<FieldSelection>,
    /// Members of the event, such as `clientX` or `key`.
    #[serde(flatten)]
    pub details: Map<String, Value>,
}

impl DomEvent {
    pub fn new(kind: impl Into<String>, node: NodeId) -> Self {
        Self {
            kind: kind.into(),
            node,
            value: None,
            revision: None,
            checked: None,
            selection: None,
            details: Map::new(),
        }
    }
}

/// The end of the status bar that an item is at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StatusSide {
    Left,
    #[default]
    Right,
}

/// An item of the status bar as data.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct StatusItem {
    pub id: String,
    pub side: StatusSide,
    pub text: Option<String>,
    pub icon: Option<String>,
    pub tooltip: Option<String>,
    /// What `Plugin::run_command` runs when the user presses it.
    pub command: Option<String>,
}

/// What a view shows where the application draws it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum ViewContent {
    /// The code of the view is not there yet.
    Loading,
    /// A `ViewDescriptor` of the API for plugins.
    Ready {
        descriptor: Value,
    },
    Failed {
        message: String,
    },
}

/// A context menu of the application that plugins add to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuKind {
    File,
    Editor,
}

/// A menu that a plugin shows at a point of the window, in pixels. `Plugin::close_menu` ends it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Menu {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub entries: Vec<MenuEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum MenuEntry {
    Item(MenuItem),
    /// Text above other items. A submenu is one, with its items after it.
    Heading {
        title: String,
    },
    Separator,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MenuItem {
    /// What `Plugin::close_menu` gets when the user chooses it.
    pub index: usize,
    pub title: String,
    pub icon: Option<String>,
    pub checked: bool,
    pub disabled: bool,
    /// Whether it deletes something.
    pub warning: bool,
}

/// Something that a plugin does with the sections of a note in reading view.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Processor {
    pub id: u32,
    /// A processor with a language is only for code blocks in it. Others are for every section.
    pub language: Option<String>,
    /// Lower ones run first.
    pub sort_order: f64,
}

/// A top-level block of a note that reading view is about to show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PreviewSection {
    /// The application picks it. Rendering the same id again replaces the section.
    pub id: u32,
    /// The rendering of the whole note that the section belongs to.
    pub document: u32,
    pub path: VaultPath,
    pub html: String,
}

/// What a plugin made of a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct RenderedSection {
    /// The section in the plugin's document. It can still change until it is released.
    pub node: NodeId,
    /// Whether the plugin did something with the section. The application draws its own otherwise,
    /// until a `PluginEvent::SectionChanged`.
    pub changed: bool,
}

/// What a plugin suggests at the caret. `from` and `to` are around the text that a suggestion takes
/// the place of, in UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct EditorSuggestions {
    pub from: usize,
    pub to: usize,
    pub items: Vec<EditorSuggestion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct EditorSuggestion {
    pub label: String,
    /// What the plugin shows below or next to the label. Often empty.
    pub detail: String,
}

/// What a plugin says about a value for a property of its type.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EncodedProperty {
    /// What the note stores.
    Valid(Value),
    /// Why the value cannot be used.
    Invalid(String),
}

/// What a plugin folds in a note, as far as it got in one turn. Lines count from one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FoundFolds {
    /// The line that stays and the last one that hides.
    pub folds: Vec<(usize, usize)>,
    /// The line to go on from, while there are more.
    pub next: Option<usize>,
}

/// How a part of a text shows.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShownAs {
    /// Another text in its place.
    Text(String),
    /// The text itself, with these classes of the plugin's `styles.css`.
    ClassName(String),
    /// These runs in its place, one after the other.
    Runs(Vec<TextRun>),
}

/// A part of a text that shows with one look.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRun {
    pub text: String,
    /// Classes of the plugin's `styles.css`.
    #[serde(default)]
    pub class_name: Option<String>,
    /// Where a click leads.
    #[serde(default)]
    pub href: Option<String>,
    #[serde(default)]
    pub is_code: bool,
}

/// Where a text shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextSurface {
    LivePreview,
    ReadingView,
    Export,
}

/// How what is from `from` to `to` shows, in UTF-16 code units. The note keeps what it has.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TextReplacement {
    pub from: usize,
    pub to: usize,
    pub shown: ShownAs,
    /// Of two that overlap the one that starts first shows. This decides when they start together.
    pub priority: f64,
}

/// Where a section is in its note. Lines count from zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionInfo {
    /// The text of the whole note.
    pub text: String,
    pub line_start: usize,
    pub line_end: usize,
}

/// The application's side of the boundary. The crate has checked permissions and paths before it
/// calls any of these.
///
/// Methods that return a value run on the plugin's thread and answer from memory. Methods that
/// take a [`Reply`] start the work elsewhere and return at once.
pub trait Host: Send + Sync + 'static {
    fn vault_entries(&self) -> HostResult<Vec<VaultEntry>>;
    fn metadata(&self, path: &VaultPath) -> HostResult<Option<FileMetadata>>;
    fn links(&self) -> HostResult<Links>;
    /// The file that `[[link]]` in the note at `source` leads to. The guest has simple rules of its
    /// own for a host without an index.
    fn link_target(&self, _link: &str, _source: &VaultPath) -> HostResult<Option<VaultPath>> {
        Err(HostError::Unsupported("an index of links"))
    }
    /// The shortest text for `[[text]]` that leads to a file, without the extension of a note.
    fn link_text(&self, _path: &VaultPath) -> HostResult<Option<String>> {
        Err(HostError::Unsupported("an index of links"))
    }
    fn tags(&self) -> HostResult<BTreeMap<String, u32>>;
    fn editor(&self) -> HostResult<Option<EditorState>>;
    fn edit(&self, edit: EditorEdit) -> HostResult<EditorState>;
    fn insert_text(&self, text: &str, replace_selection: bool) -> HostResult<()>;
    fn run_editor_command(&self, command: EditorCommand) -> HostResult<()>;
    /// Scrolls the active editor to a part of its text, and to its middle when `center` is set.
    fn reveal_text(&self, range: Range<usize>, center: bool) -> HostResult<()>;
    /// The icons that the application draws for an element with `data-icon`. Obsidian's own names
    /// start with `lucide-`, and plugins take that prefix off to show them.
    fn icon_names(&self) -> HostResult<Vec<String>>;
    fn workspace(&self) -> HostResult<WorkspaceState>;
    fn theme_name(&self) -> HostResult<String>;
    fn bookmarks(&self) -> HostResult<Vec<Bookmark>>;
    /// The boxes of elements as of the last frame, in the order of `nodes`. `None` for one that is
    /// not drawn.
    fn layout_boxes(
        &self,
        plugin: &PluginId,
        nodes: &[NodeId],
    ) -> HostResult<Vec<Option<LayoutBox>>>;
    fn enabled_plugins(&self) -> HostResult<Vec<PluginId>>;
    /// Where the plugin's `indexedDB` is kept.
    fn database_location(&self, plugin: &PluginId) -> HostResult<DatabaseLocation>;
    /// The application's and the theme's CSS, in the order of the cascade. A plugin that may read
    /// the theme gets it as `document.styleSheets`, and its own elements are computed with it.
    fn style_sheets(&self) -> HostResult<Vec<Arc<str>>>;
    /// Where a section of `Plugin::render_section` is now. `None` when its note no longer has it.
    fn section_info(&self, plugin: &PluginId, id: u32) -> HostResult<Option<SectionInfo>>;
    /// Secrets belong to the vault. Every plugin with the permission sees all of them, because
    /// people pick one secret for several plugins.
    fn secret(&self, id: &str) -> HostResult<Option<String>>;
    fn set_secret(&self, id: &str, secret: String) -> HostResult<()>;
    fn secret_ids(&self) -> HostResult<Vec<String>>;
    fn stored_value(&self, plugin: &PluginId, key: &str) -> HostResult<Option<String>>;
    fn store_value(&self, plugin: &PluginId, key: &str, value: Option<String>) -> HostResult<()>;
    fn stored_keys(&self, plugin: &PluginId) -> HostResult<Vec<String>>;

    fn read(&self, path: VaultPath, reply: Reply<Vec<u8>>);
    /// Creates missing parent folders.
    fn write(
        &self,
        path: VaultPath,
        contents: Contents,
        mode: WriteMode,
        times: FileTimes,
        reply: Reply<()>,
    );
    fn create_folder(&self, path: VaultPath, reply: Reply<()>);
    /// Must refuse a folder that holds something of [`VaultPath::is_run_by_git`].
    fn rename(&self, from: VaultPath, to: VaultPath, reply: Reply<()>);
    /// Renames, and changes the links in other notes, which the user can refuse. An error when the
    /// file did not move.
    fn rename_with_links(&self, _from: VaultPath, _to: VaultPath, reply: Reply<()>) {
        reply.send(Err(HostError::Unsupported("changing links after a rename")));
    }
    /// Must refuse the same folders as [`rename`](Self::rename).
    fn delete(&self, path: VaultPath, target: DeleteTarget, reply: Reply<()>);
    fn stat(&self, path: VaultPath, reply: Reply<Option<VaultEntry>>);
    fn list(&self, path: VaultPath, reply: Reply<Vec<VaultEntry>>);
    fn send_http(&self, request: HttpRequest, reply: Reply<HttpResponse>);
    fn render_markdown(&self, markdown: String, source: VaultPath, reply: Reply<String>);
    fn open_file(&self, path: VaultPath, target: OpenTarget, new_tab: bool, reply: Reply<()>);
    fn open_markdown(
        &self,
        title: String,
        content: String,
        target: OpenTarget,
        new_tab: bool,
        reply: Reply<()>,
    );
    /// Toggles when `bookmarked` is `None`. The answer is the bookmark that the note has afterwards.
    fn set_bookmark(
        &self,
        path: VaultPath,
        bookmarked: Option<bool>,
        reply: Reply<Option<Bookmark>>,
    );
    fn read_clipboard(&self, reply: Reply<String>);
    fn write_clipboard(&self, text: String, reply: Reply<()>);
    fn open_external(&self, url: String, reply: Reply<()>);
    fn notification_permission(&self, reply: Reply<NotificationPermission>);
    fn notify(&self, plugin: &PluginId, notification: Notification, reply: Reply<()>);

    /// Called on the plugin's thread, in the order in which things happened.
    fn event(&self, plugin: &PluginId, event: PluginEvent);
}
