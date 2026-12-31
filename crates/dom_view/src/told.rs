//! What a plugin shows, for people who do not see it: its text, headings, pictures, buttons and
//! links, in the order of the document. The controls of ours tell of themselves.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, StatefulInteractiveElement, Window,
    accesskit::{self, Action, ActionData, Node, Role},
    div,
};
use plugin_host::dom::{Document, Element, NodeId};
use rustc_hash::FxHashMap;
use serde_json::Map;

use crate::{
    area::Area,
    boxes::{BoxId, BoxTree, Content, Source},
    control::ControlKind,
    document::ScrollRequest,
    inline::InlineContent,
    view::DomView,
};

/// One thing that a reader goes to.
struct Part {
    role: Role,
    node: NodeId,
    /// The element whose box it is in, to scroll to it.
    place: NodeId,
    words: String,
    level: Option<usize>,
    is_disabled: bool,
    is_clicked: bool,
    area: Option<Area>,
}

enum Told {
    Part(Part),
    /// The place of a control of ours.
    Control(NodeId),
}

/// What an element is for a reader, with everything in it.
#[derive(Clone, Copy)]
struct Whole {
    node: NodeId,
    role: Role,
    level: Option<usize>,
    is_disabled: bool,
}

impl Whole {
    fn of(element: &Element, node: NodeId) -> Option<Self> {
        let hears_click = element.listeners.contains("click");
        let is_icon = || element.classes().any(|class| class == "clickable-icon");
        let role = match (&*element.tag, element.attribute("role")) {
            (_, Some("button")) | ("button" | "summary", _) => Role::Button,
            (_, Some("link")) => Role::Link,
            (_, Some("heading")) | ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", _) => Role::Heading,
            ("a", _) if hears_click || element.attribute("href").is_some() => Role::Link,
            _ if ControlKind::of(element) == Some(ControlKind::Button) => Role::Button,
            _ if hears_click && element.attribute("aria-label").is_some() => Role::Button,
            _ if is_icon() => Role::Button,
            _ => return None,
        };
        let level = (role == Role::Heading).then(|| {
            let level = element
                .attribute("aria-level")
                .or_else(|| element.tag.strip_prefix('h'));
            level.and_then(|level| level.parse().ok()).unwrap_or(2)
        });
        Some(Self {
            node,
            role,
            level,
            is_disabled: element.control_state().disabled
                || element.attribute("aria-disabled") == Some("true"),
        })
    }
}

/// What is around a node, up to the root of the view.
#[derive(Default)]
struct Around {
    heading: Option<Whole>,
    /// The innermost button or link.
    action: Option<Whole>,
    is_clicked: bool,
    is_hidden: bool,
}

struct Teller<'a> {
    view: &'a DomView,
    tree: &'a BoxTree,
    document: &'a Document,
    told: Vec<Told>,
    /// Where the elements are that are told as a whole.
    wholes: FxHashMap<NodeId, usize>,
    /// The text that goes on with what comes next.
    open: Option<usize>,
}

