use std::fmt;
use std::sync::Arc;

use cssparser::{Parser, match_ignore_ascii_case, serialize_string};

use crate::calc::parse_number;
use crate::diagnostic::Parse;
use crate::length::{Sign, parse_relative_length};
use crate::parse::{Context, ParseValue, unsupported};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFamilies(Arc<[FontFamily]>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontFamily {
    Named(Arc<str>),
    Generic(GenericFamily),
}

macro_rules! generic_families {
    ($($variant:ident $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum GenericFamily {
            $($variant,)*
        }

        impl GenericFamily {
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            fn from_name(name: &str) -> Option<Self> {
                match_ignore_ascii_case! { name,
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

generic_families! {
    Serif "serif",
    SansSerif "sans-serif",
    Monospace "monospace",
    Cursive "cursive",
    Fantasy "fantasy",
    SystemUi "system-ui",
    UiSerif "ui-serif",
    UiSansSerif "ui-sans-serif",
    UiMonospace "ui-monospace",
    UiRounded "ui-rounded",
}

impl FontFamilies {
    pub fn new(first: FontFamily, rest: impl IntoIterator<Item = FontFamily>) -> Self {
        Self(std::iter::once(first).chain(rest).collect())
    }

    pub fn iter(&self) -> std::slice::Iter<'_, FontFamily> {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a FontFamilies {
    type Item = &'a FontFamily;
    type IntoIter = std::slice::Iter<'a, FontFamily>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl ParseValue for FontFamilies {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        let families = input.parse_comma_separated(parse_family)?;
        Ok(Self(families.into()))
    }
}

pub(crate) fn parse_family(input: &mut Parser<'_>) -> Parse<FontFamily> {
    if let Ok(name) = input.try_parse(|input| input.expect_string_cloned()) {
        return Ok(FontFamily::Named(name.as_ref().into()));
    }
    let first = input.expect_ident_cloned()?;
    let mut name = first.to_string();
    while let Ok(word) = input.try_parse(|input| input.expect_ident_cloned()) {
        name.push(' ');
        name.push_str(&word);
    }
    Ok(match GenericFamily::from_name(&name) {
        Some(generic) => FontFamily::Generic(generic),
        None => FontFamily::Named(name.into()),
    })
}

impl fmt::Display for FontFamilies {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, family) in self.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            family.fmt(formatter)?;
        }
        Ok(())
    }
}

impl fmt::Display for FontFamily {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Generic(generic) => return formatter.write_str(generic.name()),
            Self::Named(name) => name,
        };
        let is_plain_identifier = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !name.starts_with("--")
            && GenericFamily::from_name(name).is_none();
        if is_plain_identifier {
            formatter.write_str(name)
        } else {
            serialize_string(name, formatter)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct FontWeight(f32);

impl FontWeight {
    pub const NORMAL: Self = Self(400.0);
    pub const MEDIUM: Self = Self(500.0);
    pub const SEMIBOLD: Self = Self(600.0);
    pub const BOLD: Self = Self(700.0);

    pub const fn value(self) -> f32 {
        self.0
    }
}

impl ParseValue for FontWeight {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let Ok(keyword) = input.try_parse(|input| input.expect_ident_cloned()) else {
            let weight = parse_number(input, context)?;
            if !(1.0..=1000.0).contains(&weight) {
                return unsupported();
            }
            return Ok(Self(weight));
        };
        let inherited = context.parent_font_weight;
        match_ignore_ascii_case! { &keyword,
            "normal" => Ok(Self::NORMAL),
            "bold" => Ok(Self::BOLD),
            "bolder" => {
                context.mark_contextual();
                Ok(Self(match inherited {
                    weight if weight < 350.0 => 400.0,
                    weight if weight < 550.0 => 700.0,
                    weight => weight.max(900.0),
                }))
            },
            "lighter" => {
                context.mark_contextual();
                Ok(Self(match inherited {
                    weight if weight < 550.0 => weight.min(100.0),
                    weight if weight < 750.0 => 400.0,
                    _ => 700.0,
                }))
            },
            _ => unsupported(),
        }
    }
}

impl fmt::Display for FontWeight {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Normal,
    /// A multiple of the font size of whichever element uses it.
    Number(f32),
    Px(f32),
}

impl ParseValue for LineHeight {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        if input
            .try_parse(|input| input.expect_ident_matching("normal"))
            .is_ok()
        {
            return Ok(Self::Normal);
        }
        if let Ok(number) = input.try_parse(|input| parse_number(input, context)) {
            return if number >= 0.0 {
                Ok(Self::Number(number))
            } else {
                unsupported()
            };
        }
        let length = parse_relative_length(input, context, Sign::NonNegative)?;
        let font_size_multiple = length.em + length.fixed.percent / 100.0;
        if font_size_multiple == 0.0 {
            return Ok(Self::Px(length.fixed.px));
        }
        context.mark_contextual();
        match context.font_size {
            Some(font_size) => Ok(Self::Px(length.fixed.px + font_size_multiple * font_size)),
            None if length.fixed.px == 0.0 => Ok(Self::Number(font_size_multiple)),
            None => unsupported(),
        }
    }
}

impl fmt::Display for LineHeight {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Normal => formatter.write_str("normal"),
            Self::Number(number) => number.fmt(formatter),
            Self::Px(px) => write!(formatter, "{px}px"),
        }
    }
}

pub(crate) fn parse_font_size(input: &mut Parser<'_>, context: &Context) -> Parse<f32> {
    let keyword = input.try_parse(|input| -> Parse<f32> {
        let name = input.expect_ident_cloned()?;
        let medium = context.medium_font_size;
        let parent = context.parent_font_size;
        let size = match_ignore_ascii_case! { &name,
            "xx-small" => medium * 0.6,
            "x-small" => medium * 0.75,
            "small" => medium * 8.0 / 9.0,
            "medium" => medium,
            "large" => medium * 1.2,
            "x-large" => medium * 1.5,
            "xx-large" => medium * 2.0,
            "xxx-large" => medium * 3.0,
            "smaller" => parent / 1.2,
            "larger" => parent * 1.2,
            _ => return unsupported(),
        };
        context.mark_contextual();
        Ok(size)
    });
    if keyword.is_ok() {
        return keyword;
    }
    let length = parse_relative_length(input, context, Sign::NonNegative)?;
    let parent_multiple = length.em + length.fixed.percent / 100.0;
    if parent_multiple != 0.0 {
        context.mark_contextual();
    }
    Ok(length.fixed.px + parent_multiple * context.parent_font_size)
}
