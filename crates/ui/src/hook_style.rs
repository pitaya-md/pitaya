use std::fmt;

use css::{FontWeight, Gradient, Keyword, Length, LineHeight, Longhand, Shadows, Value};
use gpui::{
    AbsoluteLength, Background, BorderStyle, BoxShadow, CursorStyle, DefiniteLength, Display,
    EdgesRefinement, FontFallbacks, FontStyle, Hsla, Pixels, Rgba, SharedString,
    StrikethroughStyle, StyleRefinement, TextAlign, TextOverflow, TextStyleRefinement,
    UnderlineStyle, Visibility, WhiteSpace, linear_color_stop, linear_gradient, point, px,
    relative,
};
use theme::{
    Align, Hook, HookState, HookStyle, HookStyles, LineLook, Properties, Slant, TextStyle, Tokens,
};

use crate::active_theme::InstalledFonts;

/// What a theme sets on a hook, for each state. A state holds everything that applies in it.
#[derive(Clone, Debug, Default)]
pub struct HookRefinement {
    pub rest: StyleRefinement,
    pub hover: StyleRefinement,
    pub focus: StyleRefinement,
    pub active: StyleRefinement,
    /// GPUI does not tell the colors of the gradients that are in the backgrounds.
    pub(crate) gradients: Gradients,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Gradients {
    pub rest: Option<Gradient>,
    pub hover: Option<Gradient>,
    pub focus: Option<Gradient>,
    pub active: Option<Gradient>,
}

/// A declaration of a theme that GPUI cannot draw, or not entirely.
#[derive(Clone, Debug, PartialEq)]
pub struct UnsupportedStyle {
    pub hook: Hook,
    pub property: Longhand,
    pub value: SharedString,
}

impl fmt::Display for UnsupportedStyle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "`{}: {}` has no effect on `{}`",
            self.property.name(),
            self.value,
            self.hook.name()
        )
    }
}

impl HookRefinement {
    /// Leaves out what GPUI cannot draw.
    pub fn new(style: &HookStyle, fonts: &InstalledFonts) -> Self {
        Self::with_rejected(style, fonts, &mut |_, _| {})
    }

    /// The background at rest.
    pub fn background(&self) -> Option<Background> {
        self.rest.background.as_ref()?.color()
    }

    /// The color of the background at rest, or the one in the middle of a gradient.
    pub fn background_color(&self) -> Option<Hsla> {
        match self.gradients.rest {
            Some(gradient) => Some(hsla(drawn_colors(gradient)[2])),
            None => self.background()?.as_solid(),
        }
    }

    pub(crate) fn with_rejected(
        style: &HookStyle,
        fonts: &InstalledFonts,
        reject: &mut dyn FnMut(Longhand, &Value),
    ) -> Self {
        let mut state = |state| {
            let (refinement, rejected) = refinement(style.properties(state), fonts);
            for (property, value) in rejected {
                reject(property, value);
            }
            refinement
        };
        let gradient =
            |state| Gradient::of_background(|property| style.properties(state).get(property));
        Self {
            rest: state(HookState::Rest),
            hover: state(HookState::Hover),
            focus: state(HookState::Focus),
            active: state(HookState::Active),
            gradients: Gradients {
                rest: gradient(HookState::Rest),
                hover: gradient(HookState::Hover),
                focus: gradient(HookState::Focus),
                active: gradient(HookState::Active),
            },
        }
    }
}

/// The parts of the window hold everything else, and the menus hold the themes to choose from. A
/// theme that hides one, or leaves it no room, would take away the way to another theme.
pub(crate) const fn has_to_stay(hook: Hook) -> bool {
    matches!(
        hook,
        Hook::AppShell
            | Hook::AppTitlebar
            | Hook::AppContent
            | Hook::AppSidebar
            | Hook::AppMain
            | Hook::AppRibbon
            | Hook::AppRightSidebar
            | Hook::IconButton
            | Hook::Input
            | Hook::Switch
            | Hook::CheckedSwitch
            | Hook::SwitchThumb
            | Hook::SliderTrack
            | Hook::SliderRange
            | Hook::SliderThumb
            | Hook::SettingsWindow
            | Hook::SettingsSidebar
            | Hook::SettingsSection
            | Hook::Select
            | Hook::DropdownMenu
    )
}

