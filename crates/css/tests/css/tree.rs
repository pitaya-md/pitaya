use std::cell::Cell;

use css::{Element, ElementState};

/// A document written as indented selectors, one element per line: `div#id.class[name=value]`.
/// `:hover`, `:focus`, `:active`, `:disabled` and `:checked` set the state.
pub struct Tree {
    nodes: Vec<Node>,
    pub class_tests: Cell<usize>,
}

struct Node {
    parent: Option<usize>,
    siblings: Vec<usize>,
    name: String,
    id: Option<String>,
    classes: Vec<String>,
    attributes: Vec<(String, String)>,
    state: ElementState,
}

#[derive(Clone, Copy)]
pub struct Handle<'a> {
    tree: &'a Tree,
    index: usize,
}

impl Tree {
    pub fn parse(source: &str) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        let mut open: Vec<(usize, usize)> = Vec::new();
        for line in source.lines().filter(|line| !line.trim().is_empty()) {
            let indent = line.len() - line.trim_start().len();
            open.retain(|(open_indent, _)| *open_indent < indent);
            let parent = open.last().map(|(_, index)| *index);
            open.push((indent, nodes.len()));
            nodes.push(Node::parse(line.trim(), parent));
        }
        for index in 0..nodes.len() {
            nodes[index].siblings = (0..nodes.len())
                .filter(|other| nodes[*other].parent == nodes[index].parent)
                .collect();
        }
        Self {
            nodes,
            class_tests: Cell::new(0),
        }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn parent_of(&self, index: usize) -> Option<usize> {
        self.nodes[index].parent
    }

    pub fn node(&self, index: usize) -> Handle<'_> {
        Handle { tree: self, index }
    }

    pub fn find(&self, id: &str) -> usize {
        self.nodes
            .iter()
            .position(|node| node.id.as_deref() == Some(id) || node.name == id)
            .expect("the tree has the element")
    }
}

impl Node {
    fn parse(source: &str, parent: Option<usize>) -> Self {
        let mut node = Self {
            parent,
            siblings: Vec::new(),
            name: String::new(),
            id: None,
            classes: Vec::new(),
            attributes: Vec::new(),
            state: ElementState::default(),
        };
        let mut parts: Vec<String> = vec![String::new()];
        for character in source.chars() {
            let in_brackets = parts.last().is_some_and(|part| part.starts_with('['));
            if matches!(character, '#' | '.' | '[' | ':') && !in_brackets {
                parts.push(String::new());
            }
            if character == ']' {
                parts.push(String::new());
                continue;
            }
            parts
                .last_mut()
                .expect("parts is never empty")
                .push(character);
        }
        for part in parts {
            match part.split_at_checked(1) {
                Some(("#", id)) => node.id = Some(id.into()),
                Some((".", class)) => node.classes.push(class.into()),
                Some(("[", attribute)) => {
                    let (name, value) = attribute.split_once('=').unwrap_or((attribute, ""));
                    node.attributes.push((name.into(), value.into()));
                }
                Some((":", "hover")) => node.state.hover = true,
                Some((":", "focus")) => node.state.focus = true,
                Some((":", "active")) => node.state.active = true,
                Some((":", "disabled")) => node.state.disabled = true,
                Some((":", "checked")) => node.state.checked = true,
                Some(_) => node.name = part,
                None => {}
            }
        }
        node
    }
}

impl<'a> Handle<'a> {
    fn data(&self) -> &'a Node {
        &self.tree.nodes[self.index]
    }

    fn sibling(&self, offset: isize) -> Option<Self> {
        let siblings = &self.data().siblings;
        let position = siblings.iter().position(|index| *index == self.index)?;
        let index = *siblings.get(position.checked_add_signed(offset)?)?;
        Some(Self { index, ..*self })
    }
}

impl Element for Handle<'_> {
    fn parent(&self) -> Option<Self> {
        let index = self.data().parent?;
        Some(Self { index, ..*self })
    }

    fn previous_sibling(&self) -> Option<Self> {
        self.sibling(-1)
    }

    fn next_sibling(&self) -> Option<Self> {
        self.sibling(1)
    }

    fn first_child(&self) -> Option<Self> {
        let nodes = &self.tree.nodes;
        let index = nodes
            .iter()
            .position(|node| node.parent == Some(self.index))?;
        Some(Self { index, ..*self })
    }

    fn is(&self, other: &Self) -> bool {
        self.index == other.index
    }

    fn local_name(&self) -> &str {
        &self.data().name
    }

    fn id(&self) -> Option<&str> {
        self.data().id.as_deref()
    }

    fn each_class(&self, visit: &mut dyn FnMut(&str)) {
        self.data().classes.iter().for_each(|class| visit(class));
    }

    fn has_class(&self, class: &str) -> bool {
        self.tree.class_tests.set(self.tree.class_tests.get() + 1);
        self.data().classes.iter().any(|own| own == class)
    }

    fn each_attribute(&self, visit: &mut dyn FnMut(&str)) {
        self.data()
            .attributes
            .iter()
            .for_each(|(name, _)| visit(name));
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        let mut attributes = self.data().attributes.iter();
        attributes
            .find(|(own, _)| own == name)
            .map(|(_, value)| value.as_str())
    }

    fn state(&self) -> ElementState {
        self.data().state
    }
}
