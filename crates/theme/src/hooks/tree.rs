use css::{ColorScheme, ElementState};

use super::{Hook, HookState};
use crate::scheme_name;

/// The hooks of one theme as a document. Stylesheets match against it as they would in a browser.
pub(crate) struct Tree<'a> {
    pub(crate) theme_class: &'a str,
    pub(crate) option_classes: &'a [String],
    pub(crate) scheme: ColorScheme,
}

/// A node while the user hovers, focuses or presses the hook `pointed`.
#[derive(Clone, Copy)]
pub(crate) struct Element<'a> {
    tree: &'a Tree<'a>,
    node: Node,
    pointed: Hook,
    state: HookState,
}

/// Real hooks have unknown siblings, so `:first-child` and the like must not match them. The
/// edges stand for those siblings.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Node {
    Hook(Hook),
    FirstEdge(Hook),
    LastEdge(Hook),
}

impl<'a> Tree<'a> {
    pub(crate) fn element(&'a self, hook: Hook, state: HookState) -> Element<'a> {
        Element {
            tree: self,
            node: Node::Hook(hook),
            pointed: hook,
            state,
        }
    }
}

impl<'a> Element<'a> {
    fn at(self, node: Node) -> Self {
        Self { node, ..self }
    }

    fn hook(&self) -> Option<Hook> {
        match self.node {
            Node::Hook(hook) => Some(hook),
            Node::FirstEdge(_) | Node::LastEdge(_) => None,
        }
    }

    fn attributes(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        let hook = self.hook();
        let own = hook.map_or(&[][..], |hook| hook.markup().attributes);
        let scheme = (hook == Some(Hook::Body))
            .then(|| ("data-theme-scheme", scheme_name(self.tree.scheme)));
        own.iter().copied().chain(scheme)
    }

    fn classes(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        let hook = self.hook();
        let own = hook.map_or(&[][..], |hook| hook.markup().classes);
        let is_body = hook == Some(Hook::Body);
        let theme = is_body.then_some(self.tree.theme_class);
        let options = if is_body {
            self.tree.option_classes
        } else {
            &[]
        };
        let options = options.iter().map(String::as_str);
        own.iter().copied().chain(theme).chain(options)
    }
}

fn children(parent: Hook) -> impl DoubleEndedIterator<Item = Hook> {
    let is_child = move |hook: &Hook| hook.parent() == Some(parent);
    Hook::ALL.iter().copied().filter(is_child)
}

fn contains(ancestor: Hook, hook: Hook) -> bool {
    std::iter::successors(Some(hook), |hook| hook.parent()).any(|hook| hook == ancestor)
}

impl css::Element for Element<'_> {
    fn parent(&self) -> Option<Self> {
        let parent = match self.node {
            Node::Hook(hook) => hook.parent()?,
            Node::FirstEdge(parent) | Node::LastEdge(parent) => parent,
        };
        Some(self.at(Node::Hook(parent)))
    }

    fn previous_sibling(&self) -> Option<Self> {
        let node = match self.node {
            Node::FirstEdge(_) => return None,
            Node::LastEdge(parent) => children(parent)
                .next_back()
                .map_or(Node::FirstEdge(parent), Node::Hook),
            Node::Hook(hook) => {
                let parent = hook.parent()?;
                children(parent)
                    .take_while(|sibling| *sibling != hook)
                    .last()
                    .map_or(Node::FirstEdge(parent), Node::Hook)
            }
        };
        Some(self.at(node))
    }

    fn next_sibling(&self) -> Option<Self> {
        let node = match self.node {
            Node::LastEdge(_) => return None,
            Node::FirstEdge(parent) => children(parent)
                .next()
                .map_or(Node::LastEdge(parent), Node::Hook),
            Node::Hook(hook) => {
                let parent = hook.parent()?;
                children(parent)
                    .skip_while(|sibling| *sibling != hook)
                    .nth(1)
                    .map_or(Node::LastEdge(parent), Node::Hook)
            }
        };
        Some(self.at(node))
    }

    fn first_child(&self) -> Option<Self> {
        self.hook().map(|hook| self.at(Node::FirstEdge(hook)))
    }

    fn is(&self, other: &Self) -> bool {
        self.node == other.node
    }

    fn local_name(&self) -> &str {
        self.hook().map_or("", |hook| hook.markup().tag)
    }

    fn id(&self) -> Option<&str> {
        None
    }

    fn each_class(&self, visit: &mut dyn FnMut(&str)) {
        self.classes().for_each(visit);
    }

    fn has_class(&self, class: &str) -> bool {
        self.classes().any(|own| own == class)
    }

    fn each_attribute(&self, visit: &mut dyn FnMut(&str)) {
        self.attributes().for_each(|(name, _)| visit(name));
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes()
            .find(|(own, _)| *own == name)
            .map(|(_, value)| value)
    }

    fn state(&self) -> ElementState {
        let Some(hook) = self.hook() else {
            return ElementState::default();
        };
        let is_pointed = contains(hook, self.pointed);
        ElementState {
            hover: is_pointed && matches!(self.state, HookState::Hover | HookState::Active),
            active: is_pointed && self.state == HookState::Active,
            focus: hook == self.pointed && self.state == HookState::Focus,
            ..ElementState::default()
        }
    }
}