/// Whether the app places something inside of the hook to the pixel, so that it has no room of its
/// own to give.
pub(crate) const fn is_exact(hook: Hook) -> bool {
    matches!(
        hook,
        Hook::Switch
            | Hook::CheckedSwitch
            | Hook::SwitchThumb
            | Hook::SliderTrack
            | Hook::SliderRange
            | Hook::SliderThumb
    )
}

/// What WCAG 2 asks for large text and for parts of the interface. A theme that nobody can read the
/// settings in is as bad as one that hides them.
pub(crate) const LEAST_CONTRAST: f32 = 3.;

fn color_of(style: &HookStyle, state: HookState, property: Longhand) -> Option<css::Color> {
    match style.properties(state).get(property) {
        Some(Value::Color(color)) => Some(*color),
        _ => None,
    }
}

/// What a color that can be translucent looks like in front of `behind`.
fn over(color: css::Color, behind: css::Color) -> css::Color {
    let opaque = css::Color { alpha: 1., ..color };
    opaque.mix(behind, color.alpha * 100.)
}

pub(crate) fn is_readable(text: css::Color, ground: css::Color) -> bool {
    over(text, ground).contrast(ground) >= LEAST_CONTRAST
}

/// What is behind the text of the settings, with what the theme sets there and can be read.
pub(crate) struct SettingsGrounds<'a> {
    hooks: &'a HookStyles,
    text: css::Color,
    page: Ground,
    window: Ground,
    sidebar: Ground,
    section: Ground,
    input: css::Color,
}

/// The colors that something lies on, of which a gradient has more than one.
type Ground = Vec<css::Color>;

fn on_each(color: css::Color, behind: &[css::Color]) -> Ground {
    behind.iter().map(|behind| over(color, *behind)).collect()
}

/// What a hook looks like on `behind`, when the theme gives it a background.
fn ground_of(style: &HookStyle, state: HookState, behind: &[css::Color]) -> Option<Ground> {
    if let Some(gradient) =
        Gradient::of_background(|property| style.properties(state).get(property))
    {
        let samples = drawn_colors(gradient).into_iter();
        return Some(samples.flat_map(|color| on_each(color, behind)).collect());
    }
    let color = color_of(style, state, Longhand::BackgroundColor)?;
    Some(on_each(color, behind))
}

impl<'a> SettingsGrounds<'a> {
    pub(crate) fn new(hooks: &'a HookStyles, tokens: &Tokens) -> Self {
        let semantic = &tokens.semantic;
        let (text, page) = (semantic.text.primary, vec![semantic.bg.primary]);
        let ground = |hook, default, behind: &Ground| {
            let style = hooks.get(hook);
            style
                .and_then(|style| ground_of(style, HookState::Rest, behind))
                .filter(|ground| ground.iter().all(|ground| is_readable(text, *ground)))
                .unwrap_or_else(|| on_each(default, behind))
        };
        let window = ground(Hook::SettingsWindow, semantic.bg.primary, &page);
        let section = tokens.component.settings_group_bg;
        Self {
            hooks,
            text,
            sidebar: ground(Hook::SettingsSidebar, tokens.component.sidebar_bg, &window),
            section: ground(Hook::SettingsSection, section, &window),
            page,
            window,
            input: tokens.component.input_bg,
        }
    }

