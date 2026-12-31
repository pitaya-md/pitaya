use std::sync::Arc;

use css::{Color, FontFamilies, Gradient, Keyword, Length, LineHeight, Longhand, Value};

use crate::Properties;

/// Answers which fonts of the device a theme's list stands for.
pub trait FontFinder {
    fn find(&self, families: &FontFamilies) -> FoundFont;
}

/// The first family of a list that the device has, and those to look in for missing glyphs.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundFont {
    pub family: Arc<str>,
    pub fallbacks: Arc<Vec<String>>,
}

/// What a theme sets on text. What it leaves out stays as it is around the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub color: Option<Color>,
    pub background_color: Option<Color>,
    pub family: Option<Arc<str>>,
    pub fallbacks: Option<Arc<Vec<String>>>,
    pub size: Option<f32>,
    pub weight: Option<f32>,
    pub slant: Option<Slant>,
    pub line_height: Option<LineHeight>,
    pub underline: Option<LineLook>,
    pub strikethrough: Option<LineLook>,
    pub align: Option<Align>,
    pub wraps: Option<bool>,
    /// Whether text that has no room ends in an ellipsis.
    pub is_cut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slant {
    Upright,
    Italic,
    Oblique,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A line under text or through it. One without thickness takes away what is there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineLook {
    pub thickness: f32,
    /// The color of the text when it has none.
    pub color: Option<Color>,
    pub is_wavy: bool,
}

impl LineLook {
    pub const THIN: Self = Self {
        thickness: 1.,
        color: None,
        is_wavy: false,
    };
}

/// A declaration that cannot be drawn, or not entirely.
pub type Undrawn<'a> = (Longhand, &'a Value);

impl TextStyle {
    pub fn new(properties: &Properties, fonts: &dyn FontFinder) -> Self {
        let mut style = Self::default();
        for (property, value) in properties.iter() {
            style.set(property, value, fonts);
        }
        style.set_lines(properties);
        let behind = properties.get(Longhand::BackgroundColor);
        let has_gradient = Gradient::of_background(|property| properties.get(property)).is_some();
        style.background_color = match behind {
            Some(Value::Color(color)) => Some(*color),
            Some(Value::Initial) if !has_gradient => Some(Color::TRANSPARENT),
            _ => None,
        };
        style
    }

    /// Whether [`set`](Self::set) reads this property.
    pub const fn reads(property: Longhand) -> bool {
        matches!(
            property,
            Longhand::Color
                | Longhand::FontFamily
                | Longhand::FontSize
                | Longhand::FontWeight
                | Longhand::FontStyle
                | Longhand::LineHeight
                | Longhand::TextAlign
                | Longhand::WhiteSpace
                | Longhand::TextWrap
                | Longhand::TextOverflow
        )
    }

    /// Returns `None` for a value that cannot be drawn.
    pub fn set(&mut self, property: Longhand, value: &Value, fonts: &dyn FontFinder) -> Option<()> {
        match (property, value) {
            (Longhand::Color, Value::Color(color)) => self.color = Some(*color),
            (Longhand::FontFamily, Value::FontFamilies(families)) => {
                let font = fonts.find(families);
                self.family = Some(font.family);
                self.fallbacks = Some(font.fallbacks);
            }
            (Longhand::FontSize, Value::Length(Length { px, percent: 0. })) => {
                self.size = Some(*px);
            }
            (Longhand::FontWeight, Value::FontWeight(weight)) => self.weight = Some(weight.value()),
            (Longhand::FontStyle, value) => {
                self.slant = Some(match value {
                    Value::Keyword(Keyword::Italic) => Slant::Italic,
                    Value::Keyword(Keyword::Oblique) => Slant::Oblique,
                    Value::Keyword(Keyword::Normal) | Value::Initial => Slant::Upright,
                    _ => return None,
                });
            }
            (Longhand::LineHeight, Value::LineHeight(height)) => self.line_height = Some(*height),
            (Longhand::TextAlign, value) => {
                self.align = Some(match value {
                    Value::Keyword(Keyword::Start | Keyword::Left) | Value::Initial => Align::Left,
                    Value::Keyword(Keyword::Center) => Align::Center,
                    Value::Keyword(Keyword::End | Keyword::Right) => Align::Right,
                    _ => return None,
                });
            }
            (Longhand::WhiteSpace | Longhand::TextWrap, value) => {
                self.wraps = Some(match value {
                    Value::Keyword(Keyword::Nowrap) => false,
                    Value::Keyword(Keyword::Normal | Keyword::Wrap) | Value::Initial => true,
                    _ => return None,
                });
            }
            (Longhand::TextOverflow, value) => {
                self.is_cut = match value {
                    Value::Keyword(Keyword::Ellipsis) => true,
                    Value::Keyword(Keyword::Clip) | Value::Initial => false,
                    _ => return None,
                };
            }
            _ => return None,
        }
        Some(())
    }

    /// Reads the line under the text or through it, which several properties describe together.
    pub fn set_lines<'a>(&mut self, properties: &'a Properties) -> Vec<Undrawn<'a>> {
        let mut undrawn = Vec::new();
        let Some(line) = properties.get(Longhand::TextDecorationLine) else {
            return undrawn;
        };
        let color = match properties.get(Longhand::TextDecorationColor) {
            Some(Value::Color(color)) => Some(*color),
            _ => None,
        };
        let look = properties.get(Longhand::TextDecorationStyle);
        let is_wavy = look == Some(&Value::Keyword(Keyword::Wavy));
        if let Some(value) = look
            && !is_wavy
            && !matches!(value, Value::Keyword(Keyword::Solid) | Value::Initial)
        {
            undrawn.push((Longhand::TextDecorationStyle, value));
        }
        let look = LineLook {
            color,
            ..LineLook::THIN
        };
        match line {
            Value::Keyword(Keyword::Underline) => {
                self.underline = Some(LineLook { is_wavy, ..look });
            }
            Value::Keyword(Keyword::LineThrough) => self.strikethrough = Some(look),
            Value::Keyword(Keyword::None) | Value::Initial => {
                self.underline = Some(LineLook::default());
                self.strikethrough = Some(LineLook::default());
            }
            value => undrawn.push((Longhand::TextDecorationLine, value)),
        }
        undrawn
    }

    /// Puts what `over` sets in place of what is here.
    pub fn refine(&mut self, over: &Self) {
        fn put<T: Clone>(target: &mut Option<T>, over: &Option<T>) {
            if over.is_some() {
                target.clone_from(over);
            }
        }
        put(&mut self.color, &over.color);
        put(&mut self.background_color, &over.background_color);
        put(&mut self.family, &over.family);
        put(&mut self.fallbacks, &over.fallbacks);
        put(&mut self.size, &over.size);
        put(&mut self.weight, &over.weight);
        put(&mut self.slant, &over.slant);
        put(&mut self.line_height, &over.line_height);
        put(&mut self.underline, &over.underline);
        put(&mut self.strikethrough, &over.strikethrough);
        put(&mut self.align, &over.align);
        put(&mut self.wraps, &over.wraps);
        self.is_cut |= over.is_cut;
    }

    pub fn colored(color: Color) -> Self {
        Self {
            color: Some(color),
            ..Self::default()
        }
    }

    pub fn without_background(self) -> Self {
        Self {
            background_color: None,
            ..self
        }
    }
}
