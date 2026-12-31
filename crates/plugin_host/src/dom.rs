//! The host's copy of a plugin's DOM. The guest owns the nodes and sends what changed, and this
//! module turns those batches into typed mutations and a tree that a renderer can read.

use std::{collections::VecDeque, sync::Arc};

use indexmap::{IndexMap, IndexSet};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize, de};
use thiserror::Error;

const MAX_NODES: usize = 250_000;
const MAX_DEPTH: u32 = 1_024;

/// Identifies a connected node. A node gets a new id each time it is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(u32);

impl NodeId {
    /// The document, which holds the root element.
    pub const DOCUMENT: Self = Self(0);

    pub fn index(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    Html,
    Svg,
    MathMl,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mutation {
    InsertElement {
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
        tag: Arc<str>,
        namespace: Namespace,
        attributes: Vec<(Arc<str>, Arc<str>)>,
    },
    InsertText {
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
        text: Arc<str>,
    },
    Move {
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
    },
    Remove {
        id: NodeId,
    },
    SetAttribute {
        id: NodeId,
        name: Arc<str>,
        value: Arc<str>,
    },
    RemoveAttribute {
        id: NodeId,
        name: Arc<str>,
    },
    SetText {
        id: NodeId,
        text: Arc<str>,
    },
    SetValue {
        id: NodeId,
        value: Arc<str>,
        /// The last edit of the user that the plugin knew of when it set the value.
        revision: u32,
    },
    SetChecked {
        id: NodeId,
        checked: bool,
    },
    Listen {
        id: NodeId,
        event: Arc<str>,
    },
    Unlisten {
        id: NodeId,
        event: Arc<str>,
    },
    Focus {
        id: Option<NodeId>,
    },
    ScrollTo {
        id: NodeId,
        top: f64,
        left: f64,
    },
    ScrollIntoView {
        id: NodeId,
        block: Arc<str>,
    },
    /// A script changed the rules of a `<style>` element without changing its text, or with
    /// [`NodeId::DOCUMENT`] the sheets that the document adopted. [`Document::style_sheets`] has
    /// what applies.
    SetSheet {
        id: NodeId,
        text: Arc<str>,
    },
    /// The element that the user drags, once the plugin let the drag start.
    SetDragged {
        id: Option<NodeId>,
    },
    SetSelection {
        id: NodeId,
        selection: FieldSelection,
        /// As in [`Mutation::SetValue`].
        revision: u32,
    },
}

/// What is selected in a text field, in UTF-16 units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FieldSelection(pub u32, pub u32);

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DomError {
    #[error("the batch is malformed at value {0}")]
    Malformed(usize),
    #[error("node {} does not exist", .0.0)]
    UnknownNode(NodeId),
    #[error("node {} already exists", .0.0)]
    DuplicateNode(NodeId),
    #[error("node {} cannot hold what was sent for it", .0.0)]
    WrongKind(NodeId),
    #[error("node {} would contain itself", .0.0)]
    Cycle(NodeId),
    #[error("the tree has more than {MAX_NODES} nodes")]
    TooLarge,
    #[error("the tree is deeper than {MAX_DEPTH} nodes")]
    TooDeep,
}

#[derive(Debug, Clone, PartialEq)]
enum Item {
    Number(f64),
    Text(Arc<str>),
}

impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ItemVisitor;

        impl de::Visitor<'_> for ItemVisitor {
            type Value = Item;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a number or a string")
            }

            fn visit_u64<E>(self, value: u64) -> Result<Item, E> {
                Ok(Item::Number(value as f64))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Item, E> {
                Ok(Item::Number(value as f64))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Item, E> {
                Ok(Item::Number(value))
            }

            fn visit_str<E>(self, value: &str) -> Result<Item, E> {
                Ok(Item::Text(value.into()))
            }
        }

        deserializer.deserialize_any(ItemVisitor)
    }
}

/// What the guest sends: operation codes, each followed by its operands.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct Batch(Vec<Item>);

