use std::{ops::Range, rc::Rc, sync::LazyLock};

use css::Color;
use formula::Display;
use mermaid::Canceller;
use parley::{
    Alignment, AlignmentOptions, FontContext, FontStyle, FontWeight, InlineBox, Layout,
    LayoutContext, LineHeight, OverflowWrap, StyleProperty, VerticalAlign,
};
use regex::Regex;
use theme::TextLook;

use super::{
    look::{BODY_HEIGHT, Look, PIXEL},
    picture::{Drawing, Gallery},
};
use crate::{
    diagram::{Artist, DrawnDiagram},
    page::{Diagram, Inline, Picture, Style, Target},
};

const CODE_SCALE: f32 = 0.88;
const TAG_SCALE: f32 = 0.85;
const SMALL_SCALE: f32 = 0.83;
/// Stands for a picture among the characters. The layout asks for this one.
const OBJECT: char = '\u{fffc}';
const TAB: &str = "    ";
/// Emoji with colors, each with the skin tone, joiner or flag that follows it.
static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    let first = r"\p{Emoji_Presentation}|\p{Emoji}\x{FE0F}";
    let rest =
        r"[\p{Emoji_Modifier}\p{Extended_Pictographic}\x{FE0F}\x{200D}\x{20E3}\x{E0020}-\x{E007F}]";
    Regex::new(&format!("(?:(?:{first}){rest}*)+")).expect("the pattern is valid")
});

/// A place that a link in the page can lead to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Anchor {
    Heading(String),
    /// A footnote, and where the text first refers to it.
    Note(usize),
    Reference(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Goto {
    Address(String),
    Anchor(Anchor),
}

/// How a run of text is drawn, apart from its font.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ink {
    pub color: Color,
    pub mark: Option<Rc<Mark>>,
    /// The place in [`Setter::links`].
    pub link: Option<usize>,
}

impl Default for Ink {
    fn default() -> Self {
        Self {
            color: Color::BLACK,
            mark: None,
            link: None,
        }
    }
}

/// What is behind some words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    /// Tells two marks apart that touch.
    id: usize,
    pub fill: Option<Color>,
    pub border: Option<Color>,
    pub radius: f32,
    /// How far it goes past the words.
    pub overhang: f32,
}

/// Words and pictures, broken into lines.
pub(crate) struct Text {
    pub source: String,
    pub layout: Layout<Ink>,
    pub pictures: Vec<Placed>,
    pub anchors: Vec<(usize, Anchor)>,
}

pub(crate) struct Placed {
    /// Where it is in the text.
    pub index: usize,
    pub drawing: Rc<Drawing>,
    pub alt: String,
    pub link: Option<usize>,
    /// Links from parts of it, given by left, top, right and bottom in parts of its size.
    pub areas: Vec<(usize, [f32; 4])>,
}

/// How a text starts out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Base {
    pub size: f32,
    pub weight: f32,
    pub color: Color,
    pub line_height: f32,
    pub is_code: bool,
    pub alignment: Alignment,
}

/// Sets text with the fonts of the system.
pub(crate) struct Setter {
    fonts: FontContext,
    layouts: LayoutContext<Ink>,
    gallery: Gallery,
    artist: Artist,
    marks: usize,
    pub look: Look,
    /// The destinations of all links in the page.
    pub links: Vec<Goto>,
}

/// A text that is still being written.
pub(crate) struct Draft {
    source: String,
    spans: Vec<(Range<usize>, Span)>,
    pictures: Vec<DraftPicture>,
    anchors: Vec<(usize, Anchor)>,
    base: Base,
    ends_with_space: bool,
}

struct DraftPicture {
    index: usize,
    drawing: Rc<Drawing>,
    alt: String,
    asked: Option<(u32, Option<u32>)>,
    link: Option<usize>,
    areas: Vec<(usize, [f32; 4])>,
}

#[derive(Clone)]
struct Span {
    size: f32,
    weight: f32,
    is_italic: bool,
    is_code: bool,
    is_struck: bool,
    is_underlined: bool,
    shift: VerticalAlign,
    ink: Ink,
}

impl Setter {
    pub fn new(canceller: &Canceller) -> Self {
        Self {
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
            gallery: Gallery::new(),
            artist: Artist::new(canceller.clone()),
            marks: 0,
            look: Look::new(),
            links: Vec::new(),
        }
    }

    pub fn draft(&mut self, content: &[Inline], base: Base) -> Draft {
        let mut draft = Draft::new(base);
        self.write(content, &Span::of(&base), &mut draft);
        draft
    }

