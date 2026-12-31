use gpui::{Hsla, Rgba};
use mermaid::Look;
use ui::ActiveTheme;

/// GPUI's names for the fonts of the system start with it, and SVG does not know them.
const SYSTEM_MARK: char = '.';

pub(crate) fn look(theme: &ActiveTheme) -> Look {
    let colors = &theme.colors;
    let is_dark = theme.is_dark();
    let solid = |color: Hsla| css(colors.background.blend(color));
    let [fills, strong] = Look::series(colors.accent.h, is_dark);
    Look {
        is_dark,
        background: css(colors.background),
        surface: solid(colors.background_secondary),
        border: solid(colors.border),
        text: solid(colors.text),
        muted: solid(colors.text_muted),
        error: solid(colors.error),
        fills,
        strong,
        font_family: font_family(theme),
    }
}

fn css(color: Hsla) -> String {
    let Rgba { r, g, b, .. } = color.into();
    let [r, g, b] = [r, g, b].map(|part| (part.clamp(0., 1.) * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn font_family(theme: &ActiveTheme) -> String {
    let font = &theme.fonts.ui;
    let names = std::iter::once(font.family.as_ref())
        .chain(font.fallbacks.fallback_list().iter().map(String::as_str))
        .filter(|name| !name.starts_with(SYSTEM_MARK) && !name.contains(['\'', '"', '\\']));
    let mut families: Vec<_> = names.map(|name| format!("'{name}'")).collect();
    families.extend(["Helvetica", "Arial", "sans-serif"].map(str::to_owned));
    families.join(", ")
}
