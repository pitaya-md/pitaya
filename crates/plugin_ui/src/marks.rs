//! How the classes that a plugin gives to texts of a note look, from its `styles.css`.

use std::{collections::HashMap, sync::Arc};

use css::{
    Color, ColorScheme, ComputedStyle, Element, ElementState, Environment, Keyword, Longhand,
    Resolver, Stylesheet, Stylist, Value,
};
use editor::MarkStyle;
use gpui::{FontStyle, FontWeight, SharedString, StrikethroughStyle, UnderlineStyle, px};
use theme::{TextLine, TextLook, Theme};
use ui::hsla;

const PLUGIN_SHEET: usize = 1;

/// The most that the corners of a background are rounded, in pixels.
const ROUNDEST: f32 = 100.;

/// Classes of the `styles.css` of one plugin.
#[derive(Clone, Debug)]
pub(crate) struct Classes {
    pub names: SharedString,
    pub styles: Arc<Stylesheet>,
}

impl PartialEq for Classes {
    fn eq(&self, other: &Self) -> bool {
        self.names == other.names && Arc::ptr_eq(&self.styles, &other.styles)
    }
}

/// Reads the `styles.css` of a plugin, and logs what it has that never shows.
pub(crate) fn read_styles(plugin: &str, source: &str) -> Arc<Stylesheet> {
    let styles = Stylesheet::parse(plugin, source);
    for diagnostic in styles.diagnostics() {
        log::debug!("the styles of a plugin: {diagnostic}");
    }
    Arc::new(styles)
}

/// The looks of classes in one theme.
pub(crate) struct Looks {
    variables: Arc<Stylesheet>,
    environment: Environment,
    /// By the address of the sheet, which the value keeps from being used again.
    sheets: HashMap<usize, Sheet>,
}

/// The `styles.css` of one plugin, ready to be asked about classes.
struct Sheet {
    _styles: Arc<Stylesheet>,
    stylist: Stylist,
    known: HashMap<SharedString, TextLook>,
}

impl Looks {
    pub(crate) fn new(theme: &Theme) -> Self {
        let variables = theme.css_variables().into_iter();
        let variables: String = variables
            .map(|(name, value)| format!("{name}: {value};\n"))
            .collect();
        let variables = format!("@layer application {{ :root {{\n{variables}}} }}");
        Self {
            variables: Arc::new(Stylesheet::parse("theme", &variables)),
            environment: Environment {
                viewport_width: 1280.,
                viewport_height: 800.,
                color_scheme: match theme.is_dark {
                    true => ColorScheme::Dark,
                    false => ColorScheme::Light,
                },
                font_size: 16.,
            },
            sheets: HashMap::new(),
        }
    }

    pub(crate) fn get(&mut self, classes: &Classes) -> &TextLook {
        let styles = &classes.styles;
        let sheet = self.sheets.entry(Arc::as_ptr(styles) as usize);
        let sheet = sheet.or_insert_with(|| Sheet {
            _styles: styles.clone(),
            stylist: Stylist::new(vec![self.variables.clone(), styles.clone()]),
            known: HashMap::new(),
        });
        let (stylist, environment) = (&sheet.stylist, self.environment);
        let look = sheet.known.entry(classes.names.clone());
        look.or_insert_with(|| resolve(classes, stylist, environment))
    }
}

fn resolve(classes: &Classes, stylist: &Stylist, environment: Environment) -> TextLook {
    let mut resolver = Resolver::new(stylist, environment);
    let names: Vec<_> = classes.names.split_whitespace().collect();
    let mut style = None;
    for level in Level::ALL {
        let node = Node {
            level,
            names: &names,
        };
        style = Some(resolver.resolve(&node, style.as_ref()));
    }
    for diagnostic in resolver.diagnostics() {
        log::warn!("the styles of a plugin: {diagnostic}");
    }
    style.map_or_else(TextLook::default, |style| look(&style, classes))
}