    /// What the theme sets on `hook` that leaves no contrast between a text and what is behind it.
    pub(crate) fn unreadable(
        &self,
        hook: Hook,
        style: &HookStyle,
        state: HookState,
    ) -> Vec<Longhand> {
        let behind = match hook {
            Hook::SettingsWindow => self.page.clone(),
            Hook::SettingsSidebar | Hook::SettingsSection => self.window.clone(),
            Hook::Input => [&*self.page, &*self.sidebar, &*self.section].concat(),
            _ => return Vec::new(),
        };
        let default = || match hook {
            Hook::SettingsWindow => self.page.clone(),
            Hook::SettingsSidebar => self.sidebar.clone(),
            Hook::SettingsSection => self.section.clone(),
            _ => on_each(self.input, &behind),
        };
        let gradient = Gradient::of_background(|property| style.properties(state).get(property));
        let background = ground_of(style, state, &behind);
        let has_background = background.is_some();
        let accepted =
            background.filter(|ground| ground.iter().all(|color| is_readable(self.text, *color)));

        let mut unreadable = Vec::new();
        if has_background && accepted.is_none() {
            unreadable.push(match gradient {
                Some(_) => Longhand::BackgroundImage,
                None => Longhand::BackgroundColor,
            });
        }
        let is_opaque = accepted.is_some()
            && match gradient {
                Some(gradient) => gradient.samples().iter().all(|color| color.alpha >= 1.),
                None => color_of(style, state, Longhand::BackgroundColor)
                    .is_some_and(|color| color.alpha >= 1.),
            };
        // GPUI also draws a shadow behind what is translucent, and one inside covers the background.
        if let Some(Value::Shadows(list)) = style.properties(state).get(Longhand::BoxShadow)
            && (!is_opaque || shadows(list).iter().any(|shadow| shadow.inset))
        {
            unreadable.push(Longhand::BoxShadow);
        }
        if let Some(color) = color_of(style, state, Longhand::Color) {
            let mut grounds = accepted.unwrap_or_else(default);
            if hook == Hook::SettingsWindow {
                grounds.extend(self.grounds_in_the_color_of_the_window());
            }
            if !grounds.iter().all(|ground| is_readable(color, *ground)) {
                unreadable.push(Longhand::Color);
            }
        }
        unreadable
    }

    /// The parts of the window whose text has no color of its own.
    fn grounds_in_the_color_of_the_window(&self) -> impl Iterator<Item = css::Color> {
        let parts = [
            (Hook::SettingsSidebar, &self.sidebar),
            (Hook::SettingsSection, &self.section),
        ];
        let without_color = parts.into_iter().filter(|(hook, ground)| {
            let style = self.hooks.get(*hook);
            let own = style.and_then(|style| color_of(style, HookState::Rest, Longhand::Color));
            !own.is_some_and(|color| ground.iter().all(|ground| is_readable(color, *ground)))
        });
        without_color.flat_map(|(_, ground)| ground.iter().copied())
    }
}

/// Whether the app ignores `property` on `hook`, because it can take the hook out of reach.
pub(crate) const fn can_lock_out(hook: Hook, property: Longhand) -> bool {
    let is_padding = matches!(
        property,
        Longhand::PaddingTop
            | Longhand::PaddingRight
            | Longhand::PaddingBottom
            | Longhand::PaddingLeft
    );
    is_exact(hook) && is_padding
        || has_to_stay(hook)
            && matches!(
                property,
                Longhand::Display
                    | Longhand::Visibility
                    | Longhand::Opacity
                    | Longhand::Width
                    | Longhand::Height
                    | Longhand::MinWidth
                    | Longhand::MinHeight
                    | Longhand::MaxWidth
                    | Longhand::MaxHeight
                    | Longhand::MarginTop
                    | Longhand::MarginRight
                    | Longhand::MarginBottom
                    | Longhand::MarginLeft
            )
}

impl HookRefinement {
    /// Without what [`can_lock_out`] names, and with room left for what is inside.
    pub(crate) fn within_reach(self) -> Self {
        let within_reach = |style: StyleRefinement| StyleRefinement {
            display: None,
            visibility: None,
            opacity: None,
            size: Default::default(),
            min_size: Default::default(),
            max_size: Default::default(),
            margin: Default::default(),
            padding: each_side(style.padding, at_most_padding),
            border_widths: each_side(style.border_widths, at_most_border),
            ..style
        };
        Self {
            rest: within_reach(self.rest),
            hover: within_reach(self.hover),
            focus: within_reach(self.focus),
            active: within_reach(self.active),
            gradients: self.gradients,
        }
    }
}

impl HookRefinement {
    pub(crate) fn without_padding(mut self) -> Self {
        let states = [
            &mut self.rest,
            &mut self.hover,
            &mut self.focus,
            &mut self.active,
        ];
        for style in states {
            style.padding = Default::default();
        }
        self
    }

