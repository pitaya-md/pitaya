use std::{
    collections::BTreeMap,
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use indexmap::IndexMap;

use crate::{
    Bookmark, Contents, DatabaseLocation, DeleteTarget, EditorCommand, EditorEdit, EditorState,
    EntryKind, FileMetadata, FileTimes, Host, HostError, HostEvent, HostResult, HttpRequest,
    HttpResponse, LayoutBox, Links, Notification, NotificationPermission, OpenTarget, Plugin,
    PluginEvent, PluginId, PreviewSection, Reply, SectionInfo, Selection, VaultChange, VaultEntry,
    VaultPath, WorkspaceState, WriteMode, dom::NodeId,
};

/// 2024-01-01, so that runs are repeatable.
const EPOCH: u64 = 1_704_067_200_000;

/// What the application knows about Markdown. This crate does not read it.
pub trait NoteReader: Send + Sync + 'static {
    fn metadata(&self, text: &str) -> FileMetadata;
    fn sections(&self, text: &str) -> Vec<NoteSection>;
}

/// A top-level block of a note. Lines count from zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteSection {
    pub html: String,
    pub line_start: usize,
    pub line_end: usize,
}

/// A vault, an editor and a workspace that live in memory. It has no network, no clipboard of the
/// machine and no real files.
#[derive(Default)]
pub struct MemoryHost {
    state: Mutex<State>,
    reader: Option<Box<dyn NoteReader>>,
    database_folder: Option<PathBuf>,
    layout_box: Option<LayoutBox>,
    server: Mutex<Option<Server>>,
    plugins: Mutex<Vec<Weak<Plugin>>>,
}

/// Answers what plugins ask from the network. Nothing leaves this process.
pub type Server = fn(&HttpRequest) -> Option<HttpResponse>;

#[derive(Default)]
struct State {
    entries: BTreeMap<VaultPath, Entry>,
    editor: Option<OpenEditor>,
    editor_changed: bool,
    open_files: Vec<VaultPath>,
    bookmarks: Vec<Bookmark>,
    storage: IndexMap<(PluginId, String), String>,
    secrets: BTreeMap<String, String>,
    clipboard: String,
    notifications: Vec<Notification>,
    opened_urls: Vec<String>,
    events: Vec<PluginEvent>,
    style_sheets: Vec<Arc<str>>,
    shown_sections: Vec<(VaultPath, usize)>,
    clock: u64,
}

enum Entry {
    Folder,
    File {
        bytes: Vec<u8>,
        ctime: u64,
        mtime: u64,
    },
}

struct OpenEditor {
    path: VaultPath,
    version: u64,
    text: Vec<u16>,
    selections: Vec<Selection>,
    focused: bool,
    undone: Vec<Snapshot>,
    redone: Vec<Snapshot>,
    revealed: Option<Range<usize>>,
}

struct Snapshot {
    text: Vec<u16>,
    selections: Vec<Selection>,
}

impl OpenEditor {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            selections: self.selections.clone(),
        }
    }

    fn restore(&mut self, Snapshot { text, selections }: Snapshot) -> Snapshot {
        let current = self.snapshot();
        self.text = text;
        self.selections = selections;
        self.version += 1;
        current
    }
}

fn is_note(path: &VaultPath) -> bool {
    path.name().ends_with(".md") && !path.is_config()
}

impl State {
    fn text(&self, path: &VaultPath) -> Option<String> {
        match self.entries.get(path)? {
            Entry::File { bytes, .. } => Some(String::from_utf8_lossy(bytes).into_owned()),
            Entry::Folder => None,
        }
    }

    fn notes(&self) -> impl Iterator<Item = (&VaultPath, String)> {
        self.entries
            .keys()
            .filter(|path| is_note(path))
            .filter_map(|path| Some((path, self.text(path)?)))
    }

    /// The note that a link names by its path or by the end of its path.
    fn link_target(&self, link: &str) -> Option<&VaultPath> {
        let name = link.split('#').next().unwrap_or_default();
        let note = format!("{name}.md");
        let matches = |path: &&VaultPath| {
            [name, &note].iter().any(|name| {
                path.as_str()
                    .strip_suffix(name)
                    .is_some_and(|rest| rest.is_empty() || rest.ends_with('/'))
            })
        };
        self.entries
            .keys()
            .filter(matches)
            .min_by_key(|path| path.as_str().len())
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        EPOCH + self.clock
    }

