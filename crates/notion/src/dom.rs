//! The tree of an HTML page.

use std::{
    borrow::Cow,
    cell::{Ref, RefCell},
    collections::HashSet,
    rc::Rc,
};

use html5ever::{
    Attribute, LocalName, QualName,
    interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink},
    ns, parse_document,
    tendril::{StrTendril, TendrilSink},
};

pub(crate) struct Dom(Vec<Data>);

struct Data {
    parent: Option<usize>,
    children: Vec<usize>,
    kind: Kind,
}

enum Kind {
    /// The document, a comment, or anything else without a text of its own.
    Other,
    Text(StrTendril),
    Element(LocalName, Vec<Attribute>),
}

impl Dom {
    pub(crate) fn parse(html: &[u8]) -> Self {
        let sink = Sink(RefCell::new(vec![Data::new(Kind::Other)]));
        parse_document(sink, Default::default())
            .from_utf8()
            .one(html)
    }

    pub(crate) fn root(&self) -> Node<'_> {
        Node { dom: self, id: 0 }
    }
}

impl Data {
    fn new(kind: Kind) -> Self {
        Self {
            parent: None,
            children: Vec::new(),
            kind,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Node<'a> {
    dom: &'a Dom,
    id: usize,
}

impl<'a> Node<'a> {
    fn data(self) -> &'a Data {
        &self.dom.0[self.id]
    }

    pub(crate) fn children(self) -> impl DoubleEndedIterator<Item = Self> {
        let children = self.data().children.iter();
        children.map(move |id| Self { id: *id, ..self })
    }

    pub(crate) fn elements(self) -> impl DoubleEndedIterator<Item = Self> {
        self.children().filter(|child| !child.name().is_empty())
    }

    /// The name of an element in lower case, and nothing for any other node.
    pub(crate) fn name(self) -> &'a str {
        match &self.data().kind {
            Kind::Element(name, _) => name,
            _ => "",
        }
    }

    /// The text of a text node.
    pub(crate) fn own_text(self) -> Option<&'a str> {
        match &self.data().kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn attribute(self, name: &str) -> Option<&'a str> {
        let Kind::Element(_, attributes) = &self.data().kind else {
            return None;
        };
        let mut attributes = attributes.iter();
        let attribute = attributes.find(|attribute| &*attribute.name.local == name)?;
        Some(&attribute.value)
    }

    pub(crate) fn classes(self) -> impl Iterator<Item = &'a str> {
        let classes = self.attribute("class").unwrap_or_default();
        classes.split_ascii_whitespace()
    }

    pub(crate) fn has_class(self, class: &str) -> bool {
        self.classes().any(|name| name == class)
    }

    /// This node and all below it, in the order of the page.
    pub(crate) fn walk(self) -> impl Iterator<Item = Self> {
        let mut next = vec![self];
        std::iter::from_fn(move || {
            let node = next.pop()?;
            next.extend(node.children().rev());
            Some(node)
        })
    }

    pub(crate) fn find(self, is_it: impl Fn(Self) -> bool) -> Option<Self> {
        self.walk().find(|node| is_it(*node))
    }

    /// All text below this node. A line break is a line of its own.
    pub(crate) fn text(self) -> String {
        let mut text = String::new();
        for node in self.walk() {
            match node.name() {
                "br" => text.push('\n'),
                _ => text.push_str(node.own_text().unwrap_or_default()),
            }
        }
        text
    }
}

struct Sink(RefCell<Vec<Data>>);

#[derive(Clone)]
struct Handle {
    id: usize,
    /// Empty for what is not an element.
    name: Rc<QualName>,
}

impl Sink {
    fn add(&self, kind: Kind, name: QualName) -> Handle {
        let mut nodes = self.0.borrow_mut();
        nodes.push(Data::new(kind));
        Handle {
            id: nodes.len() - 1,
            name: Rc::new(name),
        }
    }

    fn detach(&self, id: usize) {
        let nodes = &mut *self.0.borrow_mut();
        if let Some(parent) = nodes[id].parent.take() {
            let siblings = &mut nodes[parent].children;
            if let Some(index) = siblings.iter().rposition(|sibling| *sibling == id) {
                siblings.remove(index);
            }
        }
    }

    fn insert(&self, parent: usize, index: usize, child: NodeOrText<Handle>) {
        let id = match child {
            NodeOrText::AppendNode(node) => node.id,
            NodeOrText::AppendText(text) => {
                let nodes = &mut *self.0.borrow_mut();
                let before = index.checked_sub(1);
                let before = before.map(|before| nodes[parent].children[before]);
                if let Some(Kind::Text(known)) = before.map(|before| &mut nodes[before].kind) {
                    known.push_tendril(&text);
                    return;
                }
                nodes.push(Data::new(Kind::Text(text)));
                nodes.len() - 1
            }
        };
        let nodes = &mut *self.0.borrow_mut();
        nodes[id].parent = Some(parent);
        nodes[parent].children.insert(index, id);
    }
}

fn no_name() -> QualName {
    QualName::new(None, ns!(), LocalName::default())
}

impl TreeSink for Sink {
    type Handle = Handle;
    type Output = Dom;
    type ElemName<'a> = &'a QualName;

    fn finish(self) -> Dom {
        Dom(self.0.into_inner())
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        Handle {
            id: 0,
            name: Rc::new(no_name()),
        }
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn same_node(&self, left: &Handle, right: &Handle) -> bool {
        left.id == right.id
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> &'a QualName {
        &target.name
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        target.clone()
    }

    fn is_mathml_annotation_xml_integration_point(&self, _: &Handle) -> bool {
        false
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _: ElementFlags) -> Handle {
        self.add(Kind::Element(name.local.clone(), attrs), name)
    }

    fn create_comment(&self, _: StrTendril) -> Handle {
        self.add(Kind::Other, no_name())
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> Handle {
        self.add(Kind::Other, no_name())
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = &child {
            self.detach(node.id);
        }
        let end = Ref::map(self.0.borrow(), |nodes| &nodes[parent.id].children).len();
        self.insert(parent.id, end, child);
    }

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = &child {
            self.detach(node.id);
        }
        let place = {
            let nodes = self.0.borrow();
            nodes[sibling.id].parent.and_then(|parent| {
                let mut siblings = nodes[parent].children.iter();
                Some((parent, siblings.rposition(|id| *id == sibling.id)?))
            })
        };
        if let Some((parent, index)) = place {
            self.insert(parent, index, child);
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        let has_parent = self.0.borrow()[element.id].parent.is_some();
        match has_parent {
            true => self.append_before_sibling(element, child),
            false => self.append(prev_element, child),
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        if let Kind::Element(_, known) = &mut self.0.borrow_mut()[target.id].kind {
            let names: HashSet<_> = known.iter().map(|known| known.name.clone()).collect();
            let missing = attrs.into_iter();
            known.extend(missing.filter(|attribute| !names.contains(&attribute.name)));
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.detach(target.id);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let nodes = &mut *self.0.borrow_mut();
        let children = std::mem::take(&mut nodes[node.id].children);
        for child in &children {
            nodes[*child].parent = Some(new_parent.id);
        }
        nodes[new_parent.id].children.extend(children);
    }
}
