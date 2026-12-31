use std::{collections::BTreeMap, path::Path, sync::Arc};

use anyhow::Context as _;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vault::{Snapshot, StatePath, Vault, VaultPath};

use crate::{
    open_vault::moved_path,
    pane_tree::{PaneId, PaneTree},
};

pub(crate) const ROOT_PANE: &str = "root";
const RIGHT_SIDEBAR_WIDTH: f32 = 320.;
const SIDEBAR_WIDTH: f32 = 260.;

/// `.pitaya/workspace.json`: what a window shows of a vault. The other apps read the file too, so
/// it keeps their names and fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    pub panes: BTreeMap<PaneId, PaneState>,
    pub split_tree: PaneTree,
    pub active_pane_id: PaneId,
    pub left_sidebar: SidebarState,
    pub right_sidebar: SidebarState,
    pub expanded_folders: Vec<VaultPath>,
    /// What panels keep, by their id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub panels: BTreeMap<Arc<str>, Value>,
    /// The latest first.
    pub recent_command_ids: Vec<Arc<str>>,
    /// Whether the quick switcher shows the selected note.
    pub quick_finder_preview: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PaneState {
    pub id: Option<PaneId>,
    pub tabs: Vec<TabState>,
    pub active_tab_id: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TabState {
    pub id: Arc<str>,
    pub tab_type: TabType,
    pub file_kind: Option<String>,
    /// Absolute, as the desktop app writes it.
    pub file_path: String,
    pub view_id: Option<Arc<str>>,
    pub view_state: Option<Value>,
    pub title: String,
    pub is_pinned: bool,
    pub is_dirty: bool,
    pub is_ephemeral: bool,
    pub last_accessed: u64,
    pub is_suspended: bool,
    pub position: NotePosition,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabType {
    #[default]
    File,
    #[serde(other)]
    View,
}

/// What a tab showed last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NotePosition {
    pub anchor: usize,
    pub head: usize,
    pub scroll_top: f32,
    /// Where the folds start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<usize>,
    /// Whether the note showed for reading.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_reading: bool,
    /// Whether the note showed with all of its Markdown.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_source: bool,
}

impl From<&Value> for NotePosition {
    /// The start of the note, when the value is no position.
    fn from(state: &Value) -> Self {
        Self::deserialize(state).unwrap_or_default()
    }
}

impl From<NotePosition> for Value {
    fn from(position: NotePosition) -> Self {
        let mut state = json!({
            "anchor": position.anchor,
            "head": position.head,
            "scrollTop": position.scroll_top,
        });
        if !position.folds.is_empty() {
            state["folds"] = position.folds.into();
        }
        if position.is_reading {
            state["isReading"] = true.into();
        }
        if position.is_source {
            state["isSource"] = true.into();
        }
        state
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SidebarState {
    pub collapsed: bool,
    pub width: f32,
    /// The id of the panel that shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<Arc<str>>,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            collapsed: false,
            width: SIDEBAR_WIDTH,
            panel: None,
        }
    }
}

impl Default for TabState {
    fn default() -> Self {
        Self {
            id: Arc::default(),
            tab_type: TabType::File,
            file_kind: None,
            file_path: String::new(),
            view_id: None,
            view_state: None,
            title: String::new(),
            is_pinned: false,
            is_dirty: false,
            is_ephemeral: false,
            last_accessed: 0,
            is_suspended: false,
            position: NotePosition::default(),
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        let root = PaneId(ROOT_PANE.into());
        let pane = PaneState {
            id: Some(root.clone()),
            ..PaneState::default()
        };
        Self {
            panes: BTreeMap::from([(root.clone(), pane)]),
            split_tree: PaneTree::new(root.clone()),
            active_pane_id: root,
            left_sidebar: SidebarState::default(),
            right_sidebar: SidebarState {
                collapsed: true,
                width: RIGHT_SIDEBAR_WIDTH,
                ..SidebarState::default()
            },
            expanded_folders: Vec::new(),
            panels: BTreeMap::new(),
            recent_command_ids: Vec::new(),
            quick_finder_preview: true,
        }
    }
}

fn session_path() -> anyhow::Result<StatePath> {
    StatePath::parse("workspace.json").context("could not name the session file")
}

impl Session {
    /// The session of the last time, or a new one when the file is missing or damaged.
    pub(crate) fn read(vault: &Vault) -> Self {
        let read = session_path().and_then(|path| Ok(vault.read_state::<Self>(&path)?));
        let session = read.unwrap_or_else(|error| {
            log::error!("starting with an empty window: {error:#}");
            None
        });
        session.and_then(Self::validated).unwrap_or_default()
    }

    pub(crate) fn write(&self, vault: &Vault) -> anyhow::Result<()> {
        vault.update_state(&session_path()?, |stored: &mut Self| {
            stored.clone_from(self)
        })?;
        Ok(())
    }

    /// Has the tabs and the open folders follow a move that the session does not know of.
    pub(crate) fn follow_move(&mut self, from: &VaultPath, to: &VaultPath, vault: &Vault) {
        let (root, files) = (vault.location(), vault.snapshot());
        for pane in self.panes.values_mut() {
            for tab in &mut pane.tabs {
                let path = tab.vault_path(root, &files);
                if let Some(path) = path.and_then(|path| moved_path(&path, from, to)) {
                    tab.file_path = root.join(path.as_str()).display().to_string();
                }
            }
            pane.drop_double_tabs(root, &files);
        }
        for folder in &mut self.expanded_folders {
            if let Some(path) = moved_path(folder, from, to) {
                *folder = path;
            }
        }
    }

    fn validated(mut self) -> Option<Self> {
        let known: FxHashSet<_> = self.panes.keys().cloned().collect();
        self.split_tree = self.split_tree.validated(&known)?;
        let shown: FxHashSet<_> = self.split_tree.panes().into_iter().cloned().collect();
        self.panes.retain(|pane, _| shown.contains(pane));
        if !shown.contains(&self.active_pane_id) {
            self.active_pane_id = self.split_tree.panes().first().copied()?.clone();
        }
        for sidebar in [&mut self.left_sidebar, &mut self.right_sidebar] {
            if !sidebar.width.is_finite() {
                sidebar.width = SIDEBAR_WIDTH;
            }
        }
        Some(self)
    }
}

impl PaneState {
    /// Keeps one tab for each file. The active one stays.
    fn drop_double_tabs(&mut self, root: &Path, files: &Snapshot) {
        let active = self.active_tab_id.clone();
        let is_active = |tab: &TabState| active.as_ref() == Some(&tab.id);
        let file_of = |tab: &TabState| {
            let path = tab.vault_path(root, files);
            path.filter(|_| tab.tab_type == TabType::File)
        };
        let mut seen: FxHashSet<_> = self
            .tabs
            .iter()
            .filter(|tab| is_active(tab))
            .filter_map(file_of)
            .collect();
        self.tabs
            .retain(|tab| is_active(tab) || file_of(tab).is_none_or(|path| seen.insert(path)));
    }
}

impl TabState {
    /// The file of a tab, or the one that a view is about.
    /// After the vault moved, that is the longest end of the path that is in the vault.
    pub(crate) fn vault_path(&self, root: &Path, files: &Snapshot) -> Option<VaultPath> {
        if self.file_path.is_empty() {
            return None;
        }
        let path = Path::new(&self.file_path);
        if path.is_relative() {
            return VaultPath::parse(path.to_str()?).ok();
        }
        if let Ok(relative) = path.strip_prefix(root) {
            return VaultPath::parse(relative.to_str()?).ok();
        }
        let mut rest = path.components();
        while rest.next().is_some() {
            let end = rest.as_path().to_str()?;
            if let Ok(end) = VaultPath::parse(end)
                && files.contains(&end)
            {
                return Some(end);
            }
        }
        None
    }
}