    /// Without `property`, which is one that [`SettingsGrounds::unreadable`] names.
    pub(crate) fn without(mut self, property: Longhand, state: HookState) -> Self {
        let gradients = &mut self.gradients;
        let (style, gradient) = match state {
            HookState::Rest => (&mut self.rest, &mut gradients.rest),
            HookState::Hover => (&mut self.hover, &mut gradients.hover),
            HookState::Focus => (&mut self.focus, &mut gradients.focus),
            HookState::Active => (&mut self.active, &mut gradients.active),
        };
        match property {
            Longhand::BackgroundColor | Longhand::BackgroundImage => {
                (style.background, *gradient) = (None, None);
            }
            Longhand::BoxShadow => style.box_shadow = None,
            _ => style.text.color = None,
        }
        self
    }
}

const MOST_PADDING: Pixels = px(48.0);
const MOST_BORDER: Pixels = px(12.0);

fn each_side<T>(sides: EdgesRefinement<T>, change: impl Fn(T) -> T) -> EdgesRefinement<T>
where
    T: Clone + std::fmt::Debug + Default + PartialEq,
{
    EdgesRefinement {
        top: sides.top.map(&change),
        right: sides.right.map(&change),
        bottom: sides.bottom.map(&change),
        left: sides.left.map(&change),
    }
}

fn at_most_padding(padding: DefiniteLength) -> DefiniteLength {
    match padding {
        DefiniteLength::Absolute(AbsoluteLength::Pixels(length)) => length.min(MOST_PADDING).into(),
        _ => MOST_PADDING.into(),
    }
}

fn at_most_border(width: AbsoluteLength) -> AbsoluteLength {
    match width {
        AbsoluteLength::Pixels(width) => width.min(MOST_BORDER).into(),
        AbsoluteLength::Rems(_) => MOST_BORDER.into(),
    }
}

type Rejected<'a> = Vec<(Longhand, &'a Value)>;

fn refinement<'a>(
    properties: &'a Properties,
    fonts: &InstalledFonts,
) -> (StyleRefinement, Rejected<'a>) {
    let mut style = StyleRefinement::default();
    let mut text = TextStyle::default();
    let mut rejected = Vec::new();
    for (property, value) in properties.iter() {
        let is_drawn = match TextStyle::reads(property) {
            true => text.set(property, value, fonts),
            false => apply(&mut style, property, value),
        };
        if is_drawn.is_none() {
            rejected.push((property, value));
        }
    }
    apply_background_image(&mut style, properties, &mut rejected);
    apply_borders(&mut style, properties, &mut rejected);
    rejected.extend(text.set_lines(properties));
    style.text = text_refinement(&text);
    (style, rejected)
}

