use std::fmt::Write;

use css::{
    Color, ColorScheme as Scheme, Environment, FontFamilies, FontFamily, FromCss, GenericFamily,
    RelativeLength,
};
use gpui::WindowAppearance;
use settings::{AppearanceSettings, ColorScheme};
use theme::{Colorschemes, Manifest, StylesheetPath, Theme, resolve, resolve_with_options};

use crate::{InstalledTheme, theme_options::option_choices};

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

/// The theme with the accent, the fonts and the sizes that the user chose.
///
/// A setting that still has its default leaves the choice to the theme, because the apps write
/// defaults into the file too. A theme that is not installed gives way to the built-in one.
pub fn theme_for(
    appearance: &AppearanceSettings,
    installed: &[InstalledTheme],
    is_dark: bool,
) -> Theme {
    let scheme = if is_dark { Scheme::Dark } else { Scheme::Light };
    let environment = Environment {
        viewport_width: 1280.,
        viewport_height: 800.,
        color_scheme: scheme,
        font_size: 16.,
    };
    let chosen = installed
        .iter()
        .find(|theme| theme.manifest.name == appearance.theme);
    let builtin = Theme::builtin(scheme);
    let choices = option_choices(appearance);
    let resolve_with = |theme: &InstalledTheme, source: &str| {
        resolve_with_options(&theme.manifest, &choices, source, environment).theme
    };
    let base = match chosen {
        Some(theme) => resolve_with(theme, theme.source(scheme)),
        None => builtin.clone(),
    };
    let changes = changes(appearance, &base, &environment);
    if changes.is_empty() {
        return base;
    }
    let source = chosen.map_or("", |theme| theme.source(scheme));
    // The user has the last word, whatever the theme sets and however it sets it.
    let source = format!(":root:root:root body {{ {changes} }}\n{source}");
    match chosen {
        Some(theme) => resolve_with(theme, &source),
        None => {
            let Some(manifest) = builtin_manifest() else {
                return base;
            };
            let mut theme = resolve(&manifest, &source, environment).theme;
            theme.name = builtin.name.clone();
            theme.display_name = builtin.display_name.clone();
            theme
        }
    }
}

/// The CSS declarations for what the user changed.
fn changes(appearance: &AppearanceSettings, theme: &Theme, environment: &Environment) -> String {
    let default = AppearanceSettings::default();
    let mut css = String::new();
    let mut set = |variable: &str, value: &dyn std::fmt::Display| {
        // Writing to a `String` cannot fail.
        write!(css, "{variable}: {value} !important; ").ok();
    };
    let accent = (appearance.accent_color != default.accent_color)
        .then(|| Color::from_css(&appearance.accent_color, environment))
        .flatten();
    if let Some(accent) = accent {
        for (variable, color) in accent_colors(accent, theme) {
            set(variable, &color);
        }
    }
    let families = [
        ("--font-ui", &appearance.ui_font_family),
        ("--font-editor", &appearance.editor_font_family),
    ];
    for (variable, family) in families {
        if let Some(name) = family.name() {
            let fallbacks = [GenericFamily::SystemUi, GenericFamily::SansSerif];
            let fallbacks = fallbacks.map(FontFamily::Generic);
            set(
                variable,
                &FontFamilies::new(FontFamily::Named(name.clone()), fallbacks),
            );
        }
    }
    if appearance.ui_font_size != default.ui_font_size {
        set(
            "--ui-font-size",
            &format_args!("{}px", appearance.ui_font_size.get()),
        );
        let own = theme.tokens.sizing.ui_font_size;
        let own = own.resolve(environment.font_size);
        let own = own.px + own.percent / 100. * environment.font_size;
        let scale = appearance.ui_font_size.get() as f32 / own;
        for (variable, length) in interface_sizes(theme) {
            let size = length.fixed.px;
            if size > 0. {
                set(variable, &format_args!("{}px", (size * scale).round()));
            }
        }
    }
    if appearance.editor_font_size != default.editor_font_size {
        set(
            "--editor-font-size",
            &format_args!("{}px", appearance.editor_font_size.get()),
        );
    }
    if appearance.line_height != default.line_height {
        set("--editor-line-height", &appearance.line_height.get());
    }
    css
}

