use css::ColorScheme as Scheme;
use gpui::WindowAppearance;
use settings::{AppearanceSettings, ColorScheme};
use theme::Theme;

use crate::InstalledTheme;

/// Whether the settings ask for the dark look in a window of this appearance.
pub fn is_dark(scheme: ColorScheme, window: WindowAppearance) -> bool {
    match scheme {
        ColorScheme::Light => false,
        ColorScheme::Dark => true,
        ColorScheme::System => matches!(
            window,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

/// The theme that the settings ask for, with what the user changed of it. A theme that is not
/// installed gives way to the built-in one.
pub fn theme_for(
    appearance: &AppearanceSettings,
    installed: &[InstalledTheme],
    is_dark: bool,
) -> Theme {
    let scheme = if is_dark { Scheme::Dark } else { Scheme::Light };
    let chosen = installed
        .iter()
        .find(|theme| theme.manifest.name == appearance.theme)
        .map(|theme| (&theme.manifest, theme.source(scheme)));
    theme_settings::theme_for(appearance, chosen, scheme)
}