impl Batch {
    pub(crate) fn decode(self) -> Result<Vec<Mutation>, DomError> {
        let mut reader = Reader {
            items: self.0.into_iter(),
            position: 0,
        };
        let mut mutations = Vec::new();
        while let Some(operation) = reader.next_operation()? {
            mutations.push(reader.mutation(operation)?);
        }
        Ok(mutations)
    }
}

struct Reader {
    items: std::vec::IntoIter<Item>,
    position: usize,
}

impl Reader {
    fn next_operation(&mut self) -> Result<Option<u32>, DomError> {
        if self.items.len() == 0 {
            return Ok(None);
        }
        self.integer().map(Some)
    }

    fn mutation(&mut self, operation: u32) -> Result<Mutation, DomError> {
        Ok(match operation {
            1 => {
                let (id, parent, before) = (self.node()?, self.node()?, self.optional_node()?);
                let tag = self.text()?;
                let namespace = match self.integer()? {
                    0 => Namespace::Html,
                    1 => Namespace::Svg,
                    2 => Namespace::MathMl,
                    _ => return Err(self.malformed()),
                };
                let count = self.integer()?;
                let attributes = (0..count)
                    .map(|_| Ok((self.text()?, self.text()?)))
                    .collect::<Result<_, DomError>>()?;
                Mutation::InsertElement {
                    id,
                    parent,
                    before,
                    tag,
                    namespace,
                    attributes,
                }
            }
            2 => Mutation::InsertText {
                id: self.node()?,
                parent: self.node()?,
                before: self.optional_node()?,
                text: self.text()?,
            },
            3 => Mutation::Move {
                id: self.node()?,
                parent: self.node()?,
                before: self.optional_node()?,
            },
            4 => Mutation::Remove { id: self.node()? },
            5 => Mutation::SetAttribute {
                id: self.node()?,
                name: self.text()?,
                value: self.text()?,
            },
            6 => Mutation::RemoveAttribute {
                id: self.node()?,
                name: self.text()?,
            },
            7 => Mutation::SetText {
                id: self.node()?,
                text: self.text()?,
            },
            8 => Mutation::SetValue {
                id: self.node()?,
                value: self.text()?,
                revision: self.integer()?,
            },
            9 => Mutation::SetChecked {
                id: self.node()?,
                checked: self.integer()? != 0,
            },
            10 => Mutation::Listen {
                id: self.node()?,
                event: self.text()?,
            },
            11 => Mutation::Unlisten {
                id: self.node()?,
                event: self.text()?,
            },
            12 => Mutation::Focus {
                id: self.optional_node()?,
            },
            13 => Mutation::ScrollTo {
                id: self.node()?,
                top: self.number()?,
                left: self.number()?,
            },
            14 => Mutation::ScrollIntoView {
                id: self.node()?,
                block: self.text()?,
            },
            15 => Mutation::SetSheet {
                id: self.node()?,
                text: self.text()?,
            },
            16 => Mutation::SetDragged {
                id: self.optional_node()?,
            },
            17 => Mutation::SetSelection {
                id: self.node()?,
                selection: FieldSelection(self.integer()?, self.integer()?),
                revision: self.integer()?,
            },
            _ => return Err(self.malformed()),
        })
    }

    fn malformed(&self) -> DomError {
        DomError::Malformed(self.position)
    }

    fn number(&mut self) -> Result<f64, DomError> {
        self.position += 1;
        match self.items.next() {
            Some(Item::Number(number)) => Ok(number),
            _ => Err(self.malformed()),
        }
    }

    fn integer(&mut self) -> Result<u32, DomError> {
        let number = self.number()?;
        let integer = number as u32;
        if f64::from(integer) == number {
            Ok(integer)
        } else {
            Err(self.malformed())
        }
    }

    fn node(&mut self) -> Result<NodeId, DomError> {
        self.integer().map(NodeId)
    }

    fn optional_node(&mut self) -> Result<Option<NodeId>, DomError> {
        Ok(match self.node()? {
            NodeId::DOCUMENT => None,
            id => Some(id),
        })
    }