/// Returns `None` for what GPUI has no equivalent of.
fn apply(style: &mut StyleRefinement, property: Longhand, value: &Value) -> Option<()> {
    match property {
        Longhand::BackgroundColor => {
            style.background = Some(match value {
                Value::Initial => gpui::transparent_black().into(),
                value => color(value)?.into(),
            });
        }
        Longhand::BackgroundImage | Longhand::BackgroundSize | Longhand::BackgroundClip => {}
        Longhand::Opacity => {
            style.opacity = Some(match value {
                Value::Number(opacity) => *opacity,
                Value::Initial => 1.0,
                _ => return None,
            });
        }
        Longhand::BoxShadow => {
            style.box_shadow = Some(match value {
                Value::Shadows(list) => shadows(list),
                Value::Initial => Vec::new(),
                _ => return None,
            });
        }

        Longhand::LetterSpacing
        | Longhand::WordSpacing
        | Longhand::TextIndent
        | Longhand::TextTransform => return is_default(value).then_some(()),

        Longhand::Cursor => style.mouse_cursor = Some(cursor(value)?),
        Longhand::Visibility => {
            style.visibility = Some(match value {
                Value::Keyword(Keyword::Visible) | Value::Initial => Visibility::Visible,
                Value::Keyword(Keyword::Hidden | Keyword::Collapse) => Visibility::Hidden,
                _ => return None,
            });
        }
        Longhand::Display => match value {
            Value::Keyword(Keyword::None) => style.display = Some(Display::None),
            _ => return None,
        },

        Longhand::BorderTopLeftRadius => style.corner_radii.top_left = Some(radius(value)?),
        Longhand::BorderTopRightRadius => style.corner_radii.top_right = Some(radius(value)?),
        Longhand::BorderBottomRightRadius => style.corner_radii.bottom_right = Some(radius(value)?),
        Longhand::BorderBottomLeftRadius => style.corner_radii.bottom_left = Some(radius(value)?),

        Longhand::PaddingTop => style.padding.top = Some(definite(value)?),
        Longhand::PaddingRight => style.padding.right = Some(definite(value)?),
        Longhand::PaddingBottom => style.padding.bottom = Some(definite(value)?),
        Longhand::PaddingLeft => style.padding.left = Some(definite(value)?),
        Longhand::MarginTop => style.margin.top = Some(length(value)?),
        Longhand::MarginRight => style.margin.right = Some(length(value)?),
        Longhand::MarginBottom => style.margin.bottom = Some(length(value)?),
        Longhand::MarginLeft => style.margin.left = Some(length(value)?),
        Longhand::Width => style.size.width = Some(length(value)?),
        Longhand::Height => style.size.height = Some(length(value)?),
        Longhand::MinWidth => style.min_size.width = Some(length(value)?),
        Longhand::MinHeight => style.min_size.height = Some(length(value)?),
        Longhand::MaxWidth => style.max_size.width = Some(length(value)?),
        Longhand::MaxHeight => style.max_size.height = Some(length(value)?),
        Longhand::RowGap => style.gap.height = Some(definite(value)?),
        Longhand::ColumnGap => style.gap.width = Some(definite(value)?),

        Longhand::BorderTopWidth
        | Longhand::BorderRightWidth
        | Longhand::BorderBottomWidth
        | Longhand::BorderLeftWidth
        | Longhand::BorderTopStyle
        | Longhand::BorderRightStyle
        | Longhand::BorderBottomStyle
        | Longhand::BorderLeftStyle
        | Longhand::BorderTopColor
        | Longhand::BorderRightColor
        | Longhand::BorderBottomColor
        | Longhand::BorderLeftColor
        | Longhand::TextDecorationLine
        | Longhand::TextDecorationStyle
        | Longhand::TextDecorationColor => {}

        _ => return is_default(value).then_some(()),
    }
    Some(())
}

/// As GPUI draws it.
pub fn gradient_fill(gradient: Gradient) -> Background {
    let stop = |stop: css::GradientStop| linear_color_stop(hsla(stop.color), stop.position);
    linear_gradient(gradient.angle, stop(gradient.from), stop(gradient.to))
}

/// The colors along a gradient as GPUI draws it, with both ends. Its renderer for Linux takes sRGB
/// for linear light while it mixes, so that what is between the ends is darker there than CSS says.
pub(crate) fn drawn_colors(gradient: Gradient) -> [css::Color; 5] {
    if !cfg!(target_os = "linux") {
        return gradient.samples();
    }
    let encode = |channel: f32| match channel <= 0.0031308 {
        true => channel * 12.92,
        false => 1.055 * channel.powf(1. / 2.4) - 0.055,
    };
    let decode = |channel: f32| match channel <= 0.04045 {
        true => channel / 12.92,
        false => ((channel + 0.055) / 1.055).powf(2.4),
    };
    let samples = gradient.map(|color| each_channel(color, encode)).samples();
    samples.map(|color| each_channel(color, decode))
}

fn each_channel(color: css::Color, change: impl Fn(f32) -> f32) -> css::Color {
    css::Color {
        red: change(color.red),
        green: change(color.green),
        blue: change(color.blue),
        alpha: color.alpha,
    }
}

fn apply_background_image<'a>(
    style: &mut StyleRefinement,
    properties: &'a Properties,
    rejected: &mut Rejected<'a>,
) {
    if let Some(gradient) = Gradient::of_background(|property| properties.get(property)) {
        style.background = Some(gradient_fill(gradient).into());
    } else if let Some(value @ Value::Gradient(_)) = properties.get(Longhand::BackgroundImage) {
        rejected.push((Longhand::BackgroundImage, value));
    }
}