impl Teller<'_> {
    fn around(&self, node: NodeId) -> Around {
        let mut around = Around::default();
        let mut next = Some(node);
        while let Some(node) = next {
            if let Some(element) = self.document.element(node) {
                around.is_hidden |= element.attribute("aria-hidden") == Some("true");
                // What the whole view listens to says nothing about its parts.
                if node != self.view.root {
                    around.is_clicked |=
                        element.listeners.contains("click") || &*element.tag == "label";
                }
                match Whole::of(element, node) {
                    Some(whole) if whole.role == Role::Heading => {
                        around.heading = around.heading.or(Some(whole));
                    }
                    whole => around.action = around.action.or(whole),
                }
            }
            next = (node != self.view.root)
                .then(|| self.document.get(node).map(|node| node.parent))
                .flatten();
        }
        around
    }

    fn push(&mut self, part: Part) -> usize {
        self.told.push(Told::Part(part));
        self.told.len() - 1
    }

    fn add(&mut self, index: usize, words: &str, area: Option<Area>) {
        if let Told::Part(part) = &mut self.told[index] {
            part.words.push_str(words);
            part.area = match (part.area, area) {
                (Some(one), Some(other)) => Some(one.union(other)),
                (one, other) => one.or(other),
            };
        }
    }

    fn whole(&mut self, whole: Whole, place: NodeId) -> usize {
        if let Some(index) = self.wholes.get(&whole.node) {
            return *index;
        }
        let index = self.push(Part {
            role: whole.role,
            node: whole.node,
            place,
            words: String::new(),
            level: whole.level,
            is_disabled: whole.is_disabled,
            is_clicked: whole.role != Role::Heading && !whole.is_disabled,
            area: None,
        });
        self.wholes.insert(whole.node, index);
        index
    }

    /// Adds words to everything that they are a part of, and answers whether there is any.
    fn add_to_wholes(
        &mut self,
        around: &Around,
        place: NodeId,
        words: &str,
        area: Option<Area>,
    ) -> bool {
        let wholes = [around.heading, around.action];
        for whole in wholes.into_iter().flatten() {
            let index = self.whole(whole, place);
            self.add(index, words, area);
        }
        wholes.iter().any(Option::is_some)
    }

    fn layout_box(&mut self, id: BoxId) {
        self.open = None;
        let tree = self.tree;
        let layout_box = &tree[id];
        let node = layout_box.node();
        let area = || self.view.box_area(id);
        match &layout_box.content {
            Content::Inline(content) => {
                if matches!(layout_box.source, Source::Element(_)) && layout_box.style.is_visible {
                    self.own(node, " ", area());
                }
                self.text(id, content);
                self.open = None;
                return;
            }
            Content::Control(_) => self.told.push(Told::Control(node)),
            Content::Image | Content::Svg if layout_box.style.is_visible => {
                let around = self.around(node);
                let words = self.document.element(node).and_then(|element| {
                    let mut names = ["alt", "aria-label"].into_iter();
                    names.find_map(|name| element.attribute(name))
                });
                let words = words.unwrap_or_default();
                let area = area();
                if !around.is_hidden
                    && !self.add_to_wholes(&around, node, &format!(" {words} "), area)
                {
                    self.push(Part {
                        role: Role::Image,
                        node,
                        place: node,
                        words: words.to_owned(),
                        level: None,
                        is_disabled: false,
                        is_clicked: around.is_clicked,
                        area,
                    });
                }
            }
            _ if layout_box.style.is_visible && matches!(layout_box.source, Source::Element(_)) => {
                self.own(node, " ", area());
            }
            _ => {}
        }
        for child in &layout_box.children {
            self.layout_box(*child);
        }
    }

    /// Tells of an element with a box that is a whole by itself, also when it has no text.
    fn own(&mut self, node: NodeId, words: &str, area: Option<Area>) {
        let is_whole = self
            .document
            .element(node)
            .is_some_and(|element| Whole::of(element, node).is_some());
        if is_whole {
            let around = self.around(node);
            if !around.is_hidden {
                self.add_to_wholes(&around, node, words, area);
            }
        }
    }

    fn text(&mut self, id: BoxId, content: &InlineContent) {
        let place = self.tree[id].node();
        let origin = self.view.text_origin(id);
        let mut atoms = content.atoms.iter().peekable();
        let mut floating = content.floating.iter().peekable();
        let mut is_first = true;
        for piece in &content.pieces {
            while let Some((_, id)) = floating.next_if(|(offset, _)| *offset <= piece.range.start) {
                self.layout_box(*id);
            }
            let text = &content.text[piece.range.clone()];
            if let Some(atom) = atoms.next_if(|atom| atom.offset == piece.range.start) {
                self.layout_box(atom.id);
                self.open = None;
                continue;
            }
            if !piece.style.is_visible {
                continue;
            }
            let around = self.around(piece.node);
            if around.is_hidden {
                continue;
            }
            let area = |range: &Range<usize>| {
                let (x, y) = origin?;
                Some(content.area(range)?.offset(x, y))
            };
            // What is in another box is another word.
            let space = if std::mem::take(&mut is_first) {
                " "
            } else {
                ""
            };
            let words = format!("{space}{text}");
            if self.add_to_wholes(&around, place, &words, area(&piece.range)) {
                self.open = None;
                continue;
            }
            let mut start = piece.range.start;
            for line in text.split_inclusive('\n') {
                let range = start..start + line.len();
                start = range.end;
                let index = match self.open {
                    Some(index) => index,
                    None => self.push(Part {
                        role: Role::Label,
                        node: piece.node,
                        place,
                        words: String::new(),
                        level: None,
                        is_disabled: false,
                        is_clicked: around.is_clicked,
                        area: None,
                    }),
                };
                self.add(index, line, area(&range));
                self.open = (!line.ends_with('\n')).then_some(index);
            }
        }
        for (_, id) in floating {
            self.layout_box(*id);
        }
    }

    fn finish(mut self) -> Vec<Told> {
        let window = self.view.area;
        let is_page = self.tree.is_page(self.view.root);
        let document = self.document;
        self.told.retain_mut(|told| {
            let Told::Part(part) = told else {
                return true;
            };
            let name = document
                .element(part.node)
                .filter(|_| part.role != Role::Label)
                .and_then(|element| {
                    let title = element
                        .attribute("title")
                        .filter(|_| part.words.trim().is_empty());
                    element.attribute("aria-label").or(title)
                });
            let words = name.unwrap_or(&part.words).split_whitespace();
            part.words = words.collect::<Vec<_>>().join(" ");
            // The app's own parts push what flows on a page out of the window.
            let is_there = !is_page || part.area.is_some_and(|area| area.touches(&window));
            let is_action = matches!(part.role, Role::Button | Role::Link);
            is_there && (!part.words.is_empty() || is_action)
        });
        self.told
    }
}