    fn entry(&self, path: &VaultPath) -> Option<VaultEntry> {
        let path = path.clone();
        Some(match self.entries.get(&path)? {
            Entry::Folder => VaultEntry {
                path,
                kind: EntryKind::Folder,
                ctime: 0,
                mtime: 0,
                size: 0,
            },
            Entry::File {
                bytes,
                ctime,
                mtime,
            } => VaultEntry {
                path,
                kind: EntryKind::File,
                ctime: *ctime,
                mtime: *mtime,
                size: bytes.len() as u64,
            },
        })
    }

    fn existing(&self, path: &VaultPath) -> HostResult<VaultEntry> {
        self.entry(path)
            .ok_or_else(|| HostError::NotFound(path.clone()))
    }

    fn create_folders(&mut self, path: &VaultPath) -> Vec<VaultChange> {
        if path.is_root() || self.entries.contains_key(path) {
            return Vec::new();
        }
        let mut changes = path
            .parent()
            .map(|parent| self.create_folders(&parent))
            .unwrap_or_default();
        self.entries.insert(path.clone(), Entry::Folder);
        changes.extend(self.entry(path).map(|entry| VaultChange::Created { entry }));
        changes
    }

    fn write(
        &mut self,
        path: &VaultPath,
        contents: Vec<u8>,
        mode: WriteMode,
        times: FileTimes,
    ) -> HostResult<Vec<VaultChange>> {
        let now = self.tick();
        let previous = match (self.entries.remove(path), mode) {
            (Some(Entry::Folder), _) => {
                self.entries.insert(path.clone(), Entry::Folder);
                return Err(HostError::AlreadyExists(path.clone()));
            }
            (Some(file), WriteMode::Create) => {
                self.entries.insert(path.clone(), file);
                return Err(HostError::AlreadyExists(path.clone()));
            }
            (None, WriteMode::Replace) => return Err(HostError::NotFound(path.clone())),
            (Some(Entry::File { bytes, ctime, .. }), _) => Some((bytes, ctime)),
            (None, _) => None,
        };
        let mut changes = path
            .parent()
            .map(|parent| self.create_folders(&parent))
            .unwrap_or_default();
        let existed = previous.is_some();
        let (mut bytes, ctime) = previous.unwrap_or((Vec::new(), now));
        if mode == WriteMode::Append {
            bytes.extend(contents);
        } else {
            bytes = contents;
        }
        let file = Entry::File {
            bytes,
            ctime: times.ctime.unwrap_or(ctime),
            mtime: times.mtime.unwrap_or(now),
        };
        self.entries.insert(path.clone(), file);
        self.show_in_editor(path);
        let entry = self.existing(path)?;
        changes.push(if existed {
            VaultChange::Modified { entry }
        } else {
            VaultChange::Created { entry }
        });
        Ok(changes)
    }

    fn below(&self, folder: &VaultPath) -> Vec<VaultPath> {
        self.entries
            .keys()
            .filter(|path| path.starts_with(folder))
            .cloned()
            .collect()
    }

    fn editor_state(&self) -> Option<EditorState> {
        let editor = self.editor.as_ref()?;
        Some(EditorState {
            path: Some(editor.path.clone()),
            version: editor.version,
            text: String::from_utf16_lossy(&editor.text),
            selections: editor.selections.clone(),
            focused: editor.focused,
        })
    }

    fn show_in_editor(&mut self, path: &VaultPath) {
        let Some(text) = self.text(path) else { return };
        if let Some(editor) = self.editor.as_mut().filter(|editor| editor.path == *path) {
            let text: Vec<u16> = text.encode_utf16().collect();
            if editor.text != text {
                editor.text = text;
                editor.version += 1;
                self.editor_changed = true;
            }
        }
    }

    /// Saves what the editor shows, as the application does after an edit.
    fn save_editor(&mut self) -> HostResult<Vec<VaultChange>> {
        let Some(EditorState {
            path: Some(path),
            text,
            ..
        }) = self.editor_state()
        else {
            return Ok(Vec::new());
        };
        self.write(
            &path,
            text.into_bytes(),
            WriteMode::Upsert,
            FileTimes::default(),
        )
    }

