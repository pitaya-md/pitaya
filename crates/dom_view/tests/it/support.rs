use std::{cell::RefCell, rc::Rc, sync::Arc};

use css::{ColorScheme, Environment};
use dom_view::{DomView, ImageState, PluginDocument, Resources, Sizing};
use gpui::{
    App, AppContext, Bounds, Entity, Keystroke, Modifiers, Pixels, Point, TestAppContext,
    VisualTestContext, Window, WindowHandle, px, size,
};
use plugin_host::{
    DomEvent,
    dom::{Element, Mutation, Namespace, NodeId},
};

/// The size of the window of every test.
pub const WIDTH: f32 = 600.0;
pub const HEIGHT: f32 = 400.0;

/// Characters are 0.6 of the font size wide in tests, and 12 px here.
pub const PLAIN: &str = "
    html { font-size: 20px; line-height: 20px }
    body { margin: 0 }
";

struct NoResources;

impl Resources for NoResources {
    fn image(&self, _: &str, _: &mut Window, _: &mut App) -> ImageState {
        ImageState::Missing
    }

    fn icon(&self, name: &str) -> Option<Arc<[u8]>> {
        let svg =
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="black"/>"#;
        (name == "lucide-star").then(|| svg.as_slice().into())
    }
}

pub fn node(id: u32) -> NodeId {
    serde_json::from_value(id.into()).unwrap()
}

/// Reads HTML with explicit end tags into the changes that make it.
pub struct Html {
    next: u32,
}

impl Html {
    pub fn parse(&mut self, html: &str, parent: NodeId, before: Option<NodeId>) -> Vec<Mutation> {
        let mut mutations = Vec::new();
        let mut open = vec![parent];
        let mut rest = html;
        while !rest.is_empty() {
            let parent = *open.last().unwrap();
            let before = before.filter(|_| open.len() == 1);
            if let Some(tag) = rest.strip_prefix("</") {
                rest = tag.split_once('>').unwrap().1;
                open.pop();
            } else if let Some(tag) = rest.strip_prefix('<') {
                let (tag, after) = tag.split_once('>').unwrap();
                rest = after;
                let (tag, is_closed) = match tag.strip_suffix('/') {
                    Some(tag) => (tag, true),
                    None => (tag, false),
                };
                let (name, attributes) = tag.split_once(' ').unwrap_or((tag, ""));
                let id = self.id();
                mutations.push(Mutation::InsertElement {
                    id,
                    parent,
                    before,
                    tag: name.into(),
                    namespace: if matches!(name, "svg" | "path" | "circle" | "rect") {
                        Namespace::Svg
                    } else {
                        Namespace::Html
                    },
                    attributes: attributes_of(attributes),
                });
                if !is_closed && !matches!(name, "br" | "input" | "img" | "hr" | "col") {
                    open.push(id);
                }
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                let (text, after) = rest.split_at(end);
                rest = after;
                mutations.push(Mutation::InsertText {
                    id: self.id(),
                    parent,
                    before,
                    text: text.into(),
                });
            }
        }
        mutations
    }

    fn id(&mut self) -> NodeId {
        self.next += 1;
        node(self.next)
    }
}

fn attributes_of(mut text: &str) -> Vec<(Arc<str>, Arc<str>)> {
    let mut attributes = Vec::new();
    while let Some((name, after)) = text.split_once('=') {
        let after = after.strip_prefix('"').unwrap();
        let (value, after) = after.split_once('"').unwrap();
        attributes.push((name.trim().into(), value.into()));
        text = after;
    }
    attributes.extend(
        text.split_ascii_whitespace()
            .map(|name| (name.into(), "".into())),
    );
    attributes
}

pub struct TestView {
    pub document: Entity<PluginDocument>,
    pub view: Entity<DomView>,
    pub window: WindowHandle<DomView>,
    pub events: Rc<RefCell<Vec<DomEvent>>>,
    html: Html,
}

impl TestView {
    /// Draws the content of a `<body>`, with the sheet as the plugin's.
    pub fn new(css: &str, body: &str, cx: &mut TestAppContext) -> Self {
        Self::with_sheets(&[PLAIN.into()], css, body, Sizing::Fill, cx)
    }

    fn with_sheets(
        sheets: &[Arc<str>],
        css: &str,
        body: &str,
        sizing: Sizing,
        cx: &mut TestAppContext,
    ) -> Self {
        start(cx);
        let events = Rc::new(RefCell::new(Vec::new()));
        let document = cx.new(|cx| {
            let events = events.clone();
            PluginDocument::new(move |event, _| events.borrow_mut().push(event), cx)
        });
        let mut html = Html { next: 0 };
        let markup = format!("<html><style>{css}</style><body>{body}</body></html>");
        let mutations = html.parse(&markup, NodeId::DOCUMENT, None);
        let root = document.update(cx, |document, cx| {
            let environment = Environment {
                viewport_width: WIDTH,
                viewport_height: HEIGHT,
                color_scheme: ColorScheme::Light,
                font_size: 16.0,
            };
            document.set_style_sheets(sheets, environment, cx);
            document.apply(&mutations, cx).unwrap();
            find(document, "body")
        });
        let window = cx.open_window(size(px(WIDTH), px(HEIGHT)), {
            let document = document.clone();
            move |window, cx| DomView::new(document, root, sizing, Rc::new(NoResources), window, cx)
        });
        let view = window.root(cx).unwrap();
        let test = Self {
            document,
            view,
            window,
            events,
            html,
        };
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.update(|window, _| window.activate_window());
        test.draw(cx);
        test
    }

