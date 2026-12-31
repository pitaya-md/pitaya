use crate::page::Callout;
use css::{Color, ColorScheme, FontFamilies};
use theme::Theme;

/// Lengths are in points, and a pixel of `page.css` is 0.75 of them.
pub(crate) const PIXEL: f32 = 0.75;

pub(crate) const PAGE_WIDTH: f32 = 595.28;
pub(crate) const PAGE_HEIGHT: f32 = 841.89;
/// 18 mm.
pub(crate) const MARGIN: f32 = 51.02;
pub(crate) const BODY_WIDTH: f32 = PAGE_WIDTH - 2. * MARGIN;
pub(crate) const BODY_HEIGHT: f32 = PAGE_HEIGHT - 2. * MARGIN;

pub(crate) const TEXT_SIZE: f32 = 16. * PIXEL;
pub(crate) const LINE_HEIGHT: f32 = 1.6;
pub(crate) const HEADING_LINE_HEIGHT: f32 = 1.3;

/// The parts of the light theme that a page uses, as `page.css` does.
pub(crate) struct Look {
    pub theme: &'static Theme,
    pub text_fonts: String,
    pub code_fonts: String,
    /// The text fonts of Linux have some emoji without colors, so the emoji font goes first.
    pub emoji_fonts: String,
}

impl Look {
    pub fn new() -> Self {
        let theme = Theme::builtin(ColorScheme::Light);
        let names = |families: &FontFamilies| families.to_string();
        let text_fonts = names(&theme.tokens.fonts.editor);
        Self {
            emoji_fonts: format!("emoji, {text_fonts}"),
            text_fonts,
            code_fonts: names(&theme.tokens.fonts.mono),
            theme,
        }
    }

    /// The color of the words and of the ground of a callout.
    pub fn callout(&self, callout: &Callout) -> (Color, Color) {
        let tokens = &self.theme.tokens;
        let (color, ground) = match tokens.markdown.callouts.get(callout.family) {
            Some(callout) => (callout.color, callout.background_color),
            None => (tokens.semantic.text.primary, tokens.semantic.bg.code),
        };
        (
            callout.color.unwrap_or(color),
            callout.background_color.unwrap_or(ground),
        )
    }
}