    fn open(&mut self, path: &VaultPath) -> HostResult<()> {
        let text = match self.entries.get(path) {
            Some(Entry::File { bytes, .. }) => String::from_utf8_lossy(bytes),
            _ => return Err(HostError::NotFound(path.clone())),
        };
        self.editor = Some(OpenEditor {
            path: path.clone(),
            version: 1,
            text: text.encode_utf16().collect(),
            selections: vec![Selection { anchor: 0, head: 0 }],
            focused: true,
            undone: Vec::new(),
            redone: Vec::new(),
            revealed: None,
        });
        if !self.open_files.contains(path) {
            self.open_files.push(path.clone());
        }
        Ok(())
    }

    fn edit(&mut self, edit: EditorEdit) -> HostResult<EditorState> {
        let editor = self
            .editor
            .as_mut()
            .ok_or_else(|| HostError::Failed("no editor is active".to_owned()))?;
        if editor.version != edit.version {
            return Err(HostError::Conflict);
        }
        let mut text = Vec::with_capacity(editor.text.len());
        let mut position = 0;
        for change in &edit.changes {
            let valid = position <= change.from
                && change.from <= change.to
                && change.to <= editor.text.len();
            if !valid {
                return Err(HostError::Invalid(
                    "the changes are not in order".to_owned(),
                ));
            }
            text.extend_from_slice(&editor.text[position..change.from]);
            text.extend(change.insert.encode_utf16());
            position = change.to;
        }
        text.extend_from_slice(&editor.text[position..]);
        let end = text.len();
        if !edit.changes.is_empty() {
            let before = editor.snapshot();
            editor.undone.push(before);
            editor.redone.clear();
        }
        editor.text = text;
        if let Some(selections) = edit.selections {
            editor.selections = selections;
        }
        for selection in &mut editor.selections {
            selection.anchor = selection.anchor.min(end);
            selection.head = selection.head.min(end);
        }
        editor.version += 1;
        self.editor_state()
            .ok_or_else(|| HostError::Failed("no editor is active".to_owned()))
    }

    fn run_editor_command(&mut self, command: EditorCommand) -> HostResult<Vec<VaultChange>> {
        let editor = self
            .editor
            .as_mut()
            .ok_or_else(|| HostError::Failed("no editor is active".to_owned()))?;
        match command {
            EditorCommand::Focus => editor.focused = true,
            EditorCommand::Blur => editor.focused = false,
            EditorCommand::Undo => {
                if let Some(snapshot) = editor.undone.pop() {
                    let undone = editor.restore(snapshot);
                    editor.redone.push(undone);
                    return self.save_editor();
                }
            }
            EditorCommand::Redo => {
                if let Some(snapshot) = editor.redone.pop() {
                    let redone = editor.restore(snapshot);
                    editor.undone.push(redone);
                    return self.save_editor();
                }
            }
        }
        Ok(Vec::new())
    }
}

impl MemoryHost {
    pub fn new(files: impl IntoIterator<Item = (VaultPath, String)>) -> Self {
        let host = Self::default();
        let mut state = host.state();
        for (path, text) in files {
            let written = state.write(
                &path,
                text.into_bytes(),
                WriteMode::Upsert,
                FileTimes::default(),
            );
            debug_assert!(written.is_ok());
        }
        drop(state);
        host
    }

    /// Sends vault changes to `plugin` from now on.
    pub fn attach(&self, plugin: Weak<Plugin>) {
        self.plugins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(plugin);
    }

    /// Answers the plugins' network requests with `server`. Without one there is no network.
    pub fn serve(&self, server: Server) {
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = Some(server);
    }

    pub fn with_reader(self, reader: impl NoteReader) -> Self {
        Self {
            reader: Some(Box::new(reader)),
            ..self
        }
    }

    /// Answers with one box for every element, for plugins that only need some room. Without it, the
    /// host says that it has no layout.
    pub fn with_layout_box(self, width: f64, height: f64) -> Self {
        let layout_box = LayoutBox {
            x: 0.0,
            y: 0.0,
            width,
            height,
            client_width: width,
            client_height: height,
            content_width: width,
            content_height: height,
            scroll_width: width,
            scroll_height: height,
        };
        Self {
            layout_box: Some(layout_box),
            ..self
        }
    }