/// The sizes of the theme that go with its text. All others in the interface follow the text by
/// themselves, see [`ui::rems_from_px`].
fn interface_sizes(theme: &Theme) -> [(&'static str, RelativeLength); 18] {
    let layout = &theme.tokens.layout;
    [
        ("--radius", theme.tokens.sizing.radius),
        ("--settings-group-radius", layout.settings_group_radius),
        ("--settings-row-height", layout.settings_row_height),
        ("--settings-row-inset", layout.settings_row_inset),
        ("--settings-row-inset-icon", layout.settings_row_inset_icon),
        ("--settings-row-icon", layout.settings_row_icon),
        ("--button-height-xs", layout.button_height_xs),
        ("--button-height-sm", layout.button_height_sm),
        ("--button-height-md", layout.button_height_md),
        ("--button-height-lg", layout.button_height_lg),
        ("--control-height-sm", layout.control_height_sm),
        ("--control-height-md", layout.control_height_md),
        ("--control-height-lg", layout.control_height_lg),
        ("--input-height-md", layout.input_height_md),
        ("--row-height", layout.row_height),
        ("--row-radius", layout.row_radius),
        ("--workspace-card-radius", layout.workspace_card_radius),
        ("--titlebar-height", layout.titlebar_height),
    ]
}

const LEAST_FOCUS_CONTRAST: f32 = 3.;

fn accent_colors(accent: Color, theme: &Theme) -> [(&'static str, Color); 12] {
    let semantic = &theme.tokens.semantic;
    let (subtle, text) = if theme.is_dark {
        (16., 72.)
    } else {
        (12., 82.)
    };
    // Themes use these for text too, so they are closer to the text than a link is.
    let (hover, active) = (text - 10., text - 20.);
    [
        ("--accent", accent),
        ("--accent-border", accent),
        ("--accent-hover", accent.mix(semantic.text.primary, hover)),
        ("--accent-active", accent.mix(semantic.text.primary, active)),
        ("--accent-subtle", accent.mix(semantic.bg.primary, subtle)),
        ("--accent-text", accent.mix(semantic.text.primary, text)),
        ("--text-on-accent", accent.readable_ink()),
        (
            "--border-focus",
            accent.readable_on(semantic.bg.primary, LEAST_FOCUS_CONTRAST),
        ),
        ("--tab-accent", accent),
        ("--btn-primary-bg", accent),
        ("--btn-primary-hover", accent),
        ("--btn-primary-text", accent.readable_ink()),
    ]
}

/// Stands for the built-in theme, whose stylesheet holds only what the user changed.
fn builtin_manifest() -> Option<Manifest> {
    let path = StylesheetPath::new("settings.css")?;
    Some(Manifest {
        id: "default".into(),
        name: "default".into(),
        display_name: "Default".into(),
        author: "Pitaya".into(),
        author_url: None,
        version: "0".into(),
        min_app_version: None,
        colorschemes: Colorschemes {
            dark: path.clone(),
            light: path,
        },
        options: Vec::new(),
        option_issues: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_with_the_accent_of_the_person_stays_readable_under_the_pointer() {
        for is_dark in [false, true] {
            for accent in ["#ffcc00", "#0a84ff", "#8e8e93"] {
                let appearance = AppearanceSettings {
                    accent_color: accent.into(),
                    ..AppearanceSettings::default()
                };
                let tokens = theme_for(&appearance, &[], is_dark).tokens.semantic;
                let contrast = |color: Color| color.contrast(tokens.bg.primary);
                assert!(contrast(tokens.accent.hover) > contrast(tokens.accent.text));
            }
        }
    }
}
