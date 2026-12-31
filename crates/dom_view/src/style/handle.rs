use std::cell::{Cell, RefCell};

use css::ElementState;
use plugin_host::dom::{Document, Element, NodeId};
use rustc_hash::{FxHashMap, FxHashSet};

/// What the user points at and has focused.
#[derive(Clone, Debug, Default)]
pub(crate) struct Interaction {
    pub(crate) hovered: FxHashSet<NodeId>,
    pub(crate) pressed: FxHashSet<NodeId>,
    pub(crate) focused: Option<NodeId>,
    /// The focused element and everything around it.
    pub(crate) around_focus: FxHashSet<NodeId>,
    pub(crate) shows_focus: bool,
}

/// The positions of elements among their siblings, looked up once for all children of a parent.
#[derive(Default)]
pub(super) struct Siblings {
    elements: RefCell<FxHashMap<NodeId, Box<[NodeId]>>>,
    positions: RefCell<FxHashMap<NodeId, usize>>,
}

/// What decides over a style besides the element and its ancestors, from the least to the most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Dependence {
    #[default]
    Nothing,
    /// How many siblings or children there are, as for `:nth-child()`.
    Count,
    /// What siblings or children are like.
    Others,
}

/// An element as selectors see it. It notes in `dependence` what a selector looked at beyond the
/// element and its ancestors.
#[derive(Clone, Copy)]
pub(super) struct Handle<'a> {
    document: &'a Document,
    interaction: &'a Interaction,
    dependence: &'a Cell<Dependence>,
    siblings: &'a Siblings,
    id: NodeId,
    element: &'a Element,
}

impl<'a> Handle<'a> {
    pub(super) fn new(
        document: &'a Document,
        interaction: &'a Interaction,
        dependence: &'a Cell<Dependence>,
        siblings: &'a Siblings,
        id: NodeId,
    ) -> Option<Self> {
        Some(Self {
            document,
            interaction,
            dependence,
            siblings,
            id,
            element: document.element(id)?,
        })
    }

    pub(super) fn id(&self) -> NodeId {
        self.id
    }

    pub(super) fn element(&self) -> &'a Element {
        self.element
    }

    fn at(&self, id: NodeId) -> Option<Self> {
        let element = self.document.element(id)?;
        Some(Self {
            id,
            element,
            ..*self
        })
    }

    fn depend(&self, dependence: Dependence) {
        self.dependence.set(self.dependence.get().max(dependence));
    }

    /// Runs `read` on the elements next to this one and its own position among them.
    fn among_siblings<R>(
        &self,
        dependence: Dependence,
        read: impl FnOnce(&[NodeId], usize) -> R,
    ) -> Option<R> {
        self.depend(dependence);
        let parent = self.document.get(self.id)?.parent;
        let mut elements = self.siblings.elements.borrow_mut();
        let elements = elements.entry(parent).or_insert_with(|| {
            let children = self.document.children(parent).iter().copied();
            let elements: Box<[_]> = children
                .filter(|child| self.document.element(*child).is_some())
                .collect();
            let positions = elements.iter().enumerate();
            self.siblings
                .positions
                .borrow_mut()
                .extend(positions.map(|(position, id)| (*id, position)));
            elements
        });
        let position = *self.siblings.positions.borrow().get(&self.id)?;
        Some(read(elements, position))
    }
}

impl css::Element for Handle<'_> {
    fn parent(&self) -> Option<Self> {
        self.at(self.document.get(self.id)?.parent)
    }

    fn previous_sibling(&self) -> Option<Self> {
        let id = self.among_siblings(Dependence::Others, |elements, position| {
            position.checked_sub(1).map(|previous| elements[previous])
        })??;
        self.at(id)
    }

    fn next_sibling(&self) -> Option<Self> {
        let id = self.among_siblings(Dependence::Others, |elements, position| {
            elements.get(position + 1).copied()
        })??;
        self.at(id)
    }

    fn first_child(&self) -> Option<Self> {
        self.depend(Dependence::Others);
        let mut children = self.document.children(self.id).iter();
        children.find_map(|child| self.at(*child))
    }

    fn is(&self, other: &Self) -> bool {
        self.id == other.id
    }

    fn is_empty(&self) -> bool {
        self.depend(Dependence::Count);
        self.document.children(self.id).is_empty()
    }

    fn local_name(&self) -> &str {
        &self.element.tag
    }

    fn id(&self) -> Option<&str> {
        self.element.attribute("id")
    }

    fn each_class(&self, visit: &mut dyn FnMut(&str)) {
        self.element.classes().for_each(visit);
    }

    fn has_class(&self, class: &str) -> bool {
        self.element.classes().any(|name| name == class)
    }

    fn each_attribute(&self, visit: &mut dyn FnMut(&str)) {
        self.element.attributes.keys().for_each(|name| visit(name));
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.element.attribute(name)
    }

    fn state(&self) -> ElementState {
        let interaction = self.interaction;
        let is_focused = interaction.focused == Some(self.id);
        ElementState {
            hover: interaction.hovered.contains(&self.id),
            active: interaction.pressed.contains(&self.id),
            focus: is_focused,
            focus_visible: is_focused && interaction.shows_focus,
            focus_within: interaction.around_focus.contains(&self.id),
            ..self.element.control_state()
        }
    }

    fn is_first_child(&self) -> bool {
        css::Element::siblings_before(self) == 0
    }

    fn is_last_child(&self) -> bool {
        css::Element::siblings_after(self) == 0
    }

    fn siblings_before(&self) -> usize {
        self.among_siblings(Dependence::Count, |_, position| position)
            .unwrap_or_default()
    }

    fn siblings_after(&self) -> usize {
        self.among_siblings(Dependence::Count, |elements, position| {
            elements.len() - position - 1
        })
        .unwrap_or_default()
    }
}