struct Side {
    width: Longhand,
    style: Longhand,
    color: Longhand,
}

const SIDES: [Side; 4] = [
    Side {
        width: Longhand::BorderTopWidth,
        style: Longhand::BorderTopStyle,
        color: Longhand::BorderTopColor,
    },
    Side {
        width: Longhand::BorderRightWidth,
        style: Longhand::BorderRightStyle,
        color: Longhand::BorderRightColor,
    },
    Side {
        width: Longhand::BorderBottomWidth,
        style: Longhand::BorderBottomStyle,
        color: Longhand::BorderBottomColor,
    },
    Side {
        width: Longhand::BorderLeftWidth,
        style: Longhand::BorderLeftStyle,
        color: Longhand::BorderLeftColor,
    },
];

/// The initial value of `border-width`, which is `medium`.
const MEDIUM_BORDER: Pixels = px(3.0);

/// GPUI draws all sides in one color and style, so the first side that shows decides.
fn apply_borders<'a>(
    style: &mut StyleRefinement,
    properties: &'a Properties,
    rejected: &mut Rejected<'a>,
) {
    let mut drawn_color = None;
    let mut drawn_style = None;
    let mut widths = [None; 4];
    for (side, width) in SIDES.iter().zip(&mut widths) {
        let line = properties.get(side.style);
        let is_hidden = matches!(
            line,
            Some(Value::Initial | Value::Keyword(Keyword::None | Keyword::Hidden))
        );
        *width = match properties.get(side.width) {
            _ if is_hidden => Some(px(0.0)),
            Some(Value::Length(length)) => Some(px(length.px)),
            Some(_) => Some(MEDIUM_BORDER),
            None => None,
        };
        if *width == Some(px(0.0)) {
            continue;
        }
        if let Some(value) = line {
            let border_style = match value {
                Value::Keyword(Keyword::Dashed) => BorderStyle::Dashed,
                _ => BorderStyle::Solid,
            };
            let is_exact = matches!(value, Value::Keyword(Keyword::Solid | Keyword::Dashed));
            if !is_exact || *drawn_style.get_or_insert(border_style) != border_style {
                rejected.push((side.style, value));
            }
        }
        if let Some(value) = properties.get(side.color)
            && let Some(color) = color(value)
            && *drawn_color.get_or_insert(color) != color
        {
            rejected.push((side.color, value));
        }
    }
    let [top, right, bottom, left] = widths.map(|width| width.map(AbsoluteLength::from));
    style.border_widths.top = top;
    style.border_widths.right = right;
    style.border_widths.bottom = bottom;
    style.border_widths.left = left;
    style.border_color = drawn_color;
    style.border_style = drawn_style;
}

/// The text as GPUI draws it.
pub fn text_refinement(text: &TextStyle) -> TextStyleRefinement {
    TextStyleRefinement {
        color: text.color.map(hsla),
        background_color: text.background_color.map(hsla),
        font_family: text.family.clone().map(SharedString::new),
        font_fallbacks: text.fallbacks.clone().map(FontFallbacks),
        font_size: text.size.map(|size| px(size).into()),
        font_weight: text.weight.map(gpui::FontWeight),
        font_style: text.slant.map(|slant| match slant {
            Slant::Upright => FontStyle::Normal,
            Slant::Italic => FontStyle::Italic,
            Slant::Oblique => FontStyle::Oblique,
        }),
        line_height: text.line_height.map(line_height),
        underline: text.underline.map(underline),
        strikethrough: text.strikethrough.map(|line| StrikethroughStyle {
            thickness: px(line.thickness),
            color: line.color.map(hsla),
        }),
        text_align: text.align.map(|align| match align {
            Align::Left => TextAlign::Left,
            Align::Center => TextAlign::Center,
            Align::Right => TextAlign::Right,
        }),
        white_space: text.wraps.map(|wraps| match wraps {
            true => WhiteSpace::Normal,
            false => WhiteSpace::Nowrap,
        }),
        text_overflow: text.is_cut.then(|| TextOverflow::Truncate("…".into())),
        ..TextStyleRefinement::default()
    }
}

