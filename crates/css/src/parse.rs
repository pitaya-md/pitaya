use std::cell::Cell;

use cssparser::{ParseError, Parser};

use crate::diagnostic::Parse;
use crate::{Color, Environment};

pub(crate) struct Context {
    /// `None` keeps `em` symbolic.
    pub(crate) font_size: Option<f32>,
    pub(crate) root_font_size: f32,
    pub(crate) parent_font_size: f32,
    pub(crate) parent_font_weight: f32,
    pub(crate) medium_font_size: f32,
    pub(crate) viewport: Option<(f32, f32)>,
    pub(crate) current_color: Option<Color>,
    contextual: Cell<bool>,
    channels: Cell<Option<Channels>>,
}

/// What the names of channels stand for in a color that starts with `from`, with the opacity last.
#[derive(Clone, Copy)]
pub(crate) struct Channels {
    pub(crate) names: [&'static str; 3],
    pub(crate) values: [f32; 3],
    pub(crate) alpha: f32,
}

impl Context {
    pub(crate) fn new(environment: &Environment) -> Self {
        Self {
            font_size: Some(environment.font_size),
            root_font_size: environment.font_size,
            parent_font_size: environment.font_size,
            parent_font_weight: 400.0,
            medium_font_size: environment.font_size,
            viewport: Some((environment.viewport_width, environment.viewport_height)),
            current_color: Some(Color::BLACK),
            contextual: Cell::new(false),
            channels: Cell::new(None),
        }
    }

    pub(crate) fn detached(environment: &Environment) -> Self {
        Self {
            font_size: None,
            current_color: None,
            ..Self::new(environment)
        }
    }

    pub(crate) fn validation() -> Self {
        Self::new(&Environment {
            viewport_width: 1.0,
            viewport_height: 1.0,
            color_scheme: crate::ColorScheme::Light,
            font_size: 16.0,
        })
    }

    pub(crate) fn mark_contextual(&self) {
        self.contextual.set(true);
    }

    pub(crate) fn with_channels<T>(&self, channels: Channels, parse: impl FnOnce() -> T) -> T {
        let around = self.channels.replace(Some(channels));
        let parsed = parse();
        self.channels.set(around);
        parsed
    }

    pub(crate) fn channel(&self, name: &str) -> Option<f32> {
        let channels = self.channels.get()?;
        if name.eq_ignore_ascii_case("alpha") {
            return Some(channels.alpha);
        }
        let mut named = channels.names.into_iter().zip(channels.values);
        let channel = named.find(|(own, _)| own.eq_ignore_ascii_case(name));
        channel.map(|(_, value)| value)
    }

    /// Whether any value parsed so far depended on this context.
    pub(crate) fn is_contextual(&self) -> bool {
        self.contextual.get()
    }
}

pub trait FromCss: Sized {
    fn from_css(source: &str, environment: &Environment) -> Option<Self>;
}

pub(crate) trait ParseValue: Sized {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self>;
}

impl<T: ParseValue> FromCss for T {
    fn from_css(source: &str, environment: &Environment) -> Option<Self> {
        let context = Context::detached(environment);
        parser(source)
            .parse_entirely(|input| T::parse(input, &context))
            .ok()
    }
}

/// A parser whose nesting is bounded, because parsing recurses once per nested block.
pub(crate) fn parser(source: &str) -> Parser<'_> {
    const MAX_NESTED_BLOCKS: u8 = 32;
    let mut parser = Parser::new(source);
    parser.set_nested_block_limit(MAX_NESTED_BLOCKS);
    parser
}

pub(crate) fn unsupported<T>() -> Parse<T> {
    Err(ParseError::unexpected_token())
}