    /// Keeps the plugins' databases in files.
    pub fn with_database_folder(self, folder: PathBuf) -> Self {
        Self {
            database_folder: Some(folder),
            ..self
        }
    }

    /// Writes a file as if the user had changed it outside the plugin.
    pub fn save(&self, path: &VaultPath, text: &str) -> HostResult<()> {
        let changes = self.state().write(
            path,
            text.as_bytes().to_vec(),
            WriteMode::Upsert,
            FileTimes::default(),
        )?;
        self.announce(changes);
        Ok(())
    }

    pub fn sections(&self, path: &VaultPath) -> Vec<NoteSection> {
        let text = self.state().text(path);
        self.reader
            .as_ref()
            .zip(text)
            .map(|(reader, text)| reader.sections(&text))
            .unwrap_or_default()
    }

    /// Replaces the application's CSS. Tell the plugin with `HostEvent::ThemeChanged`.
    pub fn set_style_sheets(&self, sheets: impl IntoIterator<Item = &'static str>) {
        self.state().style_sheets = sheets.into_iter().map(Arc::from).collect();
    }

    /// The sections of a note as reading view would show them.
    pub fn show(&self, path: &VaultPath) -> Vec<PreviewSection> {
        let sections = self.sections(path);
        let mut state = self.state();
        let document = state.shown_sections.len() as u32;
        sections
            .into_iter()
            .enumerate()
            .map(|(index, section)| {
                state.shown_sections.push((path.clone(), index));
                PreviewSection {
                    id: state.shown_sections.len() as u32 - 1,
                    document,
                    path: path.clone(),
                    html: section.html,
                }
            })
            .collect()
    }

    /// Makes `path` the active file.
    pub fn open(&self, path: &VaultPath) -> HostResult<()> {
        self.state().open(path)?;
        self.broadcast(&HostEvent::ActiveFileChanged {
            path: Some(path.clone()),
        });
        Ok(())
    }

    pub fn select(&self, anchor: usize, head: usize) {
        if let Some(editor) = &mut self.state().editor {
            editor.selections = vec![Selection { anchor, head }];
        }
        self.broadcast(&HostEvent::EditorChanged { edited: false });
    }

    pub fn copy(&self, text: &str) {
        text.clone_into(&mut self.state().clipboard);
    }

    pub fn copied(&self) -> String {
        self.state().clipboard.clone()
    }

    pub fn file(&self, path: &str) -> Option<String> {
        let path = VaultPath::parse(path).ok()?;
        match self.state().entries.get(&path)? {
            Entry::File { bytes, .. } => String::from_utf8(bytes.clone()).ok(),
            Entry::Folder => None,
        }
    }

    pub fn editor_text(&self) -> Option<String> {
        self.state().editor_state().map(|editor| editor.text)
    }

    /// The part of the text that a plugin scrolled to last.
    pub fn revealed_text(&self) -> Option<String> {
        let state = self.state();
        let editor = state.editor.as_ref()?;
        let text = editor.text.get(editor.revealed.clone()?)?;
        Some(String::from_utf16_lossy(text))
    }

    pub fn notifications(&self) -> Vec<Notification> {
        self.state().notifications.clone()
    }

    pub fn opened_urls(&self) -> Vec<String> {
        self.state().opened_urls.clone()
    }

    /// Every event since the last call.
    pub fn take_events(&self) -> Vec<PluginEvent> {
        std::mem::take(&mut self.state().events)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn broadcast(&self, event: &HostEvent) {
        let plugins = self.plugins.lock().unwrap_or_else(PoisonError::into_inner);
        for plugin in plugins.iter().filter_map(Weak::upgrade) {
            plugin.send(event.clone());
        }
    }

    fn publish(&self, result: HostResult<Vec<VaultChange>>, reply: Reply<()>) {
        reply.send(result.map(|changes| self.announce(changes)));
    }

    fn announce(&self, changes: Vec<VaultChange>) {
        for change in changes {
            let path = match &change {
                VaultChange::Created { entry }
                | VaultChange::Modified { entry }
                | VaultChange::Renamed { entry, .. } => entry.path.clone(),
                VaultChange::Deleted { path } => path.clone(),
            };
            self.broadcast(&HostEvent::VaultChanged(change));
            if is_note(&path) && self.reader.is_some() {
                self.broadcast(&HostEvent::MetadataChanged { path });
            }
        }
        if std::mem::take(&mut self.state().editor_changed) {
            self.broadcast(&HostEvent::EditorChanged { edited: true });
        }
    }
}

impl Host for MemoryHost {
    fn vault_entries(&self) -> HostResult<Vec<VaultEntry>> {
        let state = self.state();
        Ok(state
            .entries
            .keys()
            .filter_map(|path| state.entry(path))
            .collect())
    }

