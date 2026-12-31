//! What layout and paint need of a computed style, in the types that they work with.

use std::sync::Arc;

use css::{
    ComputedStyle, Gradient, GridLine, Keyword, Length, LineHeight, Longhand, Repetition, Shadows,
    Track, TrackBreadth, TrackEntry, TrackList, Transform, Value,
};
use gpui::{CursorStyle, Font, FontFeatures, Hsla};
use taffy::{
    AlignContent, AlignItems, BoxSizing, Dimension, FlexDirection, FlexWrap, GridAutoFlow,
    GridPlacement, GridTemplateArea, GridTemplateAreas, GridTemplateComponent,
    GridTemplateRepetition, LengthPercentage, LengthPercentageAuto, MaxTrackSizingFunction,
    MinTrackSizingFunction, Overflow, Point, Position, Rect, RepetitionCount, ResolveOrZero, Size,
    Style, TrackSizingFunction, prelude::TaffyGridLine, style::CalcHandle,
};
use ui::InstalledFonts;

pub(crate) type LayoutStyle = Style<Arc<str>>;

/// How a box takes part in layout. Table parts outside of a table behave as blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Display {
    None,
    Contents,
    Inline,
    InlineBlock,
    Block,
    ListItem,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Table,
    InlineTable,
    RowGroup,
    HeaderGroup,
    FooterGroup,
    Row,
    Cell,
    Caption,
    Column,
    ColumnGroup,
}

impl Display {
    fn of(value: Option<&Value>) -> Self {
        let Some(Value::Keyword(keyword)) = value else {
            return Self::Inline;
        };
        match keyword {
            Keyword::None => Self::None,
            Keyword::Contents => Self::Contents,
            Keyword::InlineBlock => Self::InlineBlock,
            Keyword::Block | Keyword::FlowRoot | Keyword::WebkitBox => Self::Block,
            Keyword::ListItem => Self::ListItem,
            Keyword::Flex => Self::Flex,
            Keyword::InlineFlex => Self::InlineFlex,
            Keyword::Grid => Self::Grid,
            Keyword::InlineGrid => Self::InlineGrid,
            Keyword::Table => Self::Table,
            Keyword::InlineTable => Self::InlineTable,
            Keyword::TableRowGroup => Self::RowGroup,
            Keyword::TableHeaderGroup => Self::HeaderGroup,
            Keyword::TableFooterGroup => Self::FooterGroup,
            Keyword::TableRow => Self::Row,
            Keyword::TableCell => Self::Cell,
            Keyword::TableCaption => Self::Caption,
            Keyword::TableColumn => Self::Column,
            Keyword::TableColumnGroup => Self::ColumnGroup,
            _ => Self::Inline,
        }
    }

    /// Whether the box is placed among text instead of below what comes before it.
    pub(crate) fn is_inline_level(self) -> bool {
        matches!(
            self,
            Self::Inline
                | Self::InlineBlock
                | Self::InlineFlex
                | Self::InlineGrid
                | Self::InlineTable
        )
    }

    /// What an inline box becomes as the child of a flex or grid container, or out of the flow.
    pub(crate) fn blockified(self) -> Self {
        match self {
            Self::Inline | Self::InlineBlock => Self::Block,
            Self::InlineFlex => Self::Flex,
            Self::InlineGrid => Self::Grid,
            Self::InlineTable => Self::Table,
            other => other,
        }
    }