    /// Adds a link after the text.
    pub fn write_link(&mut self, words: &str, goto: Goto, draft: &mut Draft) {
        let mut span = Span::of(&draft.base);
        span.ink.link = Some(self.link(goto));
        span.ink.color = self.look.theme.tokens.semantic.link.default;
        draft.push(words, &span);
    }

    fn link(&mut self, goto: Goto) -> usize {
        self.links.push(goto);
        self.links.len() - 1
    }

    fn mark(&mut self, fill: Option<Color>, border: Option<Color>, size: f32) -> Rc<Mark> {
        self.marks += 1;
        Rc::new(Mark {
            id: self.marks,
            fill,
            border,
            radius: 4. * PIXEL,
            overhang: 0.15 * size,
        })
    }

    fn write(&mut self, content: &[Inline], span: &Span, draft: &mut Draft) {
        for inline in content {
            match inline {
                Inline::Text(text) => draft.push_collapsed(text, span),
                Inline::Break => {
                    draft.push("\n", span);
                    draft.ends_with_space = true;
                }
                Inline::Code(code) => {
                    let tokens = &self.look.theme.tokens;
                    let (ground, color) =
                        (tokens.semantic.bg.code, tokens.markdown.inline_code_color);
                    let mut span = span.clone();
                    span.is_code = true;
                    span.size *= CODE_SCALE;
                    span.ink.color = color;
                    span.ink.mark = Some(self.mark(Some(ground), None, span.size));
                    draft.push_collapsed(code, &span);
                }
                Inline::Math(source) => {
                    if !self.write_formula(source, Display::Inline, span, draft) {
                        let mut span = span.clone();
                        span.is_code = true;
                        span.size *= CODE_SCALE;
                        draft.push_collapsed(source, &span);
                    }
                }
                Inline::Styled(style, content) => {
                    let span = self.styled(*style, span);
                    self.write(content, &span, draft);
                }
                Inline::Looked(look, content) => {
                    let span = self.looked(look, span);
                    self.write(content, &span, draft);
                }
                Inline::Link(target, content) => {
                    let goto = match target {
                        Target::Address(address) => Goto::Address(address.clone()),
                        Target::Heading(id) => Goto::Anchor(Anchor::Heading(id.clone())),
                    };
                    let mut span = span.clone();
                    span.ink.link = Some(self.link(goto));
                    span.ink.color = self.look.theme.tokens.semantic.link.default;
                    span.is_underlined = true;
                    self.write(content, &span, draft);
                }
                Inline::Picture(picture) => self.write_picture(picture, span, draft),
                Inline::Embed(name) => self.write_embed(name, span, draft),
                Inline::Footnote { index, is_first } => {
                    let mut span = self.styled(Style::Superscript, span);
                    span.ink.link = Some(self.link(Goto::Anchor(Anchor::Note(*index))));
                    span.ink.color = self.look.theme.tokens.semantic.link.default;
                    if *is_first {
                        let place = (draft.source.len(), Anchor::Reference(*index));
                        draft.anchors.push(place);
                    }
                    draft.push(&(index + 1).to_string(), &span);
                }
            }
        }
    }

    fn write_picture(&mut self, picture: &Picture, span: &Span, draft: &mut Draft) {
        let Some(drawing) = self.gallery.read(picture) else {
            let name = match picture.alt.trim() {
                "" => picture.format.media_type(),
                alt => alt,
            };
            return self.write_embed(name, span, draft);
        };
        draft.push_drawing(drawing, picture.alt.clone(), picture.size, span);
    }

    pub fn is_cancelled(&self) -> bool {
        self.artist.is_cancelled()
    }

    /// Nothing for a diagram that cannot be drawn.
    pub fn diagram(&mut self, diagram: &Diagram, base: Base) -> Option<Draft> {
        let DrawnDiagram { picture, links } = self.artist.draw(diagram)?;
        let drawing = self.gallery.read(&picture)?;
        let mut draft = Draft::new(base);
        draft.push_drawing(drawing, picture.alt, picture.size, &Span::of(&base));
        if let Some(picture) = draft.pictures.last_mut() {
            let links = links.into_iter();
            let areas = links.map(|link| (self.link(Goto::Address(link.address)), link.area));
            picture.areas = areas.collect();
        }
        Some(draft)
    }