    fn metadata(&self, path: &VaultPath) -> HostResult<Option<FileMetadata>> {
        let text = self.state().text(path).filter(|_| is_note(path));
        Ok(text.map(|text| {
            self.reader
                .as_ref()
                .map(|reader| reader.metadata(&text))
                .unwrap_or_default()
        }))
    }

    fn links(&self) -> HostResult<Links> {
        let mut links = Links::default();
        let Some(reader) = &self.reader else {
            return Ok(links);
        };
        let state = self.state();
        for (path, text) in state.notes() {
            let metadata = reader.metadata(&text);
            let mut resolved = BTreeMap::new();
            let mut unresolved = BTreeMap::new();
            for link in metadata.links.iter().chain(&metadata.embeds) {
                let count: &mut u32 = match state.link_target(&link.link) {
                    Some(target) => resolved.entry(target.to_string()).or_default(),
                    None => unresolved.entry(link.link.clone()).or_default(),
                };
                *count += 1;
            }
            links.resolved.insert(path.clone(), resolved);
            links.unresolved.insert(path.clone(), unresolved);
        }
        Ok(links)
    }

    fn tags(&self) -> HostResult<BTreeMap<String, u32>> {
        let mut tags = BTreeMap::new();
        let Some(reader) = &self.reader else {
            return Ok(tags);
        };
        for (_, text) in self.state().notes() {
            for tag in reader.metadata(&text).tags {
                *tags.entry(tag.tag).or_default() += 1;
            }
        }
        Ok(tags)
    }

    fn editor(&self) -> HostResult<Option<EditorState>> {
        Ok(self.state().editor_state())
    }

    fn edit(&self, edit: EditorEdit) -> HostResult<EditorState> {
        let mut state = self.state();
        let edited = state.edit(edit)?;
        let changes = state.save_editor()?;
        drop(state);
        self.announce(changes);
        Ok(edited)
    }

    fn insert_text(&self, text: &str, replace_selection: bool) -> HostResult<()> {
        let mut state = self.state();
        let Some(editor) = &state.editor else {
            return Ok(());
        };
        let Selection { anchor, head } = editor.selections[0];
        let from = anchor.min(head);
        let edit = EditorEdit {
            version: editor.version,
            changes: vec![crate::TextChange {
                from,
                to: if replace_selection {
                    anchor.max(head)
                } else {
                    from
                },
                insert: text.to_owned(),
            }],
            selections: None,
        };
        state.edit(edit)?;
        let changes = state.save_editor()?;
        drop(state);
        self.announce(changes);
        Ok(())
    }

    fn run_editor_command(&self, command: EditorCommand) -> HostResult<()> {
        let mut state = self.state();
        let changes = state.run_editor_command(command)?;
        drop(state);
        self.announce(changes);
        Ok(())
    }

    fn reveal_text(&self, range: Range<usize>, _center: bool) -> HostResult<()> {
        if let Some(editor) = &mut self.state().editor {
            editor.revealed = Some(range);
        }
        Ok(())
    }

    fn icon_names(&self) -> HostResult<Vec<String>> {
        Ok(["file-text", "pencil", "star"]
            .map(|name| format!("lucide-{name}"))
            .into())
    }

    fn workspace(&self) -> HostResult<WorkspaceState> {
        let state = self.state();
        Ok(WorkspaceState {
            active_file: state.editor.as_ref().map(|editor| editor.path.clone()),
            open_files: state.open_files.clone(),
        })
    }

    fn theme_name(&self) -> HostResult<String> {
        Ok("default".to_owned())
    }

    fn bookmarks(&self) -> HostResult<Vec<Bookmark>> {
        Ok(self.state().bookmarks.clone())
    }