    pub(crate) fn is_row_group(self) -> bool {
        matches!(self, Self::RowGroup | Self::HeaderGroup | Self::FooterGroup)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextAlign {
    Start,
    End,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextTransform {
    None,
    Capitalize,
    Uppercase,
    Lowercase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decoration {
    None,
    Underline,
    LineThrough,
}

/// How white space and line breaks in the source show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WhiteSpace {
    pub(crate) collapses: bool,
    pub(crate) keeps_breaks: bool,
    pub(crate) wraps: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextStyle {
    pub(crate) font: Font,
    pub(crate) font_size: f32,
    pub(crate) line_height: LineHeight,
    pub(crate) color: Hsla,
    pub(crate) align: TextAlign,
    pub(crate) indent: Length,
    pub(crate) transform: TextTransform,
    pub(crate) white_space: WhiteSpace,
    /// Words that are too long for a line break anywhere.
    pub(crate) breaks_words: bool,
    /// Lines break between any two characters.
    pub(crate) breaks_anywhere: bool,
    pub(crate) decoration: Decoration,
    pub(crate) decoration_color: Hsla,
    pub(crate) is_wavy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum VerticalAlign {
    Baseline,
    Sub,
    Super,
    Top,
    TextTop,
    Middle,
    Bottom,
    TextBottom,
    /// Up from the baseline. Percentages refer to the line height.
    Raised(Length),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Line {
    pub(crate) width: f32,
    pub(crate) color: Hsla,
    pub(crate) is_dashed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decorations {
    pub(crate) background: Hsla,
    /// In the place of `background`, with it behind.
    pub(crate) gradient: Option<Gradient>,
    pub(crate) borders: Rect<Line>,
    /// Top left, top right, bottom right, bottom left.
    pub(crate) radii: [Length; 4],
    pub(crate) shadows: Option<Shadows>,
    pub(crate) outline: Line,
    pub(crate) outline_offset: f32,
}

impl Decorations {
    fn none() -> Self {
        Self {
            background: gpui::transparent_black(),
            gradient: None,
            borders: Rect {
                left: Line::default(),
                right: Line::default(),
                top: Line::default(),
                bottom: Line::default(),
            },
            radii: [Length::ZERO; 4],
            shadows: None,
            outline: Line::default(),
            outline_offset: 0.0,
        }
    }

    pub(crate) fn is_visible(&self) -> bool {
        let Rect {
            left,
            right,
            top,
            bottom,
        } = self.borders;
        let lines = [left, right, top, bottom, self.outline];
        self.background.a > 0.0
            || self.gradient.is_some()
            || self.shadows.is_some()
            || lines
                .iter()
                .any(|line| line.width > 0.0 && line.color.a > 0.0)
    }
}

/// The paint of SVG shapes. `None` leaves it to the attributes of the shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShapeStyle {
    pub(crate) fill: Option<ShapePaint>,
    pub(crate) stroke: Option<ShapePaint>,
    pub(crate) stroke_width: Option<f32>,
    pub(crate) fill_opacity: Option<f32>,
    pub(crate) stroke_opacity: Option<f32>,
    pub(crate) text_anchor: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ShapePaint {
    None,
    Color(css::Color),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListMarker {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    Alphabetic { is_upper: bool },
    Roman { is_upper: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollMode {
    Visible,
    Clip,
    /// Only a script can scroll it.
    Hidden,
    Scroll,
}

impl ScrollMode {
    pub(crate) fn clips(self) -> bool {
        self != Self::Visible
    }

    /// Whether a script or the user can scroll it.
    pub(crate) fn is_container(self) -> bool {
        matches!(self, Self::Hidden | Self::Scroll)
    }

    pub(crate) fn can_scroll(self) -> bool {
        self == Self::Scroll
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectFit {
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

#[derive(Clone, Debug)]
pub(crate) struct BoxStyle {
    pub(crate) display: Display,
    pub(crate) layout: LayoutStyle,
    pub(crate) text: Arc<TextStyle>,
    pub(crate) decorations: Decorations,
    pub(crate) shape: ShapeStyle,
    pub(crate) vertical_align: VerticalAlign,
    pub(crate) scroll: Point<ScrollMode>,
    pub(crate) opacity: f32,
    pub(crate) is_visible: bool,
    pub(crate) z_index: Option<i32>,
    pub(crate) order: i32,
    pub(crate) transform: Option<Transform>,
    pub(crate) list_marker: ListMarker,
    pub(crate) cursor: Option<CursorStyle>,
    pub(crate) takes_pointer: bool,
    pub(crate) selects_text: bool,
    pub(crate) has_ellipsis: bool,
    pub(crate) line_clamp: Option<usize>,
    pub(crate) has_native_look: bool,
    pub(crate) object_fit: ObjectFit,
    pub(crate) collapses_borders: bool,
    pub(crate) border_spacing: (f32, f32),
    pub(crate) has_fixed_columns: bool,
    pub(crate) is_caption_below: bool,
    pub(crate) accent_color: Option<Hsla>,
    pub(crate) content: Option<css::Content>,
    /// `currentColor`, for what is written as CSS again.
    pub(crate) css_color: css::Color,
}

impl BoxStyle {
    pub(crate) fn is_out_of_flow(&self) -> bool {
        self.layout.position.is_out_of_flow()
    }

    pub(crate) fn is_positioned(&self) -> bool {
        self.layout.position != Position::Static
    }

    /// The style of a box that no element has, around content of this one.
    pub(crate) fn anonymous(&self, display: Display) -> Self {
        Self {
            display,
            layout: LayoutStyle {
                display: if display == Display::Cell {
                    taffy::Display::FlowRoot
                } else {
                    taffy::Display::Block
                },
                ..LayoutStyle::default()
            },
            text: self.text.clone(),
            decorations: Decorations::none(),
            shape: ShapeStyle::default(),
            vertical_align: VerticalAlign::Baseline,
            scroll: Point {
                x: ScrollMode::Visible,
                y: ScrollMode::Visible,
            },
            opacity: 1.0,
            is_visible: self.is_visible,
            z_index: None,
            order: 0,
            transform: None,
            list_marker: ListMarker::None,
            cursor: self.cursor,
            takes_pointer: self.takes_pointer,
            selects_text: self.selects_text,
            has_ellipsis: self.has_ellipsis,
            line_clamp: self.line_clamp,
            has_native_look: self.has_native_look,
            object_fit: ObjectFit::Fill,
            collapses_borders: self.collapses_borders,
            border_spacing: self.border_spacing,
            has_fixed_columns: false,
            is_caption_below: false,
            accent_color: self.accent_color,
            content: None,
            css_color: self.css_color,
        }
    }

    /// Whether replacing one style by the other can change where anything is.
    pub(crate) fn has_layout_of(&self, other: &Self) -> bool {
        let (text, other_text) = (&*self.text, &*other.text);
        self.display == other.display
            && self.layout == other.layout
            && self.vertical_align == other.vertical_align
            && self.scroll == other.scroll
            && self.order == other.order
            && self.list_marker == other.list_marker
            && self.has_ellipsis == other.has_ellipsis
            && self.line_clamp == other.line_clamp
            && self.has_native_look == other.has_native_look
            && self.collapses_borders == other.collapses_borders
            && self.border_spacing == other.border_spacing
            && self.has_fixed_columns == other.has_fixed_columns
            && self.is_caption_below == other.is_caption_below
            && self.content == other.content
            && text.font == other_text.font
            && text.font_size == other_text.font_size
            && text.line_height == other_text.line_height
            && text.align == other_text.align
            && text.indent == other_text.indent
            && text.transform == other_text.transform
            && text.white_space == other_text.white_space
            && text.breaks_words == other_text.breaks_words
            && text.breaks_anywhere == other_text.breaks_anywhere
    }
}

/// Names a declared value that has no effect here.
pub(crate) type Reject<'a> = dyn FnMut(Longhand, &Value) + 'a;

pub(crate) struct Converter<'a> {
    style: &'a ComputedStyle,
    fonts: &'a InstalledFonts,
    reject: &'a mut Reject<'a>,
}

impl<'a> Converter<'a> {
    pub(crate) fn new(
        style: &'a ComputedStyle,
        fonts: &'a InstalledFonts,
        reject: &'a mut Reject<'a>,
    ) -> Self {
        Self {
            style,
            fonts,
            reject,
        }
    }

    /// `parent_text` is what text decorations go on from, because they apply to everything inside
    /// of an element although they are not inherited.
    pub(crate) fn convert(mut self, parent_text: Option<&TextStyle>) -> BoxStyle {
        let text = Arc::new(self.text(parent_text));
        let display = Display::of(self.style.get(Longhand::Display));
        let overflow = Point {
            x: self.scroll_mode(Longhand::OverflowX),
            y: self.scroll_mode(Longhand::OverflowY),
        };
        let scroll = match (overflow.x, overflow.y) {
            (ScrollMode::Visible, y) if !matches!(y, ScrollMode::Visible | ScrollMode::Clip) => {
                Point {
                    x: ScrollMode::Scroll,
                    y,
                }
            }
            (x, ScrollMode::Visible) if !matches!(x, ScrollMode::Visible | ScrollMode::Clip) => {
                Point {
                    x,
                    y: ScrollMode::Scroll,
                }
            }
            (x, y) => Point { x, y },
        };
        let decorations = self.decorations(&text);
        let layout = self.layout(display, scroll, &decorations.borders);
        let accent_color = self.style.get(Longhand::AccentColor);
        BoxStyle {
            display,
            layout,
            decorations,
            shape: self.shape(),
            vertical_align: self.vertical_align(),
            scroll,
            opacity: self.number(Longhand::Opacity, 1.0),
            is_visible: !matches!(
                self.keyword(Longhand::Visibility),
                Some(Keyword::Hidden | Keyword::Collapse)
            ),
            z_index: match self.style.get(Longhand::ZIndex) {
                Some(Value::Number(index)) => Some(*index as i32),
                _ => None,
            },
            order: self.number(Longhand::Order, 0.0) as i32,
            transform: match self.style.get(Longhand::Transform) {
                Some(Value::Transform(transform)) => Some(transform.clone()),
                _ => None,
            },
            list_marker: self.list_marker(),
            cursor: self.cursor(),
            takes_pointer: self.keyword(Longhand::PointerEvents) != Some(Keyword::None),
            selects_text: self.keyword(Longhand::UserSelect) != Some(Keyword::None),
            has_ellipsis: self.keyword(Longhand::TextOverflow) == Some(Keyword::Ellipsis),
            line_clamp: match self.style.get(Longhand::LineClamp) {
                Some(Value::Number(lines)) if *lines >= 1.0 => Some(*lines as usize),
                _ => None,
            },
            has_native_look: self.keyword(Longhand::Appearance) != Some(Keyword::None),
            object_fit: match self.keyword(Longhand::ObjectFit) {
                Some(Keyword::Contain) => ObjectFit::Contain,
                Some(Keyword::Cover) => ObjectFit::Cover,
                Some(Keyword::None) => ObjectFit::None,
                Some(Keyword::ScaleDown) => ObjectFit::ScaleDown,
                _ => ObjectFit::Fill,
            },
            collapses_borders: self.keyword(Longhand::BorderCollapse) == Some(Keyword::Collapse),
            border_spacing: match self.style.get(Longhand::BorderSpacing) {
                Some(Value::Spacing {
                    horizontal,
                    vertical,
                }) => (*horizontal, *vertical),
                _ => (0.0, 0.0),
            },
            has_fixed_columns: self.keyword(Longhand::TableLayout) == Some(Keyword::Fixed),
            is_caption_below: self.keyword(Longhand::CaptionSide) == Some(Keyword::Bottom),
            accent_color: accent_color.map(|value| self.color_of(value)),
            content: match self.style.get(Longhand::Content) {
                Some(Value::Content(content)) => Some(content.clone()),
                _ => None,
            },
            css_color: self.style.color(),
            text,
        }
    }

    fn keyword(&self, longhand: Longhand) -> Option<Keyword> {
        match self.style.get(longhand)? {
            Value::Keyword(keyword) => Some(*keyword),
            _ => None,
        }
    }

    fn number(&self, longhand: Longhand, initial: f32) -> f32 {
        match self.style.get(longhand) {
            Some(Value::Number(number)) => *number,
            _ => initial,
        }
    }

    fn length(&self, longhand: Longhand) -> Option<Length> {
        match self.style.get(longhand)? {
            Value::Length(length) => Some(*length),
            _ => None,
        }
    }

    fn color_of(&self, value: &Value) -> Hsla {
        match value {
            Value::Color(color) => ui::hsla(*color),
            _ => ui::hsla(self.style.color()),
        }
    }

    fn color(&self, longhand: Longhand) -> Hsla {
        self.style.get(longhand).map_or_else(
            || ui::hsla(self.style.color()),
            |value| self.color_of(value),
        )
    }

    fn text(&mut self, parent: Option<&TextStyle>) -> TextStyle {
        let mut font = match self.style.get(Longhand::FontFamily) {
            Some(Value::FontFamilies(families)) => {
                let choice = self.fonts.choose(families);
                Font {
                    fallbacks: Some(choice.fallbacks),
                    ..gpui::font(choice.family)
                }
            }
            _ => gpui::font(".SystemUIFont"),
        };
        if let Some(Value::FontWeight(weight)) = self.style.get(Longhand::FontWeight) {
            font.weight = gpui::FontWeight(weight.value());
        }
        match self.keyword(Longhand::FontStyle) {
            Some(Keyword::Italic) => font.style = gpui::FontStyle::Italic,
            Some(Keyword::Oblique) => font.style = gpui::FontStyle::Oblique,
            _ => {}
        }
        if self.keyword(Longhand::FontVariantNumeric) == Some(Keyword::TabularNums) {
            font.features = FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
        }
        for spacing in [Longhand::LetterSpacing, Longhand::WordSpacing] {
            if let Some(value @ Value::Length(length)) = self.style.get(spacing)
                && *length != Length::ZERO
            {
                (self.reject)(spacing, value);
            }
        }
        let line_height = match self.style.get(Longhand::LineHeight) {
            Some(Value::LineHeight(height)) => *height,
            _ => LineHeight::Normal,
        };
        let align = match self.keyword(Longhand::TextAlign) {
            Some(Keyword::Center) => TextAlign::Center,
            Some(Keyword::End | Keyword::Right) => TextAlign::End,
            Some(Keyword::Justify) => {
                (self.reject)(Longhand::TextAlign, &Value::Keyword(Keyword::Justify));
                TextAlign::Start
            }
            _ => TextAlign::Start,
        };
        let mut white_space = match self.keyword(Longhand::WhiteSpace) {
            Some(Keyword::Nowrap) => (true, false, false),
            Some(Keyword::Pre) => (false, true, false),
            Some(Keyword::PreWrap | Keyword::BreakSpaces) => (false, true, true),
            Some(Keyword::PreLine) => (true, true, true),
            _ => (true, false, true),
        };
        if self.keyword(Longhand::TextWrap) == Some(Keyword::Nowrap) {
            white_space.2 = false;
        }
        let word_break = self.keyword(Longhand::WordBreak);
        let overflow_wrap = self.keyword(Longhand::OverflowWrap);
        let own_decoration = match self.keyword(Longhand::TextDecorationLine) {
            Some(Keyword::Underline) => Some(Decoration::Underline),
            Some(Keyword::LineThrough) => Some(Decoration::LineThrough),
            Some(Keyword::Overline) => {
                let value = Value::Keyword(Keyword::Overline);
                (self.reject)(Longhand::TextDecorationLine, &value);
                None
            }
            _ => None,
        };
        let is_inline = self.style.get(Longhand::Display).is_none();
        let around = parent.filter(|_| is_inline || own_decoration.is_none());
        let (decoration, decoration_color, is_wavy) = match (own_decoration, around) {
            (Some(decoration), _) => (
                decoration,
                self.color(Longhand::TextDecorationColor),
                self.keyword(Longhand::TextDecorationStyle) == Some(Keyword::Wavy),
            ),
            (None, Some(parent)) => (parent.decoration, parent.decoration_color, parent.is_wavy),
            (None, None) => (Decoration::None, ui::hsla(self.style.color()), false),
        };
        TextStyle {
            font,
            font_size: self.style.font_size(),
            line_height,
            color: ui::hsla(self.style.color()),
            align,
            indent: self.length(Longhand::TextIndent).unwrap_or(Length::ZERO),
            transform: match self.keyword(Longhand::TextTransform) {
                Some(Keyword::Capitalize) => TextTransform::Capitalize,
                Some(Keyword::Uppercase) => TextTransform::Uppercase,
                Some(Keyword::Lowercase) => TextTransform::Lowercase,
                _ => TextTransform::None,
            },
            white_space: WhiteSpace {
                collapses: white_space.0,
                keeps_breaks: white_space.1,
                wraps: white_space.2,
            },
            breaks_words: matches!(overflow_wrap, Some(Keyword::BreakWord | Keyword::Anywhere))
                || word_break == Some(Keyword::BreakWord),
            breaks_anywhere: word_break == Some(Keyword::BreakAll),
            decoration,
            decoration_color,
            is_wavy,
        }
    }

    fn line(&self, width: Longhand, style: Longhand, color: Longhand) -> Line {
        let style = self.keyword(style);
        if matches!(style, None | Some(Keyword::None | Keyword::Hidden)) {
            return Line::default();
        }
        Line {
            width: self.length(width).map_or(3.0, |width| width.px),
            color: self.color(color),
            is_dashed: matches!(style, Some(Keyword::Dashed | Keyword::Dotted)),
        }
    }

    fn decorations(&self, text: &TextStyle) -> Decorations {
        let background = match self.style.get(Longhand::BackgroundColor) {
            Some(Value::Color(color)) => ui::hsla(*color),
            Some(Value::CurrentColor) => text.color,
            _ => gpui::transparent_black(),
        };
        let borders = Rect {
            left: self.line(
                Longhand::BorderLeftWidth,
                Longhand::BorderLeftStyle,
                Longhand::BorderLeftColor,
            ),
            right: self.line(
                Longhand::BorderRightWidth,
                Longhand::BorderRightStyle,
                Longhand::BorderRightColor,
            ),
            top: self.line(
                Longhand::BorderTopWidth,
                Longhand::BorderTopStyle,
                Longhand::BorderTopColor,
            ),
            bottom: self.line(
                Longhand::BorderBottomWidth,
                Longhand::BorderBottomStyle,
                Longhand::BorderBottomColor,
            ),
        };
        let radii = [
            Longhand::BorderTopLeftRadius,
            Longhand::BorderTopRightRadius,
            Longhand::BorderBottomRightRadius,
            Longhand::BorderBottomLeftRadius,
        ];
        Decorations {
            background,
            gradient: Gradient::of_background(|property| self.style.get(property)),
            borders,
            radii: radii.map(|radius| self.length(radius).unwrap_or(Length::ZERO)),
            shadows: match self.style.get(Longhand::BoxShadow) {
                Some(Value::Shadows(shadows)) if shadows.iter().len() > 0 => Some(shadows.clone()),
                _ => None,
            },
            outline: self.line(
                Longhand::OutlineWidth,
                Longhand::OutlineStyle,
                Longhand::OutlineColor,
            ),
            outline_offset: self
                .length(Longhand::OutlineOffset)
                .map_or(0.0, |offset| offset.px),
        }
    }

    fn shape(&self) -> ShapeStyle {
        let paint = |longhand| {
            Some(match self.style.get(longhand)? {
                Value::Keyword(_) => ShapePaint::None,
                Value::Color(color) => ShapePaint::Color(*color),
                _ => ShapePaint::Color(self.style.color()),
            })
        };
        let number = |longhand| match self.style.get(longhand)? {
            Value::Number(number) => Some(*number),
            _ => None,
        };
        ShapeStyle {
            fill: paint(Longhand::Fill),
            stroke: paint(Longhand::Stroke),
            stroke_width: self.length(Longhand::StrokeWidth).map(|width| width.px),
            fill_opacity: number(Longhand::FillOpacity),
            stroke_opacity: number(Longhand::StrokeOpacity),
            text_anchor: match self.keyword(Longhand::TextAnchor) {
                Some(Keyword::Start) => Some("start"),
                Some(Keyword::Middle) => Some("middle"),
                Some(Keyword::End) => Some("end"),
                _ => None,
            },
        }
    }

    fn vertical_align(&self) -> VerticalAlign {
        match self.style.get(Longhand::VerticalAlign) {
            Some(Value::Length(length)) => VerticalAlign::Raised(*length),
            Some(Value::Keyword(keyword)) => match keyword {
                Keyword::Sub => VerticalAlign::Sub,
                Keyword::Super => VerticalAlign::Super,
                Keyword::Top => VerticalAlign::Top,
                Keyword::TextTop => VerticalAlign::TextTop,
                Keyword::Middle => VerticalAlign::Middle,
                Keyword::Bottom => VerticalAlign::Bottom,
                Keyword::TextBottom => VerticalAlign::TextBottom,
                _ => VerticalAlign::Baseline,
            },
            _ => VerticalAlign::Baseline,
        }
    }

    fn list_marker(&self) -> ListMarker {
        match self.keyword(Longhand::ListStyleType) {
            Some(Keyword::None) => ListMarker::None,
            Some(Keyword::Circle) => ListMarker::Circle,
            Some(Keyword::Square) => ListMarker::Square,
            Some(Keyword::Decimal) => ListMarker::Decimal,
            Some(Keyword::LowerAlpha) => ListMarker::Alphabetic { is_upper: false },
            Some(Keyword::UpperAlpha) => ListMarker::Alphabetic { is_upper: true },
            Some(Keyword::LowerRoman) => ListMarker::Roman { is_upper: false },
            Some(Keyword::UpperRoman) => ListMarker::Roman { is_upper: true },
            _ => ListMarker::Disc,
        }
    }

    fn scroll_mode(&self, longhand: Longhand) -> ScrollMode {
        match self.keyword(longhand) {
            Some(Keyword::Hidden) => ScrollMode::Hidden,
            Some(Keyword::Clip) => ScrollMode::Clip,
            Some(Keyword::Scroll | Keyword::Auto) => ScrollMode::Scroll,
            _ => ScrollMode::Visible,
        }
    }

    fn cursor(&self) -> Option<CursorStyle> {
        Some(match self.keyword(Longhand::Cursor)? {
            Keyword::Pointer => CursorStyle::PointingHand,
            Keyword::Text => CursorStyle::IBeam,
            Keyword::VerticalText => CursorStyle::IBeamCursorForVerticalLayout,
            Keyword::Move | Keyword::Grab | Keyword::AllScroll => CursorStyle::OpenHand,
            Keyword::Grabbing => CursorStyle::ClosedHand,
            Keyword::NotAllowed | Keyword::NoDrop => CursorStyle::OperationNotAllowed,
            Keyword::Crosshair | Keyword::Cell => CursorStyle::Crosshair,
            Keyword::Copy => CursorStyle::DragCopy,
            Keyword::Alias => CursorStyle::DragLink,
            Keyword::ContextMenu => CursorStyle::ContextualMenu,
            Keyword::ColResize => CursorStyle::ResizeColumn,
            Keyword::RowResize => CursorStyle::ResizeRow,
            Keyword::EwResize | Keyword::EResize | Keyword::WResize => CursorStyle::ResizeLeftRight,
            Keyword::NsResize | Keyword::NResize | Keyword::SResize => CursorStyle::ResizeUpDown,
            Keyword::NwseResize | Keyword::NwResize | Keyword::SeResize => {
                CursorStyle::ResizeUpLeftDownRight
            }
            Keyword::NeswResize | Keyword::NeResize | Keyword::SwResize => {
                CursorStyle::ResizeUpRightDownLeft
            }
            Keyword::Auto => return None,
            _ => CursorStyle::Arrow,
        })
    }

    fn size(&mut self, longhand: Longhand) -> Dimension {
        match self.style.get(longhand) {
            Some(Value::Length(length)) => dimension(*length),
            Some(Value::Keyword(Keyword::MinContent)) => Dimension::min_content(),
            Some(Value::Keyword(Keyword::MaxContent)) => Dimension::max_content(),
            Some(Value::Keyword(Keyword::FitContent)) => Dimension::fit_content(),
            Some(Value::Keyword(Keyword::Content)) => Dimension::content(),
            _ => Dimension::auto(),
        }
    }

    fn limit(&mut self, longhand: Longhand) -> LengthPercentageAuto {
        match self.style.get(longhand) {
            Some(Value::Length(length)) => length_or_auto(*length),
            Some(value @ Value::Keyword(keyword))
                if !matches!(keyword, Keyword::Auto | Keyword::None) =>
            {
                (self.reject)(longhand, value);
                LengthPercentageAuto::auto()
            }
            _ => LengthPercentageAuto::auto(),
        }
    }

    fn offset(&self, longhand: Longhand, missing: LengthPercentageAuto) -> LengthPercentageAuto {
        match self.style.get(longhand) {
            Some(Value::Length(length)) => length_or_auto(*length),
            Some(Value::Keyword(Keyword::Auto)) => LengthPercentageAuto::auto(),
            _ => missing,
        }
    }

    fn padding(&self, longhand: Longhand) -> LengthPercentage {
        self.length(longhand)
            .map_or_else(|| LengthPercentage::length(0.0), length_percentage)
    }

    fn layout(
        &mut self,
        display: Display,
        scroll: Point<ScrollMode>,
        borders: &Rect<Line>,
    ) -> LayoutStyle {
        let border = |line: Line| LengthPercentage::length(line.width);
        let overflow = |mode| match mode {
            ScrollMode::Visible => Overflow::Visible,
            ScrollMode::Clip => Overflow::Clip,
            ScrollMode::Hidden | ScrollMode::Scroll => Overflow::Hidden,
        };
        let auto = LengthPercentageAuto::auto();
        let zero = LengthPercentageAuto::length(0.0);
        LayoutStyle {
            display: match display {
                Display::None => taffy::Display::None,
                Display::Flex | Display::InlineFlex => taffy::Display::Flex,
                Display::Grid | Display::InlineGrid => taffy::Display::Grid,
                Display::InlineBlock | Display::Cell | Display::Caption => taffy::Display::FlowRoot,
                _ => taffy::Display::Block,
            },
            item_is_table: matches!(display, Display::Table | Display::InlineTable),
            box_sizing: match self.keyword(Longhand::BoxSizing) {
                Some(Keyword::BorderBox) => BoxSizing::BorderBox,
                _ => BoxSizing::ContentBox,
            },
            overflow: scroll.map(overflow),
            position: match self.keyword(Longhand::Position) {
                Some(Keyword::Relative) => Position::Relative,
                Some(Keyword::Absolute) => Position::Absolute,
                Some(Keyword::Fixed) => Position::Fixed,
                Some(Keyword::Sticky) => Position::Sticky,
                _ => Position::Static,
            },
            inset: Rect {
                left: self.offset(Longhand::Left, auto),
                right: self.offset(Longhand::Right, auto),
                top: self.offset(Longhand::Top, auto),
                bottom: self.offset(Longhand::Bottom, auto),
            },
            size: Size {
                width: self.size(Longhand::Width),
                height: self.size(Longhand::Height),
            },
            min_size: Size {
                width: self.limit(Longhand::MinWidth),
                height: self.limit(Longhand::MinHeight),
            },
            max_size: Size {
                width: self.limit(Longhand::MaxWidth),
                height: self.limit(Longhand::MaxHeight),
            },
            aspect_ratio: match self.style.get(Longhand::AspectRatio) {
                Some(Value::Number(ratio)) => Some(*ratio),
                _ => None,
            },
            margin: Rect {
                left: self.offset(Longhand::MarginLeft, zero),
                right: self.offset(Longhand::MarginRight, zero),
                top: self.offset(Longhand::MarginTop, zero),
                bottom: self.offset(Longhand::MarginBottom, zero),
            },
            padding: Rect {
                left: self.padding(Longhand::PaddingLeft),
                right: self.padding(Longhand::PaddingRight),
                top: self.padding(Longhand::PaddingTop),
                bottom: self.padding(Longhand::PaddingBottom),
            },
            border: Rect {
                left: border(borders.left),
                right: border(borders.right),
                top: border(borders.top),
                bottom: border(borders.bottom),
            },
            align_items: self.alignment(Longhand::AlignItems).unwrap_or_default(),
            align_self: self.alignment(Longhand::AlignSelf),
            justify_items: self.alignment(Longhand::JustifyItems).unwrap_or_default(),
            justify_self: self.alignment(Longhand::JustifySelf),
            align_content: self.distribution(Longhand::AlignContent),
            justify_content: self.distribution(Longhand::JustifyContent),
            gap: Size {
                width: self.padding(Longhand::ColumnGap),
                height: self.padding(Longhand::RowGap),
            },
            flex_direction: match self.keyword(Longhand::FlexDirection) {
                Some(Keyword::Column) => FlexDirection::Column,
                Some(Keyword::ColumnReverse) => FlexDirection::ColumnReverse,
                Some(Keyword::RowReverse) => FlexDirection::RowReverse,
                _ => FlexDirection::Row,
            },
            flex_wrap: match self.keyword(Longhand::FlexWrap) {
                Some(Keyword::Wrap) => FlexWrap::Wrap,
                Some(Keyword::WrapReverse) => FlexWrap::WrapReverse,
                _ => FlexWrap::NoWrap,
            },
            flex_basis: self.size(Longhand::FlexBasis),
            flex_grow: self.number(Longhand::FlexGrow, 0.0),
            flex_shrink: self.number(Longhand::FlexShrink, 1.0),
            grid_auto_flow: match self.style.get(Longhand::GridAutoFlow) {
                Some(Value::GridFlow(flow)) => match (flow.is_column, flow.is_dense) {
                    (false, false) => GridAutoFlow::Row,
                    (true, false) => GridAutoFlow::Column,
                    (false, true) => GridAutoFlow::RowDense,
                    (true, true) => GridAutoFlow::ColumnDense,
                },
                _ => GridAutoFlow::Row,
            },
            grid_row: taffy::Line {
                start: self.placement(Longhand::GridRowStart),
                end: self.placement(Longhand::GridRowEnd),
            },
            grid_column: taffy::Line {
                start: self.placement(Longhand::GridColumnStart),
                end: self.placement(Longhand::GridColumnEnd),
            },
            ..self.tracks(display)
        }
    }

    fn tracks(&self, display: Display) -> LayoutStyle {
        let mut layout = LayoutStyle::default();
        if !matches!(display, Display::Grid | Display::InlineGrid) {
            return layout;
        }
        let list = |longhand| match self.style.get(longhand) {
            Some(Value::TrackList(list)) => Some(list),
            _ => None,
        };
        if let Some(columns) = list(Longhand::GridTemplateColumns) {
            layout.grid_template_columns = template(columns);
            layout.grid_template_column_names = columns.line_names.to_vec();
        }
        if let Some(rows) = list(Longhand::GridTemplateRows) {
            layout.grid_template_rows = template(rows);
            layout.grid_template_row_names = rows.line_names.to_vec();
        }
        if let Some(columns) = list(Longhand::GridAutoColumns) {
            layout.grid_auto_columns = single_tracks(columns);
        }
        if let Some(rows) = list(Longhand::GridAutoRows) {
            layout.grid_auto_rows = single_tracks(rows);
        }
        if let Some(Value::GridAreas(areas)) = self.style.get(Longhand::GridTemplateAreas) {
            layout.grid_template_areas = Some(GridTemplateAreas {
                areas: areas
                    .areas
                    .iter()
                    .map(|area| GridTemplateArea {
                        name: area.name.clone(),
                        row_start: area.row_start,
                        row_end: area.row_end,
                        column_start: area.column_start,
                        column_end: area.column_end,
                    })
                    .collect(),
                row_count: areas.rows,
                column_count: areas.columns,
            });
        }
        layout
    }

    fn placement(&self, longhand: Longhand) -> GridPlacement<Arc<str>> {
        let Some(Value::GridLine(line)) = self.style.get(longhand) else {
            return GridPlacement::Auto;
        };
        match line {
            GridLine::Auto => GridPlacement::Auto,
            GridLine::Index(index) => GridPlacement::from_line_index(*index),
            GridLine::Span(count) => GridPlacement::Span(*count),
            GridLine::Named { name, index } => {
                GridPlacement::NamedLine(name.clone(), index.unwrap_or(0))
            }
            GridLine::NamedSpan(name, count) => GridPlacement::NamedSpan(name.clone(), *count),
        }
    }

    fn alignment(&self, longhand: Longhand) -> Option<AlignItems> {
        Some(match self.keyword(longhand)? {
            Keyword::Start | Keyword::Left => AlignItems::START,
            Keyword::End | Keyword::Right => AlignItems::END,
            Keyword::FlexStart => AlignItems::FLEX_START,
            Keyword::FlexEnd => AlignItems::FLEX_END,
            Keyword::Center => AlignItems::CENTER,
            Keyword::Stretch => AlignItems::STRETCH,
            Keyword::Baseline => AlignItems::BASELINE,
            Keyword::Normal => AlignItems::NORMAL,
            _ => return None,
        })
    }

    fn distribution(&self, longhand: Longhand) -> AlignContent {
        match self.keyword(longhand) {
            Some(Keyword::Start | Keyword::Left) => AlignContent::START,
            Some(Keyword::End | Keyword::Right) => AlignContent::END,
            Some(Keyword::FlexStart) => AlignContent::FLEX_START,
            Some(Keyword::FlexEnd) => AlignContent::FLEX_END,
            Some(Keyword::Center) => AlignContent::CENTER,
            Some(Keyword::Stretch) => AlignContent::STRETCH,
            Some(Keyword::SpaceBetween) => AlignContent::SPACE_BETWEEN,
            Some(Keyword::SpaceAround) => AlignContent::SPACE_AROUND,
            Some(Keyword::SpaceEvenly) => AlignContent::SPACE_EVENLY,
            _ => AlignContent::NORMAL,
        }
    }
}

/// A length that depends on the size of the container packs both of its parts into the handle that
/// layout passes back. The lowest three bits have to stay empty, which costs the percentage
/// precision that no layout needs.
fn calc_handle(length: Length) -> CalcHandle {
    let percent = u64::from(length.percent.to_bits() & !0b111);
    CalcHandle::from_bits(u64::from(length.px.to_bits()) << 32 | percent)
}

pub(crate) fn resolve_calc(handle: CalcHandle, basis: f32) -> f32 {
    let bits = handle.to_bits();
    let px = f32::from_bits((bits >> 32) as u32);
    let percent = f32::from_bits(bits as u32 & !0b111);
    px + percent * basis / 100.0
}

pub(crate) fn resolve_length(length: Length, basis: f32) -> f32 {
    length.px + length.percent * basis / 100.0
}

/// `auto` resolves to nothing.
pub(crate) fn resolve_length_percentage(length: LengthPercentageAuto, basis: f32) -> f32 {
    length.resolve_or_zero(Some(basis), resolve_calc)
}

fn length_percentage(length: Length) -> LengthPercentage {
    match length {
        Length { px, percent: 0.0 } => LengthPercentage::length(px),
        Length { px: 0.0, percent } => LengthPercentage::percent(percent / 100.0),
        length => LengthPercentage::calc(calc_handle(length)),
    }
}

fn length_or_auto(length: Length) -> LengthPercentageAuto {
    match length {
        Length { px, percent: 0.0 } => LengthPercentageAuto::length(px),
        Length { px: 0.0, percent } => LengthPercentageAuto::percent(percent / 100.0),
        length => LengthPercentageAuto::calc(calc_handle(length)),
    }
}

fn dimension(length: Length) -> Dimension {
    match length {
        Length { px, percent: 0.0 } => Dimension::length(px),
        Length { px: 0.0, percent } => Dimension::percent(percent / 100.0),
        length => Dimension::calc(calc_handle(length)),
    }
}

fn track(track: Track) -> TrackSizingFunction {
    let min = match track.min {
        TrackBreadth::Length(Length { px, percent: 0.0 }) => MinTrackSizingFunction::length(px),
        TrackBreadth::Length(Length { px: 0.0, percent }) => {
            MinTrackSizingFunction::percent(percent / 100.0)
        }
        TrackBreadth::Length(length) => MinTrackSizingFunction::calc(calc_handle(length)),
        TrackBreadth::MinContent => MinTrackSizingFunction::min_content(),
        TrackBreadth::MaxContent => MinTrackSizingFunction::max_content(),
        TrackBreadth::Auto | TrackBreadth::Fraction(_) | TrackBreadth::FitContent(_) => {
            MinTrackSizingFunction::auto()
        }
    };
    let max = match track.max {
        TrackBreadth::Length(Length { px, percent: 0.0 }) => MaxTrackSizingFunction::length(px),
        TrackBreadth::Length(Length { px: 0.0, percent }) => {
            MaxTrackSizingFunction::percent(percent / 100.0)
        }
        TrackBreadth::Length(length) => MaxTrackSizingFunction::calc(calc_handle(length)),
        TrackBreadth::Fraction(factor) => MaxTrackSizingFunction::fr(factor),
        TrackBreadth::MinContent => MaxTrackSizingFunction::min_content(),
        TrackBreadth::MaxContent => MaxTrackSizingFunction::max_content(),
        TrackBreadth::FitContent(limit) if limit.percent == 0.0 => {
            MaxTrackSizingFunction::fit_content_px(limit.px)
        }
        TrackBreadth::FitContent(limit) => {
            MaxTrackSizingFunction::fit_content_percent(limit.percent / 100.0)
        }
        TrackBreadth::Auto => MaxTrackSizingFunction::auto(),
    };
    TrackSizingFunction { min, max }
}

fn template(list: &TrackList) -> Vec<GridTemplateComponent<Arc<str>>> {
    let component = |entry: &TrackEntry| match entry {
        TrackEntry::Track(single) => GridTemplateComponent::Single(track(*single)),
        TrackEntry::Repeat {
            repetition,
            tracks,
            line_names,
        } => GridTemplateComponent::Repeat(GridTemplateRepetition {
            count: match repetition {
                Repetition::Count(count) => RepetitionCount::Count(*count),
                Repetition::AutoFill => RepetitionCount::AutoFill,
                Repetition::AutoFit => RepetitionCount::AutoFit,
            },
            tracks: tracks.iter().copied().map(track).collect(),
            line_names: line_names.clone(),
        }),
    };
    list.entries.iter().map(component).collect()
}

fn single_tracks(list: &TrackList) -> Vec<TrackSizingFunction> {
    list.entries
        .iter()
        .filter_map(|entry| match entry {
            TrackEntry::Track(single) => Some(track(*single)),
            TrackEntry::Repeat { .. } => None,
        })
        .collect()
}
