use std::sync::Arc;

use gpui::Rgba;
use ui::ActiveTheme;

const OBSIDIAN: &str = include_str!("obsidian.css");
const VIEWS: &str = include_str!("views.css");

/// The sheets that plugins find on the page before their own: the variables of the theme, and
/// what the documentation of Obsidian promises, and the parts that views of Pitaya plugins are made
/// of. `Host::style_sheets` returns these.
pub fn application_sheets(theme: &ActiveTheme) -> Vec<Arc<str>> {
    let variables: String = theme
        .css_variables()
        .into_iter()
        .chain(accent_parts(theme))
        .chain(button_fills(theme))
        .map(|(name, value)| format!("{name}: {value};\n"))
        .collect();
    let variables = format!("@layer application {{ :root {{\n{variables}}} }}");
    vec![variables.into(), OBSIDIAN.into(), VIEWS.into()]
}

/// The fills of buttons without what shines through them, because a plugin can put a button on a
/// page of any color.
fn button_fills(theme: &ActiveTheme) -> [(String, String); 2] {
    let controls = &theme.colors;
    [
        ("--interactive-normal", controls.surface_raised),
        ("--interactive-hover", controls.surface_raised_hover),
    ]
    .map(|(name, fill)| {
        let Rgba { r, g, b, .. } = controls.background.blend(fill).into();
        let [r, g, b] = [r, g, b].map(|part| (part * 255.0).round());
        (name.to_owned(), format!("rgb({r}, {g}, {b})"))
    })
}

/// The accent color taken apart, from which plugins mix their own shades.
fn accent_parts(theme: &ActiveTheme) -> [(String, String); 5] {
    let accent = theme.colors.accent;
    let hue = format!("{:.1}", accent.h * 360.0);
    let saturation = format!("{:.1}%", accent.s * 100.0);
    let lightness = format!("{:.1}%", accent.l * 100.0);
    let rgba = Rgba::from(accent);
    let [red, green, blue] = [rgba.r, rgba.g, rgba.b].map(|part| (part * 255.0).round());
    [
        (
            "--interactive-accent-hsl",
            format!("{hue}, {saturation}, {lightness}"),
        ),
        (
            "--interactive-accent-rgb",
            format!("{red}, {green}, {blue}"),
        ),
        ("--accent-h", hue),
        ("--accent-s", saturation),
        ("--accent-l", lightness),
    ]
    .map(|(name, value)| (name.to_owned(), value))
}