    /// Nothing for a formula that cannot be drawn.
    pub fn formula(&mut self, source: &str, base: Base) -> Option<Draft> {
        let mut draft = Draft::new(base);
        self.write_formula(source, Display::Block, &Span::of(&base), &mut draft)
            .then_some(draft)
    }

    fn write_formula(
        &mut self,
        source: &str,
        display: Display,
        span: &Span,
        draft: &mut Draft,
    ) -> bool {
        let size = span.size / PIXEL;
        let Some(drawing) = self.gallery.draw(source, display, size, span.ink.color) else {
            return false;
        };
        draft.push_drawing(drawing, source.trim().to_owned(), None, span);
        true
    }

    fn write_embed(&mut self, name: &str, span: &Span, draft: &mut Draft) {
        let semantic = &self.look.theme.tokens.semantic;
        let (color, border) = (semantic.text.secondary, semantic.border.default);
        let mut span = span.clone();
        span.ink.color = color;
        span.ink.mark = Some(self.mark(None, Some(border), span.size));
        draft.push_collapsed(name, &span);
    }

    fn looked(&mut self, look: &TextLook, span: &Span) -> Span {
        let mut span = span.clone();
        span.ink.color = look.color.unwrap_or(span.ink.color);
        span.weight = look.weight.unwrap_or(span.weight);
        span.is_italic = look.is_italic.unwrap_or(span.is_italic);
        match look.line {
            Some(line) if line.is_through => span.is_struck = true,
            Some(_) => span.is_underlined = true,
            None => {}
        }
        if let Some(ground) = look.background_color {
            let mark = self.mark(Some(ground), None, 0.);
            span.ink.mark = Some(Rc::new(Mark {
                radius: look.corner_radius * PIXEL,
                ..Mark::clone(&mark)
            }));
        }
        span
    }

    fn styled(&mut self, style: Style, span: &Span) -> Span {
        let tokens = &self.look.theme.tokens;
        let mut span = span.clone();
        match style {
            Style::Emphasis => span.is_italic = true,
            Style::Strong => span.weight = 700.,
            Style::Strikethrough => span.is_struck = true,
            Style::Underline => span.is_underlined = true,
            Style::Small => span.size *= SMALL_SCALE,
            Style::Subscript | Style::Superscript => {
                span.size *= SMALL_SCALE;
                span.shift = match style {
                    Style::Subscript => VerticalAlign::SUB,
                    _ => VerticalAlign::SUPER,
                };
            }
            Style::NoteLink => span.ink.color = tokens.semantic.link.default,
            Style::Highlight => {
                let color = tokens.markdown.highlight_color;
                span.ink.mark = Some(self.mark(Some(color), None, 0.));
            }
            Style::Tag => {
                let (ground, color) = (tokens.tag.bg, tokens.tag.text);
                span.size *= TAG_SCALE;
                span.ink.color = color;
                let mark = self.mark(Some(ground), None, 2. * span.size);
                span.ink.mark = Some(Rc::new(Mark {
                    radius: span.size,
                    ..Mark::clone(&mark)
                }));
            }
            Style::Key => {
                let border = tokens.semantic.border.default;
                span.is_code = true;
                span.size *= CODE_SCALE;
                span.ink.mark = Some(self.mark(None, Some(border), span.size));
            }
        }
        span
    }

