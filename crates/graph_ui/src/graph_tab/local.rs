use std::sync::Arc;

use gpui::{Context, Entity, WeakEntity, Window};
use serde_json::Value;
use vault::VaultPath;
use workspace::{
    Edge, Followed, ItemEvent, Location, OpenIn, OpenItem, OpenVaultEvent, Pane, Workspace,
};

use super::GraphTab;
use crate::{answer::Near, options::LocalLinks};

/// What makes a tab about one note.
#[derive(Clone, Default)]
pub(super) struct Local {
    /// The note that was the last to be active. Nothing when it is gone.
    pub note: Option<VaultPath>,
    pub links: LocalLinks,
    /// Where that note is, and where others open.
    pub pane: Option<WeakEntity<Pane>>,
}

impl Local {
    pub fn read(state: &Value) -> Self {
        let note = state["note"].as_str();
        Self {
            note: note.and_then(|path| VaultPath::parse(path).ok()),
            links: LocalLinks::read(state["links"].clone()),
            pane: None,
        }
    }

    pub fn question(&self) -> Near {
        Near {
            note: self.note.clone(),
            links: self.links.clone(),
        }
    }
}

impl GraphTab {
    pub const LOCAL_ID: &'static str = "local-graph";

    pub(super) fn new_local(
        request: OpenItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let workspace = request.workspace.upgrade();
        let mut this = Self::new(request, window, cx);
        if let Some(workspace) = workspace {
            let follow = cx.observe(&workspace, |this, workspace, cx| {
                this.follow_active(&workspace, cx);
            });
            this._subscriptions.push(follow);
            // The workspace cannot be read before this tab is in it.
            cx.defer_in(window, move |this, _, cx| {
                this.follow_active(&workspace, cx)
            });
        }
        this
    }

    /// Shows what is near the note that a command is about, in the tab for that or in a new pane.
    pub(crate) fn open_local(
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let note = workspace.target_file(window, cx);
        let pane = workspace.pane().clone();
        let pane = pane.read(cx).active_path().is_some().then_some(pane);
        let location = Location::new(Self::LOCAL_ID, None, Value::Null);
        if !workspace.show_tab_of(&location, window, cx) {
            workspace.open_at_edge(location, Edge::Right, window, cx);
        }
        let shown = workspace.pane().read(cx).active_item();
        let Some((graph, note)) = shown.and_then(|item| item.downcast::<Self>()).zip(note) else {
            return;
        };
        graph.update(cx, |graph, cx| graph.follow(note, pane.as_ref(), cx));
    }

    /// The note in the middle, in a tab about one.
    pub fn note(&self) -> Option<&VaultPath> {
        self.local.as_ref()?.note.as_ref()
    }

    pub fn local_links(&self) -> Option<&LocalLinks> {
        Some(&self.local.as_ref()?.links)
    }

    pub fn set_local_links(&mut self, links: LocalLinks, cx: &mut Context<Self>) {
        let Some(local) = &mut self.local else {
            return;
        };
        if local.links != links {
            local.links = links;
            self.filters_changed(cx);
            cx.emit(ItemEvent::Moved);
        }
    }

    /// Nothing changes while the active tab is no file, as when it is this one.
    pub(super) fn follow_active(&mut self, workspace: &Entity<Workspace>, cx: &mut Context<Self>) {
        let pane = workspace.read(cx).pane().clone();
        if let Some(path) = pane.read(cx).active_path().cloned() {
            self.follow(path, Some(&pane), cx);
        }
    }

    fn follow(&mut self, path: VaultPath, pane: Option<&Entity<Pane>>, cx: &mut Context<Self>) {
        let vault = self.vault.read(cx);
        let note = vault.folder_pages().file_of(&path).clone();
        let is_file = vault.files().entry(&note).is_some_and(|it| !it.is_folder());
        let Some(local) = self.local.as_mut().filter(|_| is_file) else {
            return;
        };
        if let Some(pane) = pane {
            local.pane = Some(pane.downgrade());
        }
        if local.note.as_ref() != Some(&note) {
            self.set_note(Some(note), cx);
        }
    }

    fn set_note(&mut self, note: Option<VaultPath>, cx: &mut Context<Self>) {
        // The places of other graphs would pull this one out of shape.
        self.known = Arc::default();
        self.animation = None;
        self.camera = None;
        self.rename_note(note, cx);
    }

    fn rename_note(&mut self, note: Option<VaultPath>, cx: &mut Context<Self>) {
        if let Some(local) = &mut self.local {
            local.note = note;
        }
        self.filters_changed(cx);
        cx.emit(ItemEvent::Moved);
        cx.emit(ItemEvent::Changed);
    }

    pub(super) fn follow_file(&mut self, event: &OpenVaultEvent, cx: &mut Context<Self>) {
        let Some(note) = self.note() else {
            return;
        };
        match Followed::after(event, note) {
            Followed::Same => {}
            Followed::At(path) => self.rename_note(Some(path), cx),
            Followed::Gone => self.set_note(None, cx),
        }
    }

    /// Where something opens from here. The graph of a note stays beside what it is about.
    pub(super) fn leave_for(
        pane: Option<WeakEntity<Pane>>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> OpenIn {
        let (own, known) = (workspace.pane(), pane.and_then(|pane| pane.upgrade()));
        let others = || workspace.panes().filter(|pane| *pane != own);
        let known = others().find(|pane| Some(*pane) == known.as_ref()).cloned();
        let (place, pane) = match known {
            Some(pane) => (OpenIn::ActiveTab, Some(pane)),
            None => (OpenIn::NewTab, others().next().cloned()),
        };
        if let Some(pane) = pane {
            workspace.enter_pane(&pane, window, cx);
        }
        place
    }
}
