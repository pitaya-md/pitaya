mod matching;
mod parsing;

use std::sync::Arc;

pub(crate) use matching::Matcher;
pub(crate) use parsing::{ParsedSelectors, parse_selector_list};

use crate::{ElementState, diagnostic::Position};

pub(crate) type SelectorList = Arc<[Selector]>;

#[derive(Debug)]
pub(crate) struct Selector {
    subject: Compound,
    context: Vec<(Combinator, Compound)>,
    pub(crate) pseudo_element: Option<PseudoElement>,
    specificity: Specificity,
    depth: usize,
    pub(crate) text: Box<str>,
    pub(crate) position: Position,
}

pub(crate) type Compound = Vec<Simple>;

/// A part of an element that rules can style although the tree does not have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    Before,
    After,
    Placeholder,
}

impl PseudoElement {
    pub(crate) const COUNT: usize = 3;

    pub const fn name(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
            Self::Placeholder => "placeholder",
        }
    }
}

/// What a selector tests that is neither in the tree nor in attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StateTest {
    Hover,
    Focus,
    FocusVisible,
    FocusWithin,
    Active,
    Disabled,
    Enabled,
    Checked,
    PlaceholderShown,
}

impl StateTest {
    pub(crate) const ALL: [Self; 9] = [
        Self::Hover,
        Self::Focus,
        Self::FocusVisible,
        Self::FocusWithin,
        Self::Active,
        Self::Disabled,
        Self::Enabled,
        Self::Checked,
        Self::PlaceholderShown,
    ];

    /// Copies what the test asks for.
    pub(crate) fn copy(self, from: ElementState, to: &mut ElementState) {
        match self {
            Self::Hover => to.hover = from.hover,
            Self::Focus => to.focus = from.focus,
            Self::FocusVisible => to.focus_visible = from.focus_visible,
            Self::FocusWithin => to.focus_within = from.focus_within,
            Self::Active => to.active = from.active,
            Self::Disabled => to.disabled = from.disabled,
            Self::Enabled => to.enabled = from.enabled,
            Self::Checked => to.checked = from.checked,
            Self::PlaceholderShown => to.placeholder_shown = from.placeholder_shown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

#[derive(Debug)]
pub(crate) enum Simple {
    Universal,
    Type(Box<str>),
    Id(Box<str>),
    Class(Box<str>),
    Attribute(AttributeTest),
    Root,
    /// The element that the selectors inside of `:has()` are relative to.
    Anchor,
    Empty,
    Language(Box<str>),
    Link,
    /// `:visited` and `:target`, which nothing here ever is.
    Never,
    State(StateTest),
    Position(ChildPosition),
    Has(SelectorList),
    Is(SelectorList),
    Where(SelectorList),
    Not(SelectorList),
}

#[derive(Debug)]
pub(crate) struct AttributeTest {
    name: Box<str>,
    operation: Option<AttributeOperation>,
}

#[derive(Debug)]
pub(crate) struct AttributeOperation {
    operator: AttributeOperator,
    value: Box<str>,
    ignores_case: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum AttributeOperator {
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ChildPosition {
    step: i32,
    offset: i32,
    from_end: bool,
    /// Counts only siblings with the same name.
    of_type: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Specificity {
    ids: u16,
    classes: u16,
    types: u16,
}

impl Specificity {
    const ID: Self = Self {
        ids: 1,
        classes: 0,
        types: 0,
    };
    const CLASS: Self = Self {
        ids: 0,
        classes: 1,
        types: 0,
    };
    const TYPE: Self = Self {
        ids: 0,
        classes: 0,
        types: 1,
    };

    fn plus(self, other: Self) -> Self {
        Self {
            ids: self.ids.saturating_add(other.ids),
            classes: self.classes.saturating_add(other.classes),
            types: self.types.saturating_add(other.types),
        }
    }
}

impl AttributeTest {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

impl Simple {
    fn specificity(&self) -> Specificity {
        match self {
            Self::Universal | Self::Where(_) | Self::Anchor => Specificity::default(),
            Self::Type(_) => Specificity::TYPE,
            Self::Id(_) => Specificity::ID,
            Self::Class(_)
            | Self::Attribute(_)
            | Self::Root
            | Self::Empty
            | Self::Language(_)
            | Self::Link
            | Self::Never
            | Self::State(_)
            | Self::Position(_) => Specificity::CLASS,
            Self::Is(list) | Self::Not(list) | Self::Has(list) => list
                .iter()
                .map(|selector| selector.specificity)
                .max()
                .unwrap_or_default(),
        }
    }

    fn depth(&self) -> usize {
        match self {
            Self::Is(list) | Self::Where(list) | Self::Not(list) | Self::Has(list) => list
                .iter()
                .map(|selector| selector.depth)
                .max()
                .unwrap_or(0),
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SubjectKey<'a> {
    Id(&'a str),
    Class(&'a str),
    Attribute(&'a str),
    Type(&'a str),
    Root,
}

impl Selector {
    pub(crate) fn specificity(&self) -> Specificity {
        self.specificity
    }

    /// Keys of which every matching element has at least one, or `None` when there is no such set.
    pub(crate) fn subject_keys(&self) -> Option<Vec<SubjectKey<'_>>> {
        compound_keys(&self.subject)
    }

    /// Visits every compound of the selector, nested ones included.
    pub(crate) fn each_compound<'a>(&'a self, visit: &mut dyn FnMut(&'a Compound)) {
        for compound in self
            .context
            .iter()
            .map(|(_, compound)| compound)
            .chain([&self.subject])
        {
            visit(compound);
            for simple in compound {
                if let Simple::Is(list)
                | Simple::Where(list)
                | Simple::Not(list)
                | Simple::Has(list) = simple
                {
                    list.iter()
                        .for_each(|selector| selector.each_compound(visit));
                }
            }
        }
    }
}

pub(crate) fn compound_keys(compound: &Compound) -> Option<Vec<SubjectKey<'_>>> {
    const LIMIT: usize = 256;
    let own_key = compound
        .iter()
        .filter_map(|simple| match simple {
            Simple::Id(id) => Some((0, SubjectKey::Id(id))),
            Simple::Class(class) => Some((1, SubjectKey::Class(class))),
            Simple::Attribute(test) => Some((2, SubjectKey::Attribute(&test.name))),
            Simple::Root => Some((3, SubjectKey::Root)),
            Simple::Type(name) => Some((4, SubjectKey::Type(name))),
            _ => None,
        })
        .min_by_key(|(rank, _)| *rank);
    if let Some((_, key)) = own_key {
        return Some(vec![key]);
    }
    compound.iter().find_map(|simple| {
        let (Simple::Is(list) | Simple::Where(list)) = simple else {
            return None;
        };
        let mut keys = Vec::new();
        for selector in list.iter() {
            for key in selector.subject_keys()? {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            if keys.len() > LIMIT {
                return None;
            }
        }
        Some(keys)
    })
}