    /// Breaks a text into lines of at most `width`. Pictures get smaller when they do not fit.
    pub fn set(&mut self, draft: &Draft, width: f32) -> Text {
        let base = &draft.base;
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, &draft.source, 1., false);
        for property in [
            StyleProperty::LineHeight(LineHeight::FontSizeRelative(base.line_height)),
            StyleProperty::OverflowWrap(OverflowWrap::BreakWord),
            StyleProperty::FontSize(base.size),
            StyleProperty::FontFamily(self.look.text_fonts.as_str().into()),
        ] {
            builder.push_default(property);
        }
        for (range, span) in &draft.spans {
            let fonts = match span.is_code {
                true => &self.look.code_fonts,
                false => &self.look.text_fonts,
            };
            let style = match span.is_italic {
                true => FontStyle::Italic,
                false => FontStyle::Normal,
            };
            // Otherwise some fonts for code show "->" as an arrow.
            let features = match span.is_code {
                true => "\"liga\" 0, \"clig\" 0, \"calt\" 0",
                false => "",
            };
            for property in [
                StyleProperty::FontFeatures(features.into()),
                StyleProperty::Brush(span.ink.clone()),
                StyleProperty::FontFamily(fonts.as_str().into()),
                StyleProperty::FontSize(span.size),
                StyleProperty::FontWeight(FontWeight::new(span.weight)),
                StyleProperty::FontStyle(style),
                StyleProperty::Strikethrough(span.is_struck),
                StyleProperty::Underline(span.is_underlined),
                StyleProperty::VerticalAlign(span.shift),
            ] {
                builder.push(property, range.clone());
            }
        }
        for emoji in EMOJI.find_iter(&draft.source) {
            let fonts = self.look.emoji_fonts.as_str();
            builder.push(StyleProperty::FontFamily(fonts.into()), emoji.range());
        }
        let mut pictures = Vec::new();
        for picture in &draft.pictures {
            let (picture_width, height) = fit(picture.drawing.size, picture.asked, width);
            builder.push_inline_box(InlineBox {
                id: pictures.len() as u64,
                index: picture.index,
                width: picture_width,
                height,
                baseline: Some(picture.drawing.ascent * height),
                vertical_align: VerticalAlign::BASELINE,
            });
            pictures.push(Placed {
                index: picture.index,
                drawing: picture.drawing.clone(),
                alt: picture.alt.clone(),
                link: picture.link,
                areas: picture.areas.clone(),
            });
        }
        let mut layout = builder.build(&draft.source);
        layout.set_alignment(base.alignment, AlignmentOptions::default());
        layout.break_all_lines(Some(width));
        Text {
            source: draft.source.clone(),
            layout,
            pictures,
            anchors: draft.anchors.clone(),
        }
    }
}

/// The size of a picture in points. It keeps its shape, unless the note asks for another one.
fn fit(own: (f32, f32), asked: Option<(u32, Option<u32>)>, width: f32) -> (f32, f32) {
    let shape = own.1 / own.0;
    let (own_width, own_height) = match asked {
        Some((width, Some(height))) => (width as f32, height as f32),
        Some((width, None)) => (width as f32, width as f32 * shape),
        None => own,
    };
    let size = (own_width.max(1.) * PIXEL, own_height.max(1.) * PIXEL);
    // The line around the picture needs some room too.
    let scale = (width / size.0).min(0.9 * BODY_HEIGHT / size.1).min(1.);
    (size.0 * scale, size.1 * scale)
}

impl Draft {
    pub fn new(base: Base) -> Self {
        Self {
            source: String::new(),
            spans: Vec::new(),
            pictures: Vec::new(),
            anchors: Vec::new(),
            base,
            ends_with_space: true,
        }
    }

    /// Text whose spaces and line breaks all count.
    pub fn verbatim(text: &str, base: Base) -> Self {
        let mut draft = Self::new(base);
        draft.push(&text.replace('\t', TAB), &Span::of(&base));
        draft
    }

    pub fn is_empty(&self) -> bool {
        self.source.is_empty()
    }

    fn push(&mut self, text: &str, span: &Span) {
        let start = self.source.len();
        let shown = text.chars().filter(|c| *c == '\n' || !c.is_control());
        self.source.extend(shown);
        self.spans.push((start..self.source.len(), span.clone()));
        self.ends_with_space = false;
    }

    fn push_drawing(
        &mut self,
        drawing: Drawing,
        alt: String,
        asked: Option<(u32, Option<u32>)>,
        span: &Span,
    ) {
        self.pictures.push(DraftPicture {
            index: self.source.len(),
            drawing: Rc::new(drawing),
            alt,
            asked,
            link: span.ink.link,
            areas: Vec::new(),
        });
        self.push(OBJECT.encode_utf8(&mut [0; 4]), span);
    }

    /// Any number of spaces and line breaks count as one space, as in HTML.
    fn push_collapsed(&mut self, text: &str, span: &Span) {
        let mut collapsed = String::with_capacity(text.len());
        let mut ends_with_space = self.ends_with_space;
        for c in text.chars() {
            let is_space = matches!(c, ' ' | '\t' | '\n' | '\r');
            if !is_space {
                collapsed.push(c);
            } else if !ends_with_space {
                collapsed.push(' ');
            }
            ends_with_space = is_space;
        }
        if !collapsed.is_empty() {
            self.push(&collapsed, span);
            self.ends_with_space = ends_with_space;
        }
    }
}

impl Span {
    fn of(base: &Base) -> Self {
        Self {
            size: base.size,
            weight: base.weight,
            is_italic: false,
            is_code: base.is_code,
            is_struck: false,
            is_underlined: false,
            shift: VerticalAlign::BASELINE,
            ink: Ink {
                color: base.color,
                ..Ink::default()
            },
        }
    }
}
