//! What `getComputedStyle` answers for a plugin's DOM: the cascade of the `css` crate over the
//! plugin's document and the sheets of the application.

use std::sync::{Arc, LazyLock};

use css::{
    ColorScheme, ComputedStyle, Element as CssElement, ElementState, Environment, Longhand,
    Resolver, Stylesheet, Stylist, Value,
};
use rustc_hash::FxHashMap;

use crate::{
    dom::{Document, Element, NodeId, NodeKind},
    host::Viewport,
};

const ROOT_FONT_SIZE: f32 = 16.0;

static BROWSER: LazyLock<Arc<Stylesheet>> =
    LazyLock::new(|| Arc::new(Stylesheet::parse("browser", include_str!("browser.css"))));

/// The sheet below all others, for a renderer to draw with what `getComputedStyle` answers.
pub fn browser_sheet() -> Arc<Stylesheet> {
    BROWSER.clone()
}

/// The styles of one document, kept until the document or the application's sheets change.
#[derive(Default)]
pub(crate) struct Styles {
    /// `None` until a plugin asks for the first time, and again after the theme changed.
    application: Option<Vec<Arc<str>>>,
    texts: Vec<Arc<str>>,
    parsed: FxHashMap<Arc<str>, Arc<Stylesheet>>,
    stylist: Option<Stylist>,
    version: Option<u64>,
    resolved: FxHashMap<NodeId, ComputedStyle>,
}

impl Styles {
    pub(crate) fn has_application_sheets(&self) -> bool {
        self.application.is_some()
    }

    pub(crate) fn set_application_sheets(&mut self, sheets: Vec<Arc<str>>) {
        self.application = Some(sheets);
        self.version = None;
    }

    /// Forgets what the application drew with, because the theme or the window changed.
    pub(crate) fn forget_application(&mut self) {
        self.application = None;
        self.version = None;
    }

    /// The text of a computed value. `None` when the property is not one that is computed.
    pub(crate) fn property(
        &mut self,
        document: &Document,
        id: NodeId,
        name: &str,
        environment: Environment,
    ) -> Option<String> {
        self.refresh(document);
        let style = self.resolve(document, id, environment)?;
        if name.starts_with("--") {
            return style.variable(name).map(|value| value.trim().to_owned());
        }
        let longhand = Longhand::from_name(name)?;
        Some(text(style, longhand))
    }

    fn refresh(&mut self, document: &Document) {
        if self.version == Some(document.version()) {
            return;
        }
        self.version = Some(document.version());
        self.resolved.clear();
        let application = self.application.iter().flatten().cloned();
        let texts: Vec<_> = application.chain(document.style_sheets()).collect();
        if self.stylist.is_some() && texts == self.texts {
            return;
        }
        let mut parsed = FxHashMap::default();
        for text in &texts {
            let sheet = self.parsed.remove(text);
            let sheet = sheet.unwrap_or_else(|| Arc::new(Stylesheet::parse("plugin", text)));
            parsed.insert(text.clone(), sheet);
        }
        let sheets = std::iter::once(BROWSER.clone());
        let sheets = sheets.chain(texts.iter().map(|text| parsed[text].clone()));
        self.stylist = Some(Stylist::new(sheets.collect()));
        self.parsed = parsed;
        self.texts = texts;
    }

    fn resolve(
        &mut self,
        document: &Document,
        id: NodeId,
        environment: Environment,
    ) -> Option<&ComputedStyle> {
        let node = StyledNode::new(document, id)?;
        let mut pending: Vec<_> = std::iter::successors(Some(node), StyledNode::parent)
            .take_while(|node| !self.resolved.contains_key(&node.id))
            .collect();
        let inline: Vec<_> = pending
            .iter()
            .map(|node| {
                let style = node.element.attribute("style")?;
                Some(Stylesheet::parse_style_attribute("style", style))
            })
            .collect();
        let mut resolver = Resolver::new(self.stylist.as_ref()?, environment);
        while let Some(node) = pending.pop() {
            let parent = node
                .parent()
                .and_then(|parent| self.resolved.get(&parent.id));
            let style = resolver.resolve_styled(&node, inline[pending.len()].as_ref(), parent);
            self.resolved.insert(node.id, style);
        }
        self.resolved.get(&id)
    }
}

pub(crate) fn environment(viewport: Viewport, dark_mode: bool) -> Environment {
    Environment {
        viewport_width: viewport.width as f32,
        viewport_height: viewport.height as f32,
        color_scheme: if dark_mode {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        },
        font_size: ROOT_FONT_SIZE,
    }
}

pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    Longhand::all().iter().map(|longhand| longhand.name())
}

/// Writes a value as browsers do, which is what plugins parse.
fn text(style: &ComputedStyle, longhand: Longhand) -> String {
    if let Some(border_style) = line_style(longhand)
        && matches!(
            style.get(border_style).map(ToString::to_string).as_deref(),
            None | Some("none" | "hidden")
        )
    {
        return "0px".to_owned();
    }
    match style.get(longhand) {
        Some(Value::Color(color)) => rgb(*color),
        Some(Value::CurrentColor) => rgb(style.color()),
        Some(Value::LineHeight(css::LineHeight::Number(number))) => {
            format!("{}px", number * style.font_size())
        }
        Some(value) => value.to_string(),
        None => match longhand {
            Longhand::Color | Longhand::CaretColor => rgb(style.color()),
            Longhand::FontSize => format!("{}px", style.font_size()),
            longhand => longhand.initial_text().to_owned(),
        },
    }
}

fn rgb(color: css::Color) -> String {
    let [red, green, blue, _] = color.to_rgba8();
    if color.alpha >= 1.0 {
        format!("rgb({red}, {green}, {blue})")
    } else {
        color.to_string()
    }
}

/// A border without a style takes no room, whatever its width says.
fn line_style(longhand: Longhand) -> Option<Longhand> {
    Some(match longhand {
        Longhand::BorderTopWidth => Longhand::BorderTopStyle,
        Longhand::BorderRightWidth => Longhand::BorderRightStyle,
        Longhand::BorderBottomWidth => Longhand::BorderBottomStyle,
        Longhand::BorderLeftWidth => Longhand::BorderLeftStyle,
        Longhand::OutlineWidth => Longhand::OutlineStyle,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct StyledNode<'a> {
    document: &'a Document,
    id: NodeId,
    element: &'a Element,
}

impl<'a> StyledNode<'a> {
    fn new(document: &'a Document, id: NodeId) -> Option<Self> {
        let element = document.element(id)?;
        Some(Self {
            document,
            id,
            element,
        })
    }

    fn siblings(&self) -> impl DoubleEndedIterator<Item = Self> + 'a {
        let document = self.document;
        let parent = document.get(self.id).map(|node| node.parent);
        let siblings = parent.map_or(&[][..], |parent| document.children(parent));
        siblings
            .iter()
            .filter_map(move |&id| Self::new(document, id))
    }
}

impl CssElement for StyledNode<'_> {
    fn parent(&self) -> Option<Self> {
        Self::new(self.document, self.document.get(self.id)?.parent)
    }

    fn previous_sibling(&self) -> Option<Self> {
        self.siblings().take_while(|node| node.id != self.id).last()
    }

    fn next_sibling(&self) -> Option<Self> {
        self.siblings().skip_while(|node| node.id != self.id).nth(1)
    }

    fn first_child(&self) -> Option<Self> {
        let children = self.document.children(self.id).iter();
        children
            .copied()
            .find_map(|id| Self::new(self.document, id))
    }

    fn is(&self, other: &Self) -> bool {
        self.id == other.id
    }

    fn is_empty(&self) -> bool {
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
        let is_focused = self.document.focused() == Some(self.id);
        ElementState {
            focus: is_focused,
            focus_visible: is_focused,
            ..self.element.control_state()
        }
    }

    fn siblings_before(&self) -> usize {
        self.siblings()
            .take_while(|node| node.id != self.id)
            .count()
    }

    fn siblings_after(&self) -> usize {
        self.siblings()
            .skip_while(|node| node.id != self.id)
            .count()
            .saturating_sub(1)
    }
}

impl Document {
    /// The text of each sheet that applies to the document, in the order of the cascade.
    pub fn style_sheets(&self) -> Vec<Arc<str>> {
        let elements =
            self.descendants(NodeId::DOCUMENT)
                .filter_map(|(id, node)| match &node.kind {
                    NodeKind::Element(element) if &*element.tag == "style" => {
                        let text = self.sheets.get(&id).cloned();
                        let text = text.unwrap_or_else(|| self.text_content(id).into());
                        Some(match element.attribute("media") {
                            None | Some("" | "all") => text,
                            Some(media) => format!("@media {media} {{\n{text}\n}}").into(),
                        })
                    }
                    _ => None,
                });
        elements
            .chain(self.sheets.get(&NodeId::DOCUMENT).cloned())
            .collect()
    }
}