    fn layout_boxes(&self, _: &PluginId, nodes: &[NodeId]) -> HostResult<Vec<Option<LayoutBox>>> {
        match self.layout_box {
            Some(layout_box) => Ok(vec![Some(layout_box); nodes.len()]),
            None => Err(HostError::Unsupported("layout")),
        }
    }

    fn enabled_plugins(&self) -> HostResult<Vec<PluginId>> {
        let plugins = self.plugins.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(plugins
            .iter()
            .filter_map(Weak::upgrade)
            .map(|plugin| plugin.id().clone())
            .collect())
    }

    fn database_location(&self, plugin: &PluginId) -> HostResult<DatabaseLocation> {
        Ok(match &self.database_folder {
            Some(folder) => DatabaseLocation::File(folder.join(format!("{plugin}.redb"))),
            None => DatabaseLocation::Memory,
        })
    }

    fn style_sheets(&self) -> HostResult<Vec<Arc<str>>> {
        Ok(self.state().style_sheets.clone())
    }

    fn section_info(&self, _plugin: &PluginId, id: u32) -> HostResult<Option<SectionInfo>> {
        let shown = self.state().shown_sections.get(id as usize).cloned();
        Ok(shown.and_then(|(path, index)| {
            let section = self.sections(&path).into_iter().nth(index)?;
            Some(SectionInfo {
                text: self.state().text(&path)?,
                line_start: section.line_start,
                line_end: section.line_end,
            })
        }))
    }

    fn secret(&self, id: &str) -> HostResult<Option<String>> {
        Ok(self.state().secrets.get(id).cloned())
    }

    fn set_secret(&self, id: &str, secret: String) -> HostResult<()> {
        self.state().secrets.insert(id.to_owned(), secret);
        Ok(())
    }

    fn secret_ids(&self) -> HostResult<Vec<String>> {
        Ok(self.state().secrets.keys().cloned().collect())
    }

    fn stored_value(&self, plugin: &PluginId, key: &str) -> HostResult<Option<String>> {
        let key = (plugin.clone(), key.to_owned());
        Ok(self.state().storage.get(&key).cloned())
    }

    fn store_value(&self, plugin: &PluginId, key: &str, value: Option<String>) -> HostResult<()> {
        let key = (plugin.clone(), key.to_owned());
        let storage = &mut self.state().storage;
        match value {
            Some(value) => storage.insert(key, value),
            None => storage.shift_remove(&key),
        };
        Ok(())
    }

    fn stored_keys(&self, plugin: &PluginId) -> HostResult<Vec<String>> {
        Ok(self
            .state()
            .storage
            .keys()
            .filter(|(owner, _)| owner == plugin)
            .map(|(_, key)| key.clone())
            .collect())
    }

    fn read(&self, path: VaultPath, reply: Reply<Vec<u8>>) {
        let result = match self.state().entries.get(&path) {
            Some(Entry::File { bytes, .. }) => Ok(bytes.clone()),
            Some(Entry::Folder) => Err(HostError::Invalid(format!("\"{path}\" is a folder"))),
            None => Err(HostError::NotFound(path)),
        };
        reply.send(result);
    }

    fn write(
        &self,
        path: VaultPath,
        contents: Contents,
        mode: WriteMode,
        times: FileTimes,
        reply: Reply<()>,
    ) {
        let result = self
            .state()
            .write(&path, contents.into_bytes(), mode, times);
        self.publish(result, reply);
    }

    fn create_folder(&self, path: VaultPath, reply: Reply<()>) {
        let changes = self.state().create_folders(&path);
        self.publish(Ok(changes), reply);
    }

    fn rename(&self, from: VaultPath, to: VaultPath, reply: Reply<()>) {
        let mut state = self.state();
        let result = if state.entries.contains_key(&to) {
            Err(HostError::AlreadyExists(to))
        } else if !state.entries.contains_key(&from) {
            Err(HostError::NotFound(from))
        } else {
            let mut changes = to
                .parent()
                .map(|parent| state.create_folders(&parent))
                .unwrap_or_default();
            for path in state.below(&from) {
                let rest = path.as_str()[from.as_str().len()..].trim_start_matches('/');
                if let (Ok(target), Some(entry)) = (to.join(rest), state.entries.remove(&path)) {
                    state.entries.insert(target, entry);
                }
            }
            changes.extend(
                state
                    .entry(&to)
                    .map(|entry| VaultChange::Renamed { from, entry }),
            );
            Ok(changes)
        };
        drop(state);
        self.publish(result, reply);
    }