fn look(style: &ComputedStyle, classes: &Classes) -> TextLook {
    let mut look = TextLook::default();
    let (mut line, mut line_color, mut is_wavy) = (None, None, false);
    let color = |value: &Value| match value {
        Value::Color(color) => Some(*color),
        Value::CurrentColor => Some(style.color()),
        _ => None,
    };
    for (longhand, value) in style.declared_by(PLUGIN_SHEET) {
        match (longhand, value) {
            (Longhand::Color, value) => look.color = color(value),
            (Longhand::BackgroundColor, value) => {
                look.background_color = color(value).filter(|color| *color != Color::TRANSPARENT);
            }
            (Longhand::FontWeight, Value::FontWeight(weight)) => look.weight = Some(weight.value()),
            (Longhand::FontStyle, Value::Keyword(style)) => {
                look.is_italic = Some(*style != Keyword::Normal);
            }
            (Longhand::TextDecorationLine, Value::Keyword(Keyword::Underline)) => {
                line = Some(false);
            }
            (Longhand::TextDecorationLine, Value::Keyword(Keyword::LineThrough)) => {
                line = Some(true);
            }
            (Longhand::TextDecorationLine, Value::Keyword(Keyword::None)) => {}
            (Longhand::TextDecorationColor, Value::Color(color)) => line_color = Some(*color),
            (Longhand::TextDecorationColor, Value::CurrentColor) => {}
            (Longhand::TextDecorationStyle, value) => {
                is_wavy = *value == Value::Keyword(Keyword::Wavy);
            }
            (Longhand::BorderTopLeftRadius, Value::Length(radius)) => {
                look.corner_radius = radius.px.clamp(0., ROUNDEST);
            }
            (
                Longhand::BorderTopRightRadius
                | Longhand::BorderBottomRightRadius
                | Longhand::BorderBottomLeftRadius,
                _,
            )
            | (_, Value::Initial) => {}
            (longhand, value) => log::warn!(
                "a plugin gives a text the class \"{}\", whose {}: {value} does not show",
                classes.names,
                longhand.name()
            ),
        }
    }
    look.line = line.map(|is_through| TextLine {
        is_through,
        is_wavy,
        color: line_color,
    });
    look
}

pub(crate) fn mark_style(look: &TextLook) -> MarkStyle {
    let mut style = MarkStyle {
        corner_radius: px(look.corner_radius),
        ..MarkStyle::default()
    };
    let text = &mut style.text;
    text.color = look.color.map(hsla);
    text.background_color = look.background_color.map(hsla);
    text.font_weight = look.weight.map(FontWeight);
    text.font_style = look.is_italic.map(|is_italic| match is_italic {
        true => FontStyle::Italic,
        false => FontStyle::Normal,
    });
    match look.line {
        Some(line) if line.is_through => {
            text.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: line.color.map(hsla),
            });
        }
        Some(line) => {
            text.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: line.color.map(hsla),
                wavy: line.is_wavy,
            });
        }
        None => {}
    }
    style
}

/// The elements around a text with classes, as selectors see them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Root,
    Body,
    Note,
    Text,
}

impl Level {
    const ALL: [Self; 4] = [Self::Root, Self::Body, Self::Note, Self::Text];
}

#[derive(Clone, Copy)]
struct Node<'a> {
    level: Level,
    names: &'a [&'a str],
}

impl<'a> Node<'a> {
    fn at(self, level: Level) -> Self {
        Self { level, ..self }
    }

    fn classes(&self) -> &'a [&'a str] {
        match self.level {
            Level::Root | Level::Body => &[],
            Level::Note => &["markdown-surface"],
            Level::Text => self.names,
        }
    }
}

impl Element for Node<'_> {
    fn parent(&self) -> Option<Self> {
        let parent = match self.level {
            Level::Root => return None,
            Level::Body => Level::Root,
            Level::Note => Level::Body,
            Level::Text => Level::Note,
        };
        Some(self.at(parent))
    }

    fn previous_sibling(&self) -> Option<Self> {
        None
    }

    fn next_sibling(&self) -> Option<Self> {
        None
    }

    fn first_child(&self) -> Option<Self> {
        let child = match self.level {
            Level::Root => Level::Body,
            Level::Body => Level::Note,
            Level::Note => Level::Text,
            Level::Text => return None,
        };
        Some(self.at(child))
    }

    fn is(&self, other: &Self) -> bool {
        self.level == other.level
    }

    fn local_name(&self) -> &str {
        match self.level {
            Level::Root => "html",
            Level::Body => "body",
            Level::Note => "div",
            Level::Text => "span",
        }
    }

    fn id(&self) -> Option<&str> {
        None
    }

    fn each_class(&self, visit: &mut dyn FnMut(&str)) {
        self.classes().iter().for_each(|class| visit(class));
    }

    fn has_class(&self, class: &str) -> bool {
        self.classes().contains(&class)
    }

    fn each_attribute(&self, visit: &mut dyn FnMut(&str)) {
        if !self.classes().is_empty() {
            visit("class");
        }
    }

    fn attribute(&self, _: &str) -> Option<&str> {
        None
    }

    fn state(&self) -> ElementState {
        ElementState::default()
    }

    fn is_empty(&self) -> bool {
        false
    }
}