/// Everything between two controls of ours. The element around it says nothing.
fn passage(index: usize, parts: Vec<(accesskit::NodeId, Node)>) -> AnyElement {
    div()
        .id(("dom-told", index))
        .role(Role::Group)
        .a11y_synthetic_children(move |builder| {
            builder.parent_node().set_role(Role::GenericContainer);
            for (id, node) in &parts {
                builder.push_child(*id, node.clone());
            }
        })
        .into_any_element()
}

impl DomView {
    /// What is told before each of these controls, and at last what is after them.
    pub(crate) fn passages(
        &self,
        controls: &[NodeId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Option<AnyElement>> {
        let Some(root) = self.tree.root().filter(|_| window.is_a11y_active()) else {
            return Vec::new();
        };
        let mut teller = Teller {
            view: self,
            tree: &self.tree,
            document: self.document.read(cx).document(),
            told: Vec::new(),
            wholes: FxHashMap::default(),
            open: None,
        };
        teller.layout_box(root);
        let mut told = teller.finish();
        let mut counts = FxHashMap::<NodeId, u32>::default();
        let mut passage_of = |told: Vec<Told>, index| {
            let parts: Vec<_> = told
                .into_iter()
                .filter_map(|told| match told {
                    Told::Part(part) => Some(part),
                    Told::Control(_) => None,
                })
                .map(|part| {
                    let count = counts.entry(part.node).or_default();
                    *count += 1;
                    let mut id = DefaultHasher::new();
                    (cx.entity_id(), part.node, *count).hash(&mut id);
                    let id = accesskit::NodeId(id.finish());
                    (id, self.node(id, part, window, cx))
                })
                .collect();
            (!parts.is_empty()).then(|| passage(index, parts))
        };
        let mut passages = Vec::with_capacity(controls.len() + 1);
        for (index, control) in controls.iter().enumerate() {
            let is_it = |told: &Told| matches!(told, Told::Control(node) if node == control);
            // One that is painted out of the order of the document comes after what it is on.
            let end = told.iter().position(is_it).map_or(0, |at| at + 1);
            passages.push(passage_of(told.drain(..end).collect(), index));
        }
        passages.push(passage_of(told, controls.len()));
        passages
    }

    fn node(
        &self,
        id: accesskit::NodeId,
        part: Part,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Node {
        let mut node = Node::new(part.role);
        if part.role == Role::Label {
            // macOS says the value, and the other systems take the name of a label from it.
            node.set_value(part.words);
        } else {
            node.set_label(part.words);
        }
        if let Some(level) = part.level {
            node.set_level(level);
        }
        if part.is_disabled {
            node.set_disabled();
        }
        if let Some(area) = part.area {
            let scale = window.scale_factor();
            let [x0, y0, x1, y1] = [area.left, area.top, area.right, area.bottom]
                .map(|length| f64::from(length * scale));
            node.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
        }
        let mut listen = |action, act: fn(&mut Self, NodeId, &mut Context<Self>), target| {
            node.add_action(action);
            let view = cx.weak_entity();
            let listener = move |_: Option<&ActionData>, _: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| act(view, target, cx)).ok();
            };
            window.on_a11y_action(id, action, listener);
        };
        if part.is_clicked {
            listen(Action::Click, Self::press, part.node);
        }
        listen(Action::ScrollIntoView, Self::show, part.place);
        node
    }

    fn press(&mut self, node: NodeId, cx: &mut Context<Self>) {
        self.click(node, Map::new(), 1, cx);
    }

    fn show(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let block = "nearest".into();
        self.pending_scrolls
            .push((node, ScrollRequest::IntoView { block }));
        cx.notify();
    }
}