    fn delete(&self, path: VaultPath, _target: DeleteTarget, reply: Reply<()>) {
        let mut state = self.state();
        let result = state.existing(&path).map(|_| {
            for child in state.below(&path) {
                state.entries.remove(&child);
            }
            vec![VaultChange::Deleted { path }]
        });
        drop(state);
        self.publish(result, reply);
    }

    fn stat(&self, path: VaultPath, reply: Reply<Option<VaultEntry>>) {
        let entry = if path.is_root() {
            Some(VaultEntry {
                path,
                kind: EntryKind::Folder,
                ctime: 0,
                mtime: 0,
                size: 0,
            })
        } else {
            self.state().entry(&path)
        };
        reply.send(Ok(entry));
    }

    fn list(&self, path: VaultPath, reply: Reply<Vec<VaultEntry>>) {
        let state = self.state();
        let result = if path.is_root() || state.entries.contains_key(&path) {
            Ok(state
                .entries
                .keys()
                .filter(|child| child.parent().as_ref() == Some(&path))
                .filter_map(|child| state.entry(child))
                .collect())
        } else {
            Err(HostError::NotFound(path))
        };
        drop(state);
        reply.send(result);
    }

    fn send_http(&self, request: HttpRequest, reply: Reply<HttpResponse>) {
        let server = *self.server.lock().unwrap_or_else(PoisonError::into_inner);
        reply.send(
            server.and_then(|answer| answer(&request)).ok_or_else(|| {
                HostError::Failed(format!("there is no network for {}", request.url))
            }),
        );
    }

    fn render_markdown(&self, markdown: String, _source: VaultPath, reply: Reply<String>) {
        reply.send(match &self.reader {
            Some(reader) => Ok(reader
                .sections(&markdown)
                .into_iter()
                .map(|section| section.html)
                .collect()),
            None => Err(HostError::Unsupported("Markdown rendering")),
        });
    }

    fn open_file(&self, path: VaultPath, _target: OpenTarget, _new_tab: bool, reply: Reply<()>) {
        reply.send(self.open(&path));
    }

    fn open_markdown(
        &self,
        _title: String,
        _content: String,
        _target: OpenTarget,
        _new_tab: bool,
        reply: Reply<()>,
    ) {
        reply.send(Err(HostError::Unsupported("temporary notes")));
    }

    fn set_bookmark(
        &self,
        path: VaultPath,
        bookmarked: Option<bool>,
        reply: Reply<Option<Bookmark>>,
    ) {
        let mut state = self.state();
        let position = state.bookmarks.iter().position(|it| it.path == path);
        let bookmark = match (position, bookmarked.unwrap_or(position.is_none())) {
            (Some(position), true) => Some(state.bookmarks[position].clone()),
            (Some(position), false) => {
                state.bookmarks.remove(position);
                None
            }
            (None, true) => {
                let added_at = state.tick();
                let bookmark = Bookmark { path, added_at };
                state.bookmarks.push(bookmark.clone());
                Some(bookmark)
            }
            (None, false) => None,
        };
        let bookmarks = state.bookmarks.clone();
        drop(state);
        self.broadcast(&HostEvent::BookmarksChanged { bookmarks });
        reply.send(Ok(bookmark));
    }

    fn read_clipboard(&self, reply: Reply<String>) {
        let text = self.state().clipboard.clone();
        reply.send(Ok(text));
    }

    fn write_clipboard(&self, text: String, reply: Reply<()>) {
        self.state().clipboard = text;
        reply.send(Ok(()));
    }

    fn open_external(&self, url: String, reply: Reply<()>) {
        self.state().opened_urls.push(url);
        reply.send(Ok(()));
    }

    fn notification_permission(&self, reply: Reply<NotificationPermission>) {
        reply.send(Ok(NotificationPermission::Granted));
    }

    fn notify(&self, _plugin: &PluginId, notification: Notification, reply: Reply<()>) {
        self.state().notifications.push(notification);
        reply.send(Ok(()));
    }

    fn event(&self, _plugin: &PluginId, event: PluginEvent) {
        self.state().events.push(event);
    }
}