    pub fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        let mut visual = VisualTestContext::from_window(self.window.into(), cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    pub fn apply(&self, mutations: &[Mutation], cx: &mut TestAppContext) {
        self.document
            .update(cx, |document, cx| document.apply(mutations, cx).unwrap());
        self.draw(cx);
    }

    /// Puts HTML into an element, before another one or at its end.
    pub fn insert(
        &mut self,
        html: &str,
        parent: &str,
        before: Option<&str>,
        cx: &mut TestAppContext,
    ) {
        let parent = self.find(parent, cx);
        let before = before.map(|before| self.find(before, cx));
        let mutations = self.html.parse(html, parent, before);
        self.apply(&mutations, cx);
    }

    pub fn remove(&self, name: &str, cx: &mut TestAppContext) {
        let id = self.find(name, cx);
        self.apply(&[Mutation::Remove { id }], cx);
    }

    pub fn set(&self, name: &str, attribute: &str, value: &str, cx: &mut TestAppContext) {
        let mutation = Mutation::SetAttribute {
            id: self.find(name, cx),
            name: attribute.into(),
            value: value.into(),
        };
        self.apply(&[mutation], cx);
    }

    pub fn set_text(&self, name: &str, text: &str, cx: &mut TestAppContext) {
        let id = self.document.read_with(cx, |document, _| {
            document.document().children(find(document, name))[0]
        });
        let text = text.into();
        self.apply(&[Mutation::SetText { id, text }], cx);
    }

    pub fn listen(&self, name: &str, events: &[&str], cx: &mut TestAppContext) {
        let id = self.find(name, cx);
        let listen = |event: &&str| Mutation::Listen {
            id,
            event: (*event).into(),
        };
        self.apply(&events.iter().map(listen).collect::<Vec<_>>(), cx);
    }

    pub fn find(&self, name: &str, cx: &TestAppContext) -> NodeId {
        self.document
            .read_with(cx, |document, _| find(document, name))
    }

    pub fn bounds(&self, name: &str, cx: &TestAppContext) -> Bounds<Pixels> {
        let node = self.find(name, cx);
        self.view
            .read_with(cx, |view, _| view.bounds_of(node))
            .unwrap_or_else(|| panic!("{name} is not drawn"))
    }

    /// The left, top, width and height of an element.
    pub fn place(&self, name: &str, cx: &TestAppContext) -> [f32; 4] {
        let bounds = self.bounds(name, cx);
        [
            bounds.origin.x,
            bounds.origin.y,
            bounds.size.width,
            bounds.size.height,
        ]
        .map(|length| (f32::from(length) * 100.0).round() / 100.0)
    }

    pub fn is_drawn(&self, name: &str, cx: &TestAppContext) -> bool {
        let node = self.find(name, cx);
        self.view
            .read_with(cx, |view, _| view.bounds_of(node).is_some())
    }

    pub fn unsupported(&self, cx: &TestAppContext) -> Vec<String> {
        self.document.read_with(cx, |document, _| {
            document
                .unsupported()
                .iter()
                .map(ToString::to_string)
                .collect()
        })
    }

    pub fn click(&self, name: &str, cx: &mut TestAppContext) {
        self.click_at(self.bounds(name, cx).center(), cx);
    }

    pub fn click_at(&self, position: Point<Pixels>, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.window.into(), cx);
        visual.simulate_mouse_move(position, None, Modifiers::none());
        visual.simulate_click(position, Modifiers::none());
        self.draw(cx);
    }

    pub fn typed(&self, text: &str, cx: &mut TestAppContext) {
        for character in text.chars() {
            let key = Keystroke {
                key: character.to_string(),
                key_char: Some(character.to_string()),
                modifiers: Modifiers::none(),
            };
            cx.dispatch_keystroke(self.window.into(), key);
        }
        self.draw(cx);
    }

    pub fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.window.into(), keys);
        self.draw(cx);
    }

    /// The names of the events since the last time, with the element that each is for.
    pub fn told(&self, cx: &TestAppContext) -> Vec<String> {
        let events = self.events.take();
        self.document.read_with(cx, |document, _| {
            let name = |event: &DomEvent| {
                let element = document.document().element(event.node);
                let element = element.map_or("?", |element| {
                    element.attribute("id").unwrap_or(&element.tag)
                });
                match &event.value {
                    Some(value) => format!("{} {element} {value}", event.kind),
                    None => format!("{} {element}", event.kind),
                }
            };
            events.iter().map(name).collect()
        })
    }
}

fn start(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if !cx.has_global::<Ready>() {
            cx.set_global(Ready);
            ui::init(cx);
            editor::bind_default_keys(cx);
        }
    });
}

struct Ready;

impl gpui::Global for Ready {}

/// Finds an element by its id, or by its tag if no element has that id.
fn find(document: &PluginDocument, name: &str) -> NodeId {
    let document = document.document();
    let first = |matches: &dyn Fn(&Element) -> bool| {
        let mut nodes = document.descendants(NodeId::DOCUMENT).map(|(id, _)| id);
        nodes.find(|id| document.element(*id).is_some_and(matches))
    };
    first(&|element| element.attribute("id") == Some(name))
        .or_else(|| first(&|element| &*element.tag == name))
        .unwrap_or_else(|| panic!("no element {name}"))
}
