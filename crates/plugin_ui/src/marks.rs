//! The look that a plugin gives to a text, for the editor.

use editor::MarkStyle;
use gpui::{FontStyle, FontWeight, StrikethroughStyle, UnderlineStyle, px};
use theme::TextLook;
use ui::hsla;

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
