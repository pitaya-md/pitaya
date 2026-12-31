use std::{rc::Rc, sync::Arc};

use css::Environment;
use gpui::{App, Context, Entity, EventEmitter, WeakEntity};
use plugin_host::DomEvent;
use plugin_host::dom::{Document, DomError, FieldSelection, Mutation, NodeId, NodeKind};
use rustc_hash::FxHashSet;
use ui::InstalledFonts;

use crate::{
    DomView, Unsupported,
    style::{Cause, Interaction, NodeStyles, Styles},
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScrollRequest {
    To { left: f32, top: f32 },
    IntoView { block: Arc<str> },
}

/// What the views of a document have to look at again. The document is already in its new state.
#[derive(Clone, Debug, Default)]
pub(crate) struct Changes {
    pub(crate) is_everything: bool,
    /// Nodes with other children or other text in them.
    pub(crate) children: FxHashSet<NodeId>,
    /// Nodes with another style, and whether it can move anything.
    pub(crate) styles: Vec<(NodeId, bool)>,
    /// Elements whose attributes or values are different, for those that draw what these say.
    pub(crate) contents: FxHashSet<NodeId>,
    pub(crate) scrolls: Vec<(NodeId, ScrollRequest)>,
    pub(crate) is_focus_moved: bool,
    pub(crate) is_drag_changed: bool,
}

impl Changes {
    fn everything() -> Self {
        Self {
            is_everything: true,
            ..Self::default()
        }
    }

    fn is_empty(&self) -> bool {
        !self.is_everything
            && !self.is_focus_moved
            && !self.is_drag_changed
            && self.children.is_empty()
            && self.styles.is_empty()
            && self.contents.is_empty()
            && self.scrolls.is_empty()
    }
}

type Send = dyn Fn(DomEvent, &mut App);

/// The interface's copy of a plugin's document, with the style of every node that shows. Several
/// views can draw parts of it.
pub struct PluginDocument {
    document: Document,
    styles: Styles,
    interaction: Interaction,
    /// What the plugin listens to on the document as a whole.
    listeners: FxHashSet<Arc<str>>,
    send: Box<Send>,
    views: Vec<WeakEntity<DomView>>,
}

impl EventEmitter<Rc<Changes>> for PluginDocument {}

impl PluginDocument {
    /// `send` takes what the user does in the views, for the plugin.
    pub fn new(send: impl Fn(DomEvent, &mut App) + 'static, cx: &Context<Self>) -> Self {
        Self {
            document: Document::default(),
            styles: Styles::new(InstalledFonts::new(cx)),
            interaction: Interaction::default(),
            listeners: FxHashSet::default(),
            send: Box::new(send),
            views: Vec::new(),
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub(crate) fn add_view(&mut self, view: WeakEntity<DomView>) {
        self.views.retain(|view| view.upgrade().is_some());
        self.views.push(view);
    }

    pub(crate) fn views(&self) -> impl Iterator<Item = Entity<DomView>> {
        self.views.iter().filter_map(WeakEntity::upgrade)
    }

    /// Everything that the plugin has used so far and that is not drawn.
    pub fn unsupported(&self) -> Vec<Unsupported> {
        let mut unsupported: Vec<_> = self.styles.unsupported().iter().cloned().collect();
        unsupported.sort();
        unsupported
    }

    pub(crate) fn report(&mut self, unsupported: Unsupported) {
        self.styles.report(unsupported);
    }

    /// Sets the sheets of the application, which are those that `Host::style_sheets` returns, and
    /// what their media conditions ask for.
    pub fn set_style_sheets(
        &mut self,
        sheets: &[Arc<str>],
        environment: Environment,
        cx: &mut Context<Self>,
    ) {
        self.styles
            .set_application(sheets, environment, InstalledFonts::new(cx));
        cx.emit(Rc::new(Changes::everything()));
        cx.notify();
    }

    pub fn environment(&self) -> Environment {
        self.styles.environment()
    }

    pub(crate) fn interaction(&self) -> &Interaction {
        &self.interaction
    }

    /// Whether the plugin listens to an event on a node or anywhere around it.
    pub(crate) fn hears(&self, node: NodeId, event: &str) -> bool {
        if self.listeners.contains(event) {
            return true;
        }
        let mut next = Some(node);
        while let Some(node) = next {
            let element = self.document.element(node);
            if element.is_some_and(|element| element.listeners.contains(event)) {
                return true;
            }
            next = self.document.get(node).map(|node| node.parent);
        }
        false
    }

    pub(crate) fn style(&mut self, node: NodeId) -> Option<Rc<NodeStyles>> {
        if self.styles.get(node).is_none() {
            self.styles.resolve(&self.document, &self.interaction, node);
        }
        self.styles.get(node).cloned()
    }

    /// Applies what the plugin changed, in the order that it did. After an error the copy is not
    /// what the plugin has any more, so the plugin has to stop.
    pub fn apply(
        &mut self,
        mutations: &[Mutation],
        cx: &mut Context<Self>,
    ) -> Result<(), DomError> {
        let mut batch = BatchState::default();
        for mutation in mutations {
            self.apply_one(mutation, &mut batch)?;
        }
        let BatchState {
            mut changes,
            affected,
            has_new_sheets,
            ..
        } = batch;
        if has_new_sheets && self.styles.follow_sheets(&self.document) {
            changes.is_everything = true;
        } else {
            changes.styles = self.restyle(affected);
        }
        changes
            .children
            .retain(|node| *node == NodeId::DOCUMENT || self.document.get(*node).is_some());
        if !changes.is_empty() {
            cx.emit(Rc::new(changes));
            cx.notify();
        }
        Ok(())
    }

    fn apply_one(&mut self, mutation: &Mutation, batch: &mut BatchState) -> Result<(), DomError> {
        let parent_of = |document: &Document, id| document.get(id).map(|node| node.parent);
        let is_sheet = |document: &Document, id| {
            document
                .element(id)
                .is_some_and(|element| &*element.tag == "style")
        };
        match mutation {
            Mutation::InsertElement {
                id, parent, tag, ..
            } => {
                batch.insert(*id, *parent);
                batch.has_new_sheets |= &**tag == "style";
            }
            Mutation::InsertText { id, parent, .. } => {
                batch.insert(*id, *parent);
                batch.has_new_sheets |= is_sheet(&self.document, *parent);
            }
            Mutation::Move { id, parent, .. } => {
                if let Some(old) = parent_of(&self.document, *id) {
                    batch.touch(old);
                }
                batch.touch(*parent);
                batch.affected.push((*id, Cause::Itself));
                batch.has_new_sheets = true;
            }
            Mutation::Remove { id } => {
                if let Some(parent) = parent_of(&self.document, *id) {
                    batch.touch(parent);
                    batch.has_new_sheets |= is_sheet(&self.document, parent);
                }
                batch.has_new_sheets |= is_sheet(&self.document, *id);
                self.styles.remove(*id);
                for (node, content) in self.document.descendants(*id) {
                    self.styles.remove(node);
                    batch.has_new_sheets |= matches!(
                        &content.kind,
                        NodeKind::Element(element) if &*element.tag == "style"
                    );
                }
            }
            Mutation::SetText { id, .. } => {
                if let Some(parent) = parent_of(&self.document, *id) {
                    if !batch.new.contains(&parent) {
                        batch.changes.children.insert(parent);
                    }
                    batch.has_new_sheets |= is_sheet(&self.document, parent);
                }
            }
            Mutation::SetAttribute { id, name, .. } | Mutation::RemoveAttribute { id, name } => {
                if !batch.new.contains(id) {
                    batch.changes.contents.insert(*id);
                    if self.styles.depends_on_attribute(name) {
                        batch.affected.push((*id, Cause::Itself));
                        batch.affected.extend(
                            parent_of(&self.document, *id).map(|parent| (parent, Cause::Contents)),
                        );
                    }
                }
            }
            Mutation::SetSelection { id, .. } => {
                batch.changes.contents.insert(*id);
            }
            Mutation::SetValue { id, .. } | Mutation::SetChecked { id, .. } => {
                batch.changes.contents.insert(*id);
                batch.affected.push((*id, Cause::Itself));
                batch
                    .affected
                    .extend(parent_of(&self.document, *id).map(|parent| (parent, Cause::Contents)));
            }
            Mutation::Listen { id, event } if *id == NodeId::DOCUMENT => {
                self.listeners.insert(event.clone());
            }
            Mutation::Unlisten { id, event } if *id == NodeId::DOCUMENT => {
                self.listeners.remove(event);
            }
            Mutation::Listen { .. } | Mutation::Unlisten { .. } => {}
            Mutation::Focus { .. } => batch.changes.is_focus_moved = true,
            Mutation::SetDragged { .. } => batch.changes.is_drag_changed = true,
            Mutation::ScrollTo { id, top, left } => {
                let request = ScrollRequest::To {
                    left: *left as f32,
                    top: *top as f32,
                };
                batch.changes.scrolls.push((*id, request));
            }
            Mutation::ScrollIntoView { id, block } => {
                let request = ScrollRequest::IntoView {
                    block: block.clone(),
                };
                batch.changes.scrolls.push((*id, request));
            }
            Mutation::SetSheet { .. } => batch.has_new_sheets = true,
        }
        self.document.apply(mutation)
    }

    /// Restyles nodes. The answer also tells whether each style can move anything.
    fn restyle(&mut self, mut affected: Vec<(NodeId, Cause)>) -> Vec<(NodeId, bool)> {
        if affected.is_empty() {
            return Vec::new();
        }
        if self.styles.stylist().depends_on_descendants() {
            let roots = self.document.children(NodeId::DOCUMENT).iter();
            affected.extend(roots.map(|root| (*root, Cause::Contents)));
        }
        let differing = self
            .styles
            .restyle(&self.document, &self.interaction, affected);
        differing
            .into_iter()
            .filter_map(|(node, old)| {
                let new = self.styles.get(node)?;
                Some((node, !new.has_layout_of(&old)))
            })
            .collect()
    }

    pub(crate) fn send(&self, event: DomEvent, cx: &mut App) {
        (self.send)(event, cx);
    }

    /// Tells the plugin where the user put the caret of a text field.
    pub(crate) fn select(
        &mut self,
        node: NodeId,
        selection: FieldSelection,
        cx: &mut Context<Self>,
    ) {
        if self.document.select(node, selection) == Ok(true) {
            let mut event = DomEvent::new("selectionchange", node);
            event.selection = Some(selection);
            self.send(event, cx);
        }
    }

    /// Follows what the user typed, or moved a slider to, and tells the plugin.
    pub(crate) fn edit_value(
        &mut self,
        node: NodeId,
        value: String,
        selection: Option<FieldSelection>,
        cx: &mut Context<Self>,
    ) {
        let Ok(revision) = self.document.edit_value(node, &value, selection) else {
            log::debug!("a control was removed while the user changed it");
            return;
        };
        let around = self.document.get(node).map(|content| content.parent);
        let mut affected = vec![(node, Cause::Itself)];
        affected.extend(around.map(|parent| (parent, Cause::Contents)));
        let mut changes = Changes {
            styles: self.restyle(affected),
            ..Changes::default()
        };
        changes.contents.insert(node);
        cx.emit(Rc::new(changes));
        cx.notify();
        let mut event = DomEvent::new("input", node);
        event.value = Some(value);
        event.revision = Some(revision);
        event.selection = selection;
        event
            .details
            .insert("inputType".into(), "insertText".into());
        self.send(event, cx);
    }

    /// Follows the pointer and the focus.
    pub(crate) fn set_interaction(&mut self, interaction: Interaction, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.interaction, interaction);
        let new = &self.interaction;
        let mut changed: FxHashSet<NodeId> = FxHashSet::default();
        changed.extend(old.hovered.symmetric_difference(&new.hovered));
        changed.extend(old.pressed.symmetric_difference(&new.pressed));
        changed.extend(old.around_focus.symmetric_difference(&new.around_focus));
        if old.focused != new.focused || old.shows_focus != new.shows_focus {
            changed.extend(old.focused.iter().chain(&new.focused));
        }
        let state = |interaction, node| self.styles.state(&self.document, interaction, node);
        let mut affected = Vec::new();
        for node in changed {
            if state(&old, node) != state(new, node) {
                let parent = self.document.get(node).map(|content| content.parent);
                affected.push((node, Cause::Itself));
                affected.extend(parent.map(|parent| (parent, Cause::Contents)));
            }
        }
        let styles = self.restyle(affected);
        if !styles.is_empty() {
            cx.emit(Rc::new(Changes {
                styles,
                ..Changes::default()
            }));
            cx.notify();
        }
    }
}

#[derive(Default)]
struct BatchState {
    changes: Changes,
    affected: Vec<(NodeId, Cause)>,
    /// Nodes that did not exist before, whose content nobody has drawn yet.
    new: FxHashSet<NodeId>,
    has_new_sheets: bool,
}

impl BatchState {
    fn insert(&mut self, id: NodeId, parent: NodeId) {
        self.new.insert(id);
        self.touch(parent);
    }

    fn touch(&mut self, parent: NodeId) {
        if !self.new.contains(&parent) && self.changes.children.insert(parent) {
            self.affected.push((parent, Cause::Children));
        }
    }
}
