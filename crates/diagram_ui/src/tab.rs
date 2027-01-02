use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, WeakEntity, Window, div,
};
use language::{Text, tr};
use serde_json::{Value, json};
use ui::{IconName, Label, Tone};
use vault::VaultPath;
use workspace::{
    Document, Flushed, IdTaken, Item, ItemEvent, ItemKind, ItemKinds, Location, OpenVault, Reveal,
    Workspace,
};

use crate::{
    source::{Content, Source},
    view::{DIAGRAM, DiagramView, Home},
    viewer::DiagramViewer,
};

const KIND: &str = "mermaid-diagram";
/// Where the state of a tab, and a link into it, say which diagram of the note it is.
const NTH: &str = "nth";
const GONE: Text = tr!("This diagram is not in the note any more");
/// How long the text of the note has to stay the same before the tab follows it.
const PAUSE: Duration = Duration::from_millis(150);

/// One Mermaid diagram of a note, in a tab.
pub(crate) struct DiagramTab {
    document: Entity<Document>,
    vault: WeakEntity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    nth: usize,
    /// `None` when the note does not have the diagram.
    shown: Option<Shown>,
    following: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

struct Shown {
    content: Content,
    view: Entity<DiagramView>,
    viewer: Entity<DiagramViewer>,
}

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("this tab has no note"))]
struct NoNote;

pub(crate) fn init(cx: &mut App) -> Result<(), IdTaken> {
    let kind = ItemKind::new(KIND, DIAGRAM, |request, _, cx| {
        let Some(path) = request.location.path.clone() else {
            return Task::ready(Err(NoNote.into()));
        };
        let vault = request.vault.clone();
        let document = vault.update(cx, |vault, cx| vault.open_document(&path, cx));
        cx.spawn(async move |cx| {
            let document = document.await?;
            let nth = request.location.state[NTH].as_u64().unwrap_or(0) as usize;
            let (vault, workspace) = (vault.downgrade(), request.workspace);
            Ok(cx.update(|cx| cx.new(|cx| DiagramTab::new(document, vault, workspace, nth, cx))))
        })
    });
    ItemKinds::add(kind.icon(IconName::Image), cx)
}

/// Shows a Mermaid diagram of a note in a tab. A note has one tab for its diagrams.
pub(crate) fn open_diagram(
    workspace: &mut Workspace,
    path: VaultPath,
    nth: usize,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let location = Location::new(KIND, Some(path), json!({ NTH: nth }));
    let reveal = Reveal::Subpath(format!("{NTH}={nth}"));
    workspace.pane().clone().update(cx, |pane, cx| {
        pane.open(location, Some(reveal), window, cx);
    });
}

impl EventEmitter<ItemEvent> for DiagramTab {}

impl Focusable for DiagramTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for DiagramTab {
    fn title(&self, _: &App) -> SharedString {
        DIAGRAM.into()
    }

    fn state(&self, _: &App) -> Value {
        json!({ NTH: self.nth })
    }

    fn show_subpath(&mut self, subpath: &str, cx: &mut Context<Self>) {
        let nth = subpath
            .strip_prefix(NTH)
            .and_then(|it| it.strip_prefix('='));
        if let Some(nth) = nth.and_then(|nth| nth.parse().ok())
            && nth != self.nth
        {
            self.nth = nth;
            self.shown = None;
            self.follow(cx);
            cx.emit(ItemEvent::Moved);
        }
    }

    fn has_problem(&self, cx: &App) -> bool {
        self.shown.is_none() || self.document.read(cx).problem().is_some()
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.document.read(cx).is_unsaved(cx)
    }

    fn source(&self, _: &App) -> Option<EntityId> {
        Some(self.document.entity_id())
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.document.update(cx, |document, cx| document.flush(cx))
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        self.vault
            .update(cx, |vault, _| vault.leave_to_draft(&self.document))
            .ok();
    }
}

impl DiagramTab {
    fn new(
        document: Entity<Document>,
        vault: WeakEntity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        nth: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = document.read(cx).buffer().clone();
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, _, cx| this.follow_soon(cx)),
            cx.observe(&document, |_, _, cx| cx.emit(ItemEvent::Changed)),
        ];
        let mut this = Self {
            document,
            vault,
            workspace,
            nth,
            shown: None,
            following: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    fn follow_soon(&mut self, cx: &mut Context<Self>) {
        self.following = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| {
                this.following = None;
                this.follow(cx);
            })
            .ok();
        }));
    }

    /// Shows what the note has now. Diagrams can come and go before this one, so one with the same
    /// text is the same diagram.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let text = self.document.read(cx).buffer().read(cx).snapshot();
        let mut contents = Source::diagrams(&text);
        let known = self.shown.as_ref().map(|shown| &shown.content);
        let is_there = contents.get(self.nth) == known;
        let moved = contents.iter().position(|content| Some(content) == known);
        if let Some(moved) = moved.filter(|_| !is_there) {
            self.nth = moved;
            cx.emit(ItemEvent::Moved);
        }
        let content = (self.nth < contents.len()).then(|| contents.swap_remove(self.nth));
        match (content, &mut self.shown) {
            (Some(content), Some(shown)) => {
                if shown.content != content {
                    shown.content = content.clone();
                    let view = &shown.view;
                    view.update(cx, |view, cx| view.set_content(content, cx));
                }
            }
            (Some(content), None) => {
                let home = Home {
                    document: self.document.clone(),
                    workspace: self.workspace.clone(),
                };
                let view = cx.new(|cx| DiagramView::new(content.clone(), home, cx));
                let focus = self.focus.clone();
                let viewer = cx.new(|cx| DiagramViewer::new(view.clone(), focus, false, cx));
                self.shown = Some(Shown {
                    content,
                    view,
                    viewer,
                });
            }
            (None, _) => self.shown = None,
        }
        cx.emit(ItemEvent::Changed);
        cx.notify();
    }
}

impl Render for DiagramTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tab = div().size_full();
        match &self.shown {
            Some(shown) => tab.child(shown.viewer.clone()),
            None => tab
                .track_focus(&self.focus)
                .flex()
                .items_center()
                .justify_center()
                .child(Label::new(GONE).tone(Tone::Muted)),
        }
    }
}
