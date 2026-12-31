mod grammar;
mod shorthand;

use std::sync::LazyLock;

use cssparser::Parser;
use rustc_hash::FxHashMap;

use crate::Value;
use crate::diagnostic::Parse;
use crate::parse::Context;
use grammar::{Grammar, LengthGrammar};
pub(crate) use shorthand::Shorthand;

macro_rules! longhands {
    ($($variant:ident $name:literal $inheritance:ident $grammar:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        #[non_exhaustive]
        pub enum Longhand {
            $($variant,)*
        }

        impl Longhand {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            pub const fn is_inherited(self) -> bool {
                match self {
                    $(Self::$variant => longhands!(@$inheritance),)*
                }
            }

            const fn grammar(self) -> Grammar {
                use crate::Keyword::*;
                match self {
                    $(Self::$variant => $grammar,)*
                }
            }
        }
    };
    (@inherited) => { true };
    (@reset) => { false };
}

const MARGIN: Grammar = Grammar::Length(LengthGrammar::ANY.or(&[crate::Keyword::Auto]));
const PADDING: Grammar = Grammar::Length(LengthGrammar::NON_NEGATIVE);
const SIZE: Grammar = Grammar::Length(LengthGrammar::NON_NEGATIVE.or(&[
    crate::Keyword::Auto,
    crate::Keyword::MinContent,
    crate::Keyword::MaxContent,
    crate::Keyword::FitContent,
]));
const MAXIMUM_SIZE: Grammar = Grammar::Length(LengthGrammar::NON_NEGATIVE.or(&[
    crate::Keyword::None,
    crate::Keyword::MinContent,
    crate::Keyword::MaxContent,
    crate::Keyword::FitContent,
]));
const GAP: Grammar = Grammar::Length(LengthGrammar::NON_NEGATIVE.or(&[crate::Keyword::Normal]));
const LINE_STYLE: Grammar = Grammar::Keyword(&[
    crate::Keyword::None,
    crate::Keyword::Hidden,
    crate::Keyword::Solid,
    crate::Keyword::Dashed,
    crate::Keyword::Dotted,
    crate::Keyword::Double,
    crate::Keyword::Groove,
    crate::Keyword::Ridge,
    crate::Keyword::Inset,
    crate::Keyword::Outset,
]);
const OVERFLOW: Grammar = Grammar::Keyword(&[
    crate::Keyword::Visible,
    crate::Keyword::Hidden,
    crate::Keyword::Clip,
    crate::Keyword::Scroll,
    crate::Keyword::Auto,
]);
const CONTENT_ALIGNMENT: Grammar = Grammar::Keyword(&[
    crate::Keyword::Normal,
    crate::Keyword::Start,
    crate::Keyword::End,
    crate::Keyword::FlexStart,
    crate::Keyword::FlexEnd,
    crate::Keyword::Center,
    crate::Keyword::Left,
    crate::Keyword::Right,
    crate::Keyword::Stretch,
    crate::Keyword::SpaceBetween,
    crate::Keyword::SpaceAround,
    crate::Keyword::SpaceEvenly,
]);
const ITEM_ALIGNMENT: Grammar = Grammar::Keyword(&[
    crate::Keyword::Auto,
    crate::Keyword::Normal,
    crate::Keyword::Start,
    crate::Keyword::End,
    crate::Keyword::FlexStart,
    crate::Keyword::FlexEnd,
    crate::Keyword::Center,
    crate::Keyword::Stretch,
    crate::Keyword::Baseline,
]);

longhands! {
    Color "color" inherited Grammar::Color;
    FontFamily "font-family" inherited Grammar::FontFamilies;
    FontSize "font-size" inherited Grammar::FontSize;
    FontStyle "font-style" inherited Grammar::Keyword(&[Normal, Italic, Oblique]);
    FontWeight "font-weight" inherited Grammar::FontWeight;
    LineHeight "line-height" inherited Grammar::LineHeight;
    LetterSpacing "letter-spacing" inherited
        Grammar::Length(LengthGrammar::ANY.without_percent().or(&[Normal]));
    WordSpacing "word-spacing" inherited
        Grammar::Length(LengthGrammar::ANY.without_percent().or(&[Normal]));
    TextAlign "text-align" inherited
        Grammar::Keyword(&[Start, End, Left, Right, Center, Justify]);
    TextIndent "text-indent" inherited Grammar::Length(LengthGrammar::ANY);
    TextTransform "text-transform" inherited
        Grammar::Keyword(&[None, Capitalize, Uppercase, Lowercase]);
    TextWrap "text-wrap" inherited Grammar::Keyword(&[Wrap, Nowrap]);
    WhiteSpace "white-space" inherited
        Grammar::Keyword(&[Normal, Nowrap, Pre, PreWrap, PreLine, BreakSpaces]);
    WordBreak "word-break" inherited
        Grammar::Keyword(&[Normal, BreakAll, KeepAll, BreakWord]);
    OverflowWrap "overflow-wrap" inherited Grammar::Keyword(&[Normal, BreakWord, Anywhere]);
    ListStyleType "list-style-type" inherited Grammar::Keyword(&[
        None, Disc, Circle, Square, Decimal, LowerAlpha, UpperAlpha, LowerRoman, UpperRoman,
    ]);
    Visibility "visibility" inherited Grammar::Keyword(&[Visible, Hidden, Collapse]);
    Cursor "cursor" inherited Grammar::Keyword(&[
        Auto, Default, Pointer, Text, Move, Grab, Grabbing, NotAllowed, Wait, Help, Crosshair,
        Copy, Alias, None, ColResize, RowResize, EwResize, NsResize, NwseResize, NeswResize,
        EResize, WResize, NResize, SResize, NeResize, NwResize, SeResize, SwResize, Cell,
        ContextMenu, NoDrop, Progress, VerticalText, ZoomIn, ZoomOut, AllScroll,
    ]);
    PointerEvents "pointer-events" inherited Grammar::Keyword(&[Auto, None]);
    CaretColor "caret-color" inherited Grammar::Color;
    AccentColor "accent-color" inherited Grammar::Color;
    ColorScheme "color-scheme" inherited Grammar::ColorSchemes;
    FontVariantNumeric "font-variant-numeric" inherited Grammar::Keyword(&[Normal, TabularNums]);
    BorderCollapse "border-collapse" inherited Grammar::Keyword(&[Separate, Collapse]);
    BorderSpacing "border-spacing" inherited Grammar::Spacing;
    CaptionSide "caption-side" inherited Grammar::Keyword(&[Top, Bottom]);
    Fill "fill" inherited Grammar::Paint;
    FillOpacity "fill-opacity" inherited Grammar::Opacity;
    Stroke "stroke" inherited Grammar::Paint;
    StrokeOpacity "stroke-opacity" inherited Grammar::Opacity;
    StrokeWidth "stroke-width" inherited Grammar::StrokeWidth;
    TextAnchor "text-anchor" inherited Grammar::Keyword(&[Start, Middle, End]);

    BackgroundColor "background-color" reset Grammar::Color;
    BackgroundImage "background-image" reset Grammar::Image;
    MaskImage "mask-image" reset Grammar::Image;
    BackgroundSize "background-size" reset Grammar::BackgroundSize;
    BackgroundClip "background-clip" reset
        Grammar::Keyword(&[BorderBox, PaddingBox, ContentBox, Text]);
    Opacity "opacity" reset Grammar::Opacity;
    BoxShadow "box-shadow" reset Grammar::Shadows;
    BorderTopWidth "border-top-width" reset Grammar::LineWidth;
    BorderRightWidth "border-right-width" reset Grammar::LineWidth;
    BorderBottomWidth "border-bottom-width" reset Grammar::LineWidth;
    BorderLeftWidth "border-left-width" reset Grammar::LineWidth;
    BorderTopStyle "border-top-style" reset LINE_STYLE;
    BorderRightStyle "border-right-style" reset LINE_STYLE;
    BorderBottomStyle "border-bottom-style" reset LINE_STYLE;
    BorderLeftStyle "border-left-style" reset LINE_STYLE;
    BorderTopColor "border-top-color" reset Grammar::Color;
    BorderRightColor "border-right-color" reset Grammar::Color;
    BorderBottomColor "border-bottom-color" reset Grammar::Color;
    BorderLeftColor "border-left-color" reset Grammar::Color;
    BorderTopLeftRadius "border-top-left-radius" reset PADDING;
    BorderTopRightRadius "border-top-right-radius" reset PADDING;
    BorderBottomRightRadius "border-bottom-right-radius" reset PADDING;
    BorderBottomLeftRadius "border-bottom-left-radius" reset PADDING;
    OutlineWidth "outline-width" reset Grammar::LineWidth;
    OutlineStyle "outline-style" reset LINE_STYLE;
    OutlineColor "outline-color" reset Grammar::Color;
    OutlineOffset "outline-offset" reset
        Grammar::Length(LengthGrammar::ANY.without_percent());
    TextDecorationLine "text-decoration-line" reset
        Grammar::Keyword(&[None, Underline, Overline, LineThrough]);
    TextDecorationStyle "text-decoration-style" reset
        Grammar::Keyword(&[Solid, Double, Dotted, Dashed, Wavy]);
    TextDecorationColor "text-decoration-color" reset Grammar::Color;
    TextOverflow "text-overflow" reset Grammar::Keyword(&[Clip, Ellipsis]);
    UserSelect "user-select" reset Grammar::Keyword(&[Auto, Text, None, All, Contain]);

    Display "display" reset Grammar::Keyword(&[
        None, Block, Inline, InlineBlock, Flex, InlineFlex, Grid, InlineGrid, Contents, FlowRoot,
        ListItem, Table, InlineTable, TableRow, TableCell, TableRowGroup, TableHeaderGroup,
        TableFooterGroup, TableCaption, TableColumn, TableColumnGroup, WebkitBox,
    ]);
    Content "content" reset Grammar::Content;
    Appearance "appearance" reset Grammar::Keyword(&[
        None, Auto, Textfield, Searchfield, Button, Checkbox, Radio, Menulist,
    ]);
    VerticalAlign "vertical-align" reset Grammar::Length(LengthGrammar::ANY.or(&[
        Baseline, Sub, Super, Top, TextTop, Middle, Bottom, TextBottom,
    ]));
    TableLayout "table-layout" reset Grammar::Keyword(&[Auto, Fixed]);
    AspectRatio "aspect-ratio" reset Grammar::Ratio;
    Transform "transform" reset Grammar::Transform;
    LineClamp "-webkit-line-clamp" reset Grammar::Integer(&[None]);
    BoxOrient "-webkit-box-orient" reset Grammar::Keyword(&[Horizontal, Vertical]);
    Position "position" reset
        Grammar::Keyword(&[Static, Relative, Absolute, Fixed, Sticky]);
    BoxSizing "box-sizing" reset Grammar::Keyword(&[ContentBox, BorderBox]);
    ObjectFit "object-fit" reset Grammar::Keyword(&[Fill, Contain, Cover, None, ScaleDown]);
    OverflowX "overflow-x" reset OVERFLOW;
    OverflowY "overflow-y" reset OVERFLOW;
    ZIndex "z-index" reset Grammar::Integer(&[Auto]);
    Top "top" reset MARGIN;
    Right "right" reset MARGIN;
    Bottom "bottom" reset MARGIN;
    Left "left" reset MARGIN;
    Width "width" reset SIZE;
    Height "height" reset SIZE;
    MinWidth "min-width" reset SIZE;
    MinHeight "min-height" reset SIZE;
    MaxWidth "max-width" reset MAXIMUM_SIZE;
    MaxHeight "max-height" reset MAXIMUM_SIZE;
    MarginTop "margin-top" reset MARGIN;
    MarginRight "margin-right" reset MARGIN;
    MarginBottom "margin-bottom" reset MARGIN;
    MarginLeft "margin-left" reset MARGIN;
    PaddingTop "padding-top" reset PADDING;
    PaddingRight "padding-right" reset PADDING;
    PaddingBottom "padding-bottom" reset PADDING;
    PaddingLeft "padding-left" reset PADDING;
    FlexDirection "flex-direction" reset
        Grammar::Keyword(&[Row, RowReverse, Column, ColumnReverse]);
    FlexWrap "flex-wrap" reset Grammar::Keyword(&[Nowrap, Wrap, WrapReverse]);
    FlexGrow "flex-grow" reset Grammar::NonNegativeNumber;
    FlexShrink "flex-shrink" reset Grammar::NonNegativeNumber;
    FlexBasis "flex-basis" reset Grammar::Length(LengthGrammar::NON_NEGATIVE.or(&[
        Auto, Content, MinContent, MaxContent, FitContent,
    ]));
    Order "order" reset Grammar::Integer(&[]);
    RowGap "row-gap" reset GAP;
    ColumnGap "column-gap" reset GAP;
    JustifyContent "justify-content" reset CONTENT_ALIGNMENT;
    AlignContent "align-content" reset CONTENT_ALIGNMENT;
    JustifyItems "justify-items" reset ITEM_ALIGNMENT;
    AlignItems "align-items" reset ITEM_ALIGNMENT;
    JustifySelf "justify-self" reset ITEM_ALIGNMENT;
    AlignSelf "align-self" reset ITEM_ALIGNMENT;
    GridTemplateColumns "grid-template-columns" reset Grammar::TrackList;
    GridTemplateRows "grid-template-rows" reset Grammar::TrackList;
    GridTemplateAreas "grid-template-areas" reset Grammar::GridAreas;
    GridAutoColumns "grid-auto-columns" reset Grammar::Tracks;
    GridAutoRows "grid-auto-rows" reset Grammar::Tracks;
    GridAutoFlow "grid-auto-flow" reset Grammar::GridFlow;
    GridColumnStart "grid-column-start" reset Grammar::GridLine;
    GridColumnEnd "grid-column-end" reset Grammar::GridLine;
    GridRowStart "grid-row-start" reset Grammar::GridLine;
    GridRowEnd "grid-row-end" reset Grammar::GridLine;
}

impl Longhand {
    pub const fn all() -> &'static [Self] {
        Self::ALL
    }

    /// The property that a name or one of its aliases stands for. `None` for shorthands.
    pub fn from_name(name: &str) -> Option<Self> {
        match Property::from_name(name)? {
            Property::Longhand(longhand) => Some(longhand),
            Property::Shorthand(_) => None,
        }
    }

    /// The text of the initial value once it is computed.
    pub const fn initial_text(self) -> &'static str {
        match self {
            Self::Color
            | Self::CaretColor
            | Self::BorderTopColor
            | Self::BorderRightColor
            | Self::BorderBottomColor
            | Self::BorderLeftColor
            | Self::OutlineColor
            | Self::TextDecorationColor => "currentcolor",
            Self::BackgroundColor => "rgba(0, 0, 0, 0)",
            Self::BackgroundSize => "auto",
            Self::BackgroundClip => "border-box",
            Self::FontFamily => "serif",
            Self::FontSize => "medium",
            Self::FontWeight => "400",
            Self::Opacity | Self::FlexShrink | Self::FillOpacity | Self::StrokeOpacity => "1",
            Self::StrokeWidth => "1px",
            Self::Fill => "rgb(0, 0, 0)",
            Self::FlexGrow | Self::Order => "0",
            Self::TextAlign | Self::TextAnchor => "start",
            Self::TextWrap => "wrap",
            Self::BorderCollapse => "separate",
            Self::CaptionSide => "top",
            Self::VerticalAlign => "baseline",
            Self::BoxOrient => "horizontal",
            Self::ListStyleType => "disc",
            Self::Visibility | Self::OverflowX | Self::OverflowY => "visible",
            Self::TextDecorationStyle => "solid",
            Self::TextOverflow => "clip",
            Self::Display => "inline",
            Self::Position => "static",
            Self::BoxSizing => "content-box",
            Self::ObjectFit => "fill",
            Self::FlexDirection | Self::GridAutoFlow => "row",
            Self::FlexWrap => "nowrap",
            Self::FontStyle
            | Self::LineHeight
            | Self::LetterSpacing
            | Self::WhiteSpace
            | Self::WordBreak
            | Self::OverflowWrap
            | Self::ColorScheme
            | Self::FontVariantNumeric
            | Self::Content
            | Self::RowGap
            | Self::ColumnGap
            | Self::JustifyContent
            | Self::AlignContent
            | Self::JustifyItems
            | Self::AlignItems => "normal",
            Self::TextTransform
            | Self::BackgroundImage
            | Self::MaskImage
            | Self::BoxShadow
            | Self::BorderTopStyle
            | Self::BorderRightStyle
            | Self::BorderBottomStyle
            | Self::BorderLeftStyle
            | Self::OutlineStyle
            | Self::TextDecorationLine
            | Self::Stroke
            | Self::Appearance
            | Self::Transform
            | Self::LineClamp
            | Self::GridTemplateColumns
            | Self::GridTemplateRows
            | Self::GridTemplateAreas
            | Self::MaxWidth
            | Self::MaxHeight => "none",
            Self::Cursor
            | Self::PointerEvents
            | Self::AccentColor
            | Self::UserSelect
            | Self::ZIndex
            | Self::Top
            | Self::Right
            | Self::Bottom
            | Self::Left
            | Self::Width
            | Self::Height
            | Self::FlexBasis
            | Self::TableLayout
            | Self::AspectRatio
            | Self::GridAutoColumns
            | Self::GridAutoRows
            | Self::GridColumnStart
            | Self::GridColumnEnd
            | Self::GridRowStart
            | Self::GridRowEnd
            | Self::JustifySelf
            | Self::AlignSelf => "auto",
            Self::BorderTopWidth
            | Self::BorderRightWidth
            | Self::BorderBottomWidth
            | Self::BorderLeftWidth
            | Self::OutlineWidth => "3px",
            Self::WordSpacing
            | Self::BorderSpacing
            | Self::TextIndent
            | Self::OutlineOffset
            | Self::BorderTopLeftRadius
            | Self::BorderTopRightRadius
            | Self::BorderBottomRightRadius
            | Self::BorderBottomLeftRadius
            | Self::MinWidth
            | Self::MinHeight
            | Self::MarginTop
            | Self::MarginRight
            | Self::MarginBottom
            | Self::MarginLeft
            | Self::PaddingTop
            | Self::PaddingRight
            | Self::PaddingBottom
            | Self::PaddingLeft => "0px",
        }
    }

    pub(crate) const COUNT: usize = Self::ALL.len();

    pub(crate) const fn initial(self) -> Value {
        match self {
            Self::BorderTopColor
            | Self::BorderRightColor
            | Self::BorderBottomColor
            | Self::BorderLeftColor
            | Self::OutlineColor
            | Self::TextDecorationColor => Value::CurrentColor,
            _ => Value::Initial,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Property {
    Longhand(Longhand),
    Shorthand(Shorthand),
}

/// Flow-relative and prefixed names. Text is laid out left to right and top to bottom, because
/// `direction` and `writing-mode` are not supported.
const ALIASES: &[(&str, Longhand)] = &[
    ("-webkit-user-select", Longhand::UserSelect),
    ("-webkit-background-clip", Longhand::BackgroundClip),
    ("-webkit-mask-image", Longhand::MaskImage),
    ("-webkit-background-size", Longhand::BackgroundSize),
    ("word-wrap", Longhand::OverflowWrap),
    ("-webkit-appearance", Longhand::Appearance),
    ("-moz-appearance", Longhand::Appearance),
    ("-webkit-transform", Longhand::Transform),
    ("grid-row-gap", Longhand::RowGap),
    ("grid-column-gap", Longhand::ColumnGap),
    ("line-clamp", Longhand::LineClamp),
    ("-webkit-flex-direction", Longhand::FlexDirection),
    ("block-size", Longhand::Height),
    ("inline-size", Longhand::Width),
    ("min-block-size", Longhand::MinHeight),
    ("min-inline-size", Longhand::MinWidth),
    ("max-block-size", Longhand::MaxHeight),
    ("max-inline-size", Longhand::MaxWidth),
    ("inset-block-start", Longhand::Top),
    ("inset-block-end", Longhand::Bottom),
    ("inset-inline-start", Longhand::Left),
    ("inset-inline-end", Longhand::Right),
    ("margin-block-start", Longhand::MarginTop),
    ("margin-block-end", Longhand::MarginBottom),
    ("margin-inline-start", Longhand::MarginLeft),
    ("margin-inline-end", Longhand::MarginRight),
    ("padding-block-start", Longhand::PaddingTop),
    ("padding-block-end", Longhand::PaddingBottom),
    ("padding-inline-start", Longhand::PaddingLeft),
    ("padding-inline-end", Longhand::PaddingRight),
];

static PROPERTIES: LazyLock<FxHashMap<&'static str, Property>> = LazyLock::new(|| {
    let longhands = Longhand::ALL
        .iter()
        .map(|longhand| (longhand.name(), *longhand))
        .chain(ALIASES.iter().copied())
        .map(|(name, longhand)| (name, Property::Longhand(longhand)));
    let shorthands = Shorthand::ALL
        .iter()
        .map(|shorthand| (shorthand.name(), Property::Shorthand(*shorthand)));
    longhands.chain(shorthands).collect()
});

/// Longhand values that one declaration sets. A longhand of the property that is absent resets to
/// its initial value.
pub(crate) type Assignments = Vec<(Longhand, Value)>;

impl Property {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return PROPERTIES.get(name.to_ascii_lowercase().as_str()).copied();
        }
        PROPERTIES.get(name).copied()
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Longhand(longhand) => longhand.name(),
            Self::Shorthand(shorthand) => shorthand.name(),
        }
    }

    pub(crate) fn longhands(&self) -> &[Longhand] {
        match self {
            Self::Longhand(longhand) => std::slice::from_ref(longhand),
            Self::Shorthand(shorthand) => shorthand.longhands(),
        }
    }

    pub(crate) fn parse(self, input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
        input.parse_entirely(|input| match self {
            Self::Longhand(longhand) => Ok(vec![(longhand, longhand.parse(input, context)?)]),
            Self::Shorthand(shorthand) => shorthand.parse(input, context),
        })
    }
}
