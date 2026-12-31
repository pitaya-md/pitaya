/// A handle to an element of the caller's tree. Handles are cheap: a reference or an index pair.
///
/// Names returned by [`Element::local_name`] and [`Element::attribute`] keys are ASCII lowercase.
pub trait Element: Sized {
    fn parent(&self) -> Option<Self>;
    fn previous_sibling(&self) -> Option<Self>;
    fn next_sibling(&self) -> Option<Self>;
    fn first_child(&self) -> Option<Self>;
    /// Whether both handles stand for the same element.
    fn is(&self, other: &Self) -> bool;

    fn local_name(&self) -> &str;
    fn id(&self) -> Option<&str>;
    fn each_class(&self, visit: &mut dyn FnMut(&str));
    fn has_class(&self, class: &str) -> bool;
    fn each_attribute(&self, visit: &mut dyn FnMut(&str));
    fn attribute(&self, name: &str) -> Option<&str>;
    fn state(&self) -> ElementState;

    /// Whether the element has neither elements nor text inside.
    fn is_empty(&self) -> bool {
        self.first_child().is_none()
    }

    /// Whether no element comes before this one in its parent.
    fn is_first_child(&self) -> bool {
        self.previous_sibling().is_none()
    }

    /// Whether no element comes after this one in its parent.
    fn is_last_child(&self) -> bool {
        self.next_sibling().is_none()
    }

    /// Element siblings before this one. Override it when the tree stores child positions.
    fn siblings_before(&self) -> usize {
        std::iter::successors(self.previous_sibling(), Self::previous_sibling).count()
    }

    /// Element siblings after this one. Override it when the tree stores child positions.
    fn siblings_after(&self) -> usize {
        std::iter::successors(self.next_sibling(), Self::next_sibling).count()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ElementState {
    pub hover: bool,
    pub focus: bool,
    pub active: bool,
    pub focus_visible: bool,
    pub focus_within: bool,
    /// Controls are either disabled or enabled. Other elements are neither.
    pub disabled: bool,
    pub enabled: bool,
    pub checked: bool,
    pub placeholder_shown: bool,
}