    fn text(&mut self) -> Result<Arc<str>, DomError> {
        self.position += 1;
        match self.items.next() {
            Some(Item::Text(text)) => Ok(text),
            _ => Err(self.malformed()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub tag: Arc<str>,
    pub namespace: Namespace,
    pub attributes: IndexMap<Arc<str>, Arc<str>>,
    pub children: Vec<NodeId>,
    /// The events that the plugin listens to on this node.
    pub listeners: IndexSet<Arc<str>>,
    /// What a form control holds now, when that differs from its attribute.
    pub value: Option<Arc<str>>,
    pub checked: Option<bool>,
    /// What a text field has selected.
    pub selection: FieldSelection,
    /// How often the user edited the value.
    revision: u32,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(AsRef::as_ref)
    }

    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attribute("class")
            .unwrap_or_default()
            .split_ascii_whitespace()
    }

    pub fn is_checked(&self) -> bool {
        let is_checked = self.checked;
        is_checked.unwrap_or_else(|| self.attribute("checked").is_some())
    }

    /// The part of an element's state that selectors ask for and only the element decides.
    pub fn control_state(&self) -> css::ElementState {
        let is_control = matches!(
            &*self.tag,
            "button" | "input" | "select" | "textarea" | "option" | "optgroup" | "fieldset"
        );
        let is_disabled = is_control && self.attribute("disabled").is_some();
        let is_field = matches!(&*self.tag, "input" | "textarea");
        let is_blank = || {
            let value = self.value.as_deref().or_else(|| self.attribute("value"));
            value.unwrap_or_default().is_empty()
        };
        css::ElementState {
            disabled: is_disabled,
            enabled: is_control && !is_disabled,
            checked: &*self.tag == "input" && self.is_checked(),
            placeholder_shown: is_field && self.attribute("placeholder").is_some() && is_blank(),
            ..css::ElementState::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Element(Element),
    Text(Arc<str>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub parent: NodeId,
    pub kind: NodeKind,
}

const VOID_ELEMENTS: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

fn escape_html(text: &str, html: &mut String) {
    for character in text.chars() {
        match character {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            character => html.push(character),
        }
    }
}

/// A plugin's connected nodes.
#[derive(Debug, Default)]
pub struct Document {
    nodes: FxHashMap<NodeId, Node>,
    roots: Vec<NodeId>,
    focused: Option<NodeId>,
    dragged: Option<NodeId>,
    /// The rules of `<style>` elements when they are not those of the text any more, and under
    /// [`NodeId::DOCUMENT`] the adopted ones.
    pub(crate) sheets: FxHashMap<NodeId, Arc<str>>,
    version: u64,
}

impl Document {
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.get(id)?.kind {
            NodeKind::Element(element) => Some(element),
            NodeKind::Text(_) => None,
        }
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        if id == NodeId::DOCUMENT {
            return &self.roots;
        }
        self.element(id)
            .map_or(&[], |element| element.children.as_slice())
    }

    /// Grows with every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Notes what the user typed into a control. The answer goes to the plugin with the event, so
    /// that a value that it set before it knew of the edit does not undo the edit.
    pub fn edit_value(
        &mut self,
        id: NodeId,
        value: &str,
        selection: Option<FieldSelection>,
    ) -> Result<u32, DomError> {
        let element = self.element_mut(id)?;
        element.value = Some(value.into());
        element.selection = selection.unwrap_or(element.selection);
        element.revision += 1;
        Ok(element.revision)
    }

    /// Notes what the user selects in a text field. The answer is whether that is news.
    pub fn select(&mut self, id: NodeId, selection: FieldSelection) -> Result<bool, DomError> {
        let element = self.element_mut(id)?;
        let is_news = element.selection != selection;
        element.selection = selection;
        Ok(is_news)
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    /// The element that the user drags, unless the plugin removed it.
    pub fn dragged(&self) -> Option<NodeId> {
        self.dragged
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The node and everything below it, in document order.
    pub fn descendants(&self, id: NodeId) -> impl Iterator<Item = (NodeId, &Node)> {
        let mut pending: Vec<NodeId> = self.children(id).iter().rev().copied().collect();
        std::iter::from_fn(move || {
            let id = pending.pop()?;
            pending.extend(self.children(id).iter().rev());
            Some((id, self.get(id)?))
        })
    }

    pub fn text_content(&self, id: NodeId) -> String {
        self.descendants(id)
            .filter_map(|(_, node)| match &node.kind {
                NodeKind::Text(text) => Some(&**text),
                NodeKind::Element(_) => None,
            })
            .collect()
    }

    /// What is in a node, as the HTML that another document can take in.
    pub fn inner_html(&self, id: NodeId) -> String {
        let mut html = String::new();
        self.write_html(id, false, &mut html);
        html
    }

    fn write_html(&self, id: NodeId, is_raw: bool, html: &mut String) {
        for child in self.children(id) {
            let Some(node) = self.get(*child) else {
                continue;
            };
            let element = match &node.kind {
                NodeKind::Text(text) if is_raw => {
                    html.push_str(text);
                    continue;
                }
                NodeKind::Text(text) => {
                    escape_html(text, html);
                    continue;
                }
                NodeKind::Element(element) => element,
            };
            html.push('<');
            html.push_str(&element.tag);
            for (name, value) in &element.attributes {
                html.push(' ');
                html.push_str(name);
                html.push_str("=\"");
                escape_html(value, html);
                html.push('"');
            }
            html.push('>');
            if VOID_ELEMENTS.contains(&&*element.tag) {
                continue;
            }
            self.write_html(*child, matches!(&*element.tag, "style" | "script"), html);
            html.push_str("</");
            html.push_str(&element.tag);
            html.push('>');
        }
    }

    pub fn find_class(&self, class: &str) -> Option<NodeId> {
        self.descendants(NodeId::DOCUMENT)
            .find(|(_, node)| match &node.kind {
                NodeKind::Element(element) => element.classes().any(|name| name == class),
                NodeKind::Text(_) => false,
            })
            .map(|(id, _)| id)
    }

    pub fn apply(&mut self, mutation: &Mutation) -> Result<(), DomError> {
        self.version += 1;
        match mutation {
            Mutation::InsertElement {
                id,
                parent,
                before,
                tag,
                namespace,
                attributes,
            } => self.insert(
                *id,
                *parent,
                *before,
                NodeKind::Element(Element {
                    tag: tag.clone(),
                    namespace: *namespace,
                    attributes: attributes.iter().cloned().collect(),
                    children: Vec::new(),
                    listeners: IndexSet::new(),
                    value: None,
                    checked: None,
                    revision: 0,
                    selection: FieldSelection::default(),
                }),
            ),
            Mutation::InsertText {
                id,
                parent,
                before,
                text,
            } => self.insert(*id, *parent, *before, NodeKind::Text(text.clone())),
            Mutation::Move { id, parent, before } => self.relocate(*id, *parent, *before),
            Mutation::Remove { id } => self.remove(*id),
            Mutation::SetAttribute { id, name, value } => {
                self.element_mut(*id)?
                    .attributes
                    .insert(name.clone(), value.clone());
                Ok(())
            }
            Mutation::RemoveAttribute { id, name } => {
                self.element_mut(*id)?.attributes.shift_remove(name);
                Ok(())
            }
            Mutation::SetText { id, text } => match self.nodes.get_mut(id) {
                Some(Node {
                    kind: NodeKind::Text(current),
                    ..
                }) => {
                    *current = text.clone();
                    self.forget_sheet(self.nodes[id].parent);
                    Ok(())
                }
                Some(_) => Err(DomError::WrongKind(*id)),
                None => Err(DomError::UnknownNode(*id)),
            },
            Mutation::SetValue {
                id,
                value,
                revision,
            } => {
                let element = self.element_mut(*id)?;
                // The user has typed since, and the plugin is about to hear of it.
                if *revision >= element.revision {
                    element.value = Some(value.clone());
                    let end = value.encode_utf16().count() as u32;
                    element.selection = FieldSelection(end, end);
                }
                Ok(())
            }
            Mutation::SetSelection {
                id,
                selection,
                revision,
            } => {
                let element = self.element_mut(*id)?;
                if *revision >= element.revision {
                    element.selection = *selection;
                }
                Ok(())
            }
            Mutation::SetChecked { id, checked } => {
                self.element_mut(*id)?.checked = Some(*checked);
                Ok(())
            }
            Mutation::Listen { id, event } => {
                if *id != NodeId::DOCUMENT {
                    self.element_mut(*id)?.listeners.insert(event.clone());
                }
                Ok(())
            }
            Mutation::Unlisten { id, event } => {
                if *id != NodeId::DOCUMENT {
                    self.element_mut(*id)?.listeners.shift_remove(event);
                }
                Ok(())
            }
            Mutation::Focus { id } => {
                if let Some(id) = id {
                    self.element_mut(*id)?;
                }
                self.focused = *id;
                Ok(())
            }
            Mutation::SetDragged { id } => {
                self.dragged = id.filter(|id| self.nodes.contains_key(id));
                Ok(())
            }
            Mutation::SetSheet { id, text } => {
                if *id != NodeId::DOCUMENT {
                    self.element_mut(*id)?;
                }
                self.sheets.insert(*id, text.clone());
                Ok(())
            }
            Mutation::ScrollTo { id, .. } | Mutation::ScrollIntoView { id, .. } => {
                self.element_mut(*id).map(drop)
            }
        }
    }

    fn element_mut(&mut self, id: NodeId) -> Result<&mut Element, DomError> {
        match self.nodes.get_mut(&id) {
            Some(Node {
                kind: NodeKind::Element(element),
                ..
            }) => Ok(element),
            Some(_) => Err(DomError::WrongKind(id)),
            None => Err(DomError::UnknownNode(id)),
        }
    }

    /// New text in a `<style>` element replaces what scripts made of its rules.
    fn forget_sheet(&mut self, parent: NodeId) {
        if parent != NodeId::DOCUMENT {
            self.sheets.remove(&parent);
        }
    }

    fn children_mut(&mut self, parent: NodeId) -> Result<&mut Vec<NodeId>, DomError> {
        if parent == NodeId::DOCUMENT {
            return Ok(&mut self.roots);
        }
        Ok(&mut self.element_mut(parent)?.children)
    }

    fn insert(
        &mut self,
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
        kind: NodeKind,
    ) -> Result<(), DomError> {
        if id == NodeId::DOCUMENT || self.nodes.contains_key(&id) {
            return Err(DomError::DuplicateNode(id));
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(DomError::TooLarge);
        }
        self.check_depth(parent)?;
        self.attach(id, parent, before)?;
        self.nodes.insert(id, Node { parent, kind });
        Ok(())
    }

    fn attach(
        &mut self,
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
    ) -> Result<(), DomError> {
        let siblings = self.children_mut(parent)?;
        let index = match before {
            None => siblings.len(),
            Some(before) => siblings
                .iter()
                .position(|&sibling| sibling == before)
                .ok_or(DomError::UnknownNode(before))?,
        };
        siblings.insert(index, id);
        self.forget_sheet(parent);
        Ok(())
    }

    fn detach(&mut self, id: NodeId) -> Result<(), DomError> {
        let parent = self.nodes.get(&id).ok_or(DomError::UnknownNode(id))?.parent;
        let siblings = self.children_mut(parent)?;
        if let Some(index) = siblings.iter().position(|&child| child == id) {
            siblings.remove(index);
        }
        self.forget_sheet(parent);
        Ok(())
    }

    fn relocate(
        &mut self,
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
    ) -> Result<(), DomError> {
        let mut ancestor = parent;
        while ancestor != NodeId::DOCUMENT {
            if ancestor == id {
                return Err(DomError::Cycle(id));
            }
            ancestor = self
                .nodes
                .get(&ancestor)
                .ok_or(DomError::UnknownNode(ancestor))?
                .parent;
        }
        self.check_depth(parent)?;
        self.detach(id)?;
        self.attach(id, parent, before)?;
        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = parent;
        }
        Ok(())
    }

    fn remove(&mut self, id: NodeId) -> Result<(), DomError> {
        self.detach(id)?;
        let mut pending = VecDeque::from([id]);
        while let Some(id) = pending.pop_front() {
            if self.dragged == Some(id) {
                self.dragged = None;
            }
            if self.focused == Some(id) {
                self.focused = None;
            }
            self.sheets.remove(&id);
            if let Some(Node {
                kind: NodeKind::Element(element),
                ..
            }) = self.nodes.remove(&id)
            {
                pending.extend(element.children);
            }
        }
        Ok(())
    }

    fn check_depth(&self, parent: NodeId) -> Result<(), DomError> {
        let mut depth = 0;
        let mut ancestor = parent;
        while ancestor != NodeId::DOCUMENT {
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(DomError::TooDeep);
            }
            ancestor = self
                .nodes
                .get(&ancestor)
                .ok_or(DomError::UnknownNode(ancestor))?
                .parent;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn apply(document: &mut Document, batch: &str) -> Result<(), DomError> {
        let batch: Batch = serde_json::from_str(batch).unwrap();
        for mutation in batch.decode()? {
            document.apply(&mutation)?;
        }
        Ok(())
    }

    fn sample() -> Document {
        let mut document = Document::default();
        apply(
            &mut document,
            r#"[1,1,0,0,"div",0,1,"class","a b", 2,2,1,0,"world", 2,3,1,2,"hello ", 1,4,1,0,"input",0,0]"#,
        )
        .unwrap();
        document
    }

    #[test]
    fn a_value_that_crossed_with_the_users_edit_does_not_undo_it() {
        let mut document = Document::default();
        let id = NodeId(1);
        document
            .apply(&Mutation::InsertElement {
                id,
                parent: NodeId::DOCUMENT,
                before: None,
                tag: "input".into(),
                namespace: Namespace::Html,
                attributes: Vec::new(),
            })
            .unwrap();
        let set = |document: &mut Document, value: &str, revision| {
            let value = value.into();
            document
                .apply(&Mutation::SetValue {
                    id,
                    value,
                    revision,
                })
                .unwrap();
            document.element(id).unwrap().value.clone().unwrap()
        };
        assert_eq!(document.edit_value(id, "a", None).unwrap(), 1);
        assert_eq!(document.edit_value(id, "ab", None).unwrap(), 2);
        assert_eq!(&*set(&mut document, "A", 1), "ab");
        assert_eq!(&*set(&mut document, "", 2), "");
    }

    #[test]
    fn a_batch_cannot_corrupt_the_tree() {
        let mut document = sample();
        apply(&mut document, r#"[1,5,1,0,"div",0,0]"#).unwrap();
        for (batch, error) in [
            (r#"[2,3,1,0,"again"]"#, DomError::DuplicateNode(NodeId(3))),
            (r#"[2,9,8,0,"lost"]"#, DomError::UnknownNode(NodeId(8))),
            (r#"[2,9,2,0,"in text"]"#, DomError::WrongKind(NodeId(2))),
            ("[3,1,5,0]", DomError::Cycle(NodeId(1))),
            (
                r#"[7,1,"text on an element"]"#,
                DomError::WrongKind(NodeId(1)),
            ),
            ("[4,77]", DomError::UnknownNode(NodeId(77))),
            ("[99]", DomError::Malformed(1)),
            ("[4]", DomError::Malformed(2)),
            ("[4,1.5]", DomError::Malformed(2)),
            ("[4,-1]", DomError::Malformed(2)),
        ] {
            assert_eq!(apply(&mut document, batch), Err(error), "{batch}");
        }
        assert_eq!(document.len(), 5);
    }

    #[test]
    fn depth_is_limited() {
        let mut document = Document::default();
        let mut result = Ok(());
        for id in 1..=MAX_DEPTH + 2 {
            result = document.apply(&Mutation::InsertElement {
                id: NodeId(id),
                parent: NodeId(id - 1),
                before: None,
                tag: "div".into(),
                namespace: Namespace::Html,
                attributes: Vec::new(),
            });
        }
        assert_eq!(result, Err(DomError::TooDeep));
    }
}