pub fn underline(line: LineLook) -> UnderlineStyle {
    UnderlineStyle {
        thickness: px(line.thickness),
        color: line.color.map(hsla),
        wavy: line.is_wavy,
    }
}

/// The color as GPUI draws it.
pub fn hsla(color: css::Color) -> Hsla {
    Rgba {
        r: color.red,
        g: color.green,
        b: color.blue,
        a: color.alpha,
    }
    .into()
}

pub(crate) fn shadows(list: &Shadows) -> Vec<BoxShadow> {
    list.iter()
        .map(|shadow| BoxShadow {
            color: hsla(shadow.color),
            offset: point(px(shadow.offset_x), px(shadow.offset_y)),
            blur_radius: px(shadow.blur),
            spread_radius: px(shadow.spread),
            inset: shadow.inset,
        })
        .collect()
}

pub(crate) fn font_weight(weight: FontWeight) -> gpui::FontWeight {
    gpui::FontWeight(weight.value())
}

/// Browsers use about this multiple of the font size for `normal`.
const NORMAL_LINE_HEIGHT: f32 = 1.2;

pub fn line_height(height: LineHeight) -> DefiniteLength {
    match height {
        LineHeight::Normal => relative(NORMAL_LINE_HEIGHT),
        LineHeight::Number(multiple) => relative(multiple),
        LineHeight::Px(height) => px(height).into(),
    }
}

fn color(value: &Value) -> Option<Hsla> {
    match value {
        Value::Color(color) => Some(hsla(*color)),
        _ => None,
    }
}

fn is_default(value: &Value) -> bool {
    match value {
        Value::Initial => true,
        Value::Keyword(keyword) => {
            matches!(keyword, Keyword::None | Keyword::Normal | Keyword::Auto)
        }
        Value::Length(length) => *length == Length::default(),
        _ => false,
    }
}

fn definite(value: &Value) -> Option<DefiniteLength> {
    match value {
        Value::Length(Length {
            px: pixels,
            percent,
        }) if *percent == 0.0 => Some(px(*pixels).into()),
        Value::Length(Length { px: 0.0, percent }) => Some(relative(percent / 100.0)),
        Value::Initial => Some(px(0.0).into()),
        _ => None,
    }
}

fn length(value: &Value) -> Option<gpui::Length> {
    match value {
        Value::Keyword(Keyword::Auto | Keyword::None) => Some(gpui::Length::Auto),
        value => definite(value).map(gpui::Length::from),
    }
}

fn absolute(value: &Value) -> Option<AbsoluteLength> {
    match definite(value)? {
        DefiniteLength::Absolute(length) => Some(length),
        DefiniteLength::Fraction(_) => None,
    }
}

/// Half of any side is as round as a corner gets, which GPUI spells as a very large radius.
fn radius(value: &Value) -> Option<AbsoluteLength> {
    match value {
        Value::Length(length) if length.percent >= 50.0 => Some(px(9999.0).into()),
        value => absolute(value),
    }
}

fn cursor(value: &Value) -> Option<CursorStyle> {
    let Value::Keyword(keyword) = value else {
        return None;
    };
    Some(match keyword {
        Keyword::Auto | Keyword::Default => CursorStyle::Arrow,
        Keyword::Pointer => CursorStyle::PointingHand,
        Keyword::Text => CursorStyle::IBeam,
        Keyword::Grab | Keyword::Move => CursorStyle::OpenHand,
        Keyword::Grabbing => CursorStyle::ClosedHand,
        Keyword::NotAllowed => CursorStyle::OperationNotAllowed,
        Keyword::Crosshair => CursorStyle::Crosshair,
        Keyword::Copy => CursorStyle::DragCopy,
        Keyword::Alias => CursorStyle::DragLink,
        Keyword::ColResize => CursorStyle::ResizeColumn,
        Keyword::RowResize => CursorStyle::ResizeRow,
        Keyword::EwResize => CursorStyle::ResizeLeftRight,
        Keyword::NsResize => CursorStyle::ResizeUpDown,
        _ => return None,
    })
}
