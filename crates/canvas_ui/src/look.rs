use gpui::{App, Hsla, Rgba};
use json_canvas::{Color, Preset};
use language::Language;
use ui::ThemeContext;

/// The color of a card, a group or an arrow. The ready ones are those that a tag can have.
pub(crate) fn color(color: Option<Color>) -> Option<Hsla> {
    let name = match color? {
        Color::Rgb([r, g, b]) => {
            let part = |part: u8| f32::from(part) / 255.;
            let color = Rgba {
                r: part(r),
                g: part(g),
                b: part(b),
                a: 1.,
            };
            return Some(color.into());
        }
        Color::Preset(Preset::Red) => "Red",
        Color::Preset(Preset::Orange) => "Orange",
        Color::Preset(Preset::Yellow) => "Yellow",
        Color::Preset(Preset::Green) => "Green",
        Color::Preset(Preset::Cyan) => "Teal",
        Color::Preset(Preset::Purple) => "Purple",
    };
    let (_, code) = tags::COLORS
        .iter()
        .find(|(known, _)| known.in_language(Language::English) == name)?;
    Rgba::try_from(*code).ok().map(Hsla::from)
}

/// The edge and the ground of a card.
pub(crate) fn card(chosen: Option<Color>, cx: &App) -> (Hsla, Hsla) {
    let colors = &cx.theme().colors;
    match color(chosen) {
        Some(color) => (color, colors.background_elevated.blend(color.opacity(0.08))),
        None => (colors.border_strong, colors.background_elevated),
    }
}
