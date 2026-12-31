use css::{Color, Gradient, Keyword, Longhand, RelativeLength, Value};
use theme::{FontFinder, Hook, HookState, LineLook, Properties, TextStyle, Theme};

use crate::boxes::{Fill, LeadingBar, LineStyle};

/// What changes while the pointer is on the text of a mark. None of it moves the text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkHover {
    pub color: Option<Color>,
    pub background: Option<Color>,
    pub underline: Option<LineLook>,
}

/// Reads what a community theme sets on the hooks of a note.
pub(crate) struct Hooks<'a> {
    pub theme: &'a Theme,
    pub fonts: &'a dyn FontFinder,
}

impl Hooks<'_> {
    fn properties(&self, hook: Hook) -> Option<&Properties> {
        Some(self.theme.hooks.get(hook)?.properties(HookState::Rest))
    }

    pub fn text(&self, hook: Hook) -> TextStyle {
        self.properties(hook)
            .map(|properties| TextStyle::new(properties, self.fonts))
            .unwrap_or_default()
    }

    pub fn gradient(&self, hook: Hook) -> Option<Gradient> {
        let properties = self.properties(hook)?;
        let gradient = Gradient::of_background(|property| properties.get(property))?;
        hook.shows_gradient(&gradient).then_some(gradient)
    }

    /// What changes on a hook while the pointer is on it.
    pub fn hover(&self, hook: Hook) -> Option<MarkHover> {
        let text = TextStyle::new(self.theme.hooks.get(hook)?.hover()?, self.fonts);
        Some(MarkHover {
            color: text.color,
            background: text.background_color,
            underline: text.underline,
        })
    }

    /// The text of a hook without what it has from `around`, which the text it is in may override.
    pub fn text_within(&self, hook: Hook, around: Hook) -> TextStyle {
        fn own<T: PartialEq>(own: Option<T>, around: &Option<T>) -> Option<T> {
            own.filter(|own| Some(own) != around.as_ref())
        }
        let (text, around) = (self.text(hook), self.text(around));
        TextStyle {
            color: own(text.color, &around.color),
            family: own(text.family, &around.family),
            fallbacks: own(text.fallbacks, &around.fallbacks),
            size: own(text.size, &around.size),
            weight: own(text.weight, &around.weight),
            slant: own(text.slant, &around.slant),
            line_height: own(text.line_height, &around.line_height),
            ..text
        }
    }

    /// Applies the text and the box that a hook asks for. The background belongs to the box.
    pub fn refine_line(&self, hook: Hook, style: &mut LineStyle) {
        let primary = self.theme.tokens.semantic.text.primary;
        self.refine_box(hook, style, style.text.color.unwrap_or(primary));
    }

    /// As [`refine_line`](Self::refine_line), where `current` is what `currentcolor` stands for
    /// when the hook has no color of its own.
    pub fn refine_box(&self, hook: Hook, style: &mut LineStyle, current: Color) {
        let text = self.text(hook);
        let gradient = self.gradient(hook).map(Fill::Gradient);
        if let Some(background) = gradient.or(text.background_color.map(Fill::Color)) {
            style.background = Some(background);
        }
        style.text.refine(&text.without_background());
        let (padding, corners) = (&mut style.padding, &mut style.corners);
        let lengths = [
            (Longhand::PaddingTop, &mut padding.top),
            (Longhand::PaddingRight, &mut padding.right),
            (Longhand::PaddingBottom, &mut padding.bottom),
            (Longhand::PaddingLeft, &mut padding.left),
            (Longhand::BorderTopLeftRadius, &mut corners.top_left),
            (Longhand::BorderTopRightRadius, &mut corners.top_right),
            (Longhand::BorderBottomRightRadius, &mut corners.bottom_right),
            (Longhand::BorderBottomLeftRadius, &mut corners.bottom_left),
        ];
        for (property, target) in lengths {
            if let Some(value) = self.length(hook, property) {
                *target = value;
            }
        }
        if let Some(bar) = self.leading_bar(hook, current) {
            style.leading_bar = bar;
        }
    }

    /// A length that can be a part of `whole`.
    pub fn length_of(&self, hook: Hook, property: Longhand, whole: f32) -> Option<f32> {
        match self.properties(hook)?.get(property)? {
            Value::Length(length) => Some(length.px + whole * (length.percent / 100.)),
            Value::Initial => Some(0.),
            _ => None,
        }
    }

    pub fn length(&self, hook: Hook, property: Longhand) -> Option<f32> {
        match self.properties(hook)?.get(property)? {
            Value::Length(length) if length.percent == 0. => Some(length.px),
            Value::Initial => Some(0.),
            _ => None,
        }
    }

    pub fn color(&self, hook: Hook, property: Longhand) -> Option<Color> {
        match self.properties(hook)?.get(property)? {
            Value::Color(color) => Some(*color),
            _ => None,
        }
    }

    /// A color while the pointer is on the hook, if anything is different then.
    pub fn hover_color(&self, hook: Hook, property: Longhand) -> Option<Color> {
        match self.theme.hooks.get(hook)?.hover()?.get(property)? {
            Value::Color(color) => Some(*color),
            _ => None,
        }
    }

    /// The left border of a hook: `Some(None)` when the theme takes the bar away.
    fn leading_bar(&self, hook: Hook, current: Color) -> Option<Option<LeadingBar>> {
        match self.properties(hook)?.get(Longhand::BorderLeftStyle)? {
            Value::Initial | Value::Keyword(Keyword::None | Keyword::Hidden) => Some(None),
            _ => Some(Some(LeadingBar {
                width: self.length(hook, Longhand::BorderLeftWidth)?,
                color: match self.properties(hook)?.get(Longhand::BorderLeftColor)? {
                    Value::Color(color) => *color,
                    Value::CurrentColor => current,
                    _ => return None,
                },
            })),
        }
    }
}

/// Percentages refer to the font size, the only size known before layout.
pub fn pixels(length: RelativeLength, font_size: f32) -> f32 {
    let length = length.resolve(font_size);
    length.px + font_size * (length.percent / 100.)
}
