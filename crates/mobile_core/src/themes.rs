use css::{Color, ColorScheme};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value};
use settings::{AppearanceSettings, SettingsFile, VaultSettings};
use theme::{Manifest, OptionStyles, Scale, Theme};
use theme_settings::{option_choices, theme_for};

use crate::{CoreError, Problem};

/// What the manifest of a community theme says.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ThemeManifest {
    pub id: String,
    /// What the settings call the theme.
    pub name: String,
    pub display_name: String,
    pub version: String,
    /// The paths of both stylesheets, inside of the folder of the theme.
    pub light: String,
    pub dark: String,
}

#[uniffi::export]
pub fn read_theme_manifest(source: &str) -> Result<ThemeManifest, CoreError> {
    let manifest = parse(source)?;
    let sheet = |scheme| manifest.stylesheet(scheme).as_str().to_owned();
    Ok(ThemeManifest {
        light: sheet(ColorScheme::Light),
        dark: sheet(ColorScheme::Dark),
        id: manifest.id.to_string(),
        name: manifest.name.to_string(),
        display_name: manifest.display_name.to_string(),
        version: manifest.version.to_string(),
    })
}

/// The built-in theme in light and in dark, with what the person changed of it. `appearance` is that
/// part of `app.json`. The answer is JSON, in the shape of `builtinThemes.json` of the app.
#[uniffi::export]
pub fn builtin_themes(appearance: &str) -> Result<String, CoreError> {
    let appearance = read_appearance(appearance)?;
    json(&Looks::new(|scheme| {
        Look::new(
            &theme_for(&appearance, None, scheme),
            OptionStyles::default(),
        )
    }))
}

/// Like [`builtin_themes`], for a community theme. It takes texts and not a folder, because Android
/// gives some folders without a path.
#[uniffi::export]
pub fn community_themes(
    appearance: &str,
    manifest: &str,
    light: &str,
    dark: &str,
) -> Result<String, CoreError> {
    let appearance = read_appearance(appearance)?;
    let manifest = parse(manifest)?;
    let choices = option_choices(&appearance);
    json(&Looks::new(|scheme| {
        let sheet = match scheme {
            ColorScheme::Light => light,
            ColorScheme::Dark => dark,
        };
        Look::new(
            &theme_for(&appearance, Some((&manifest, sheet)), scheme),
            OptionStyles::new(&manifest.options, &choices, scheme),
        )
    }))
}

fn parse(manifest: &str) -> Result<Manifest, CoreError> {
    Manifest::parse(manifest).map_err(|error| CoreError::new(Problem::Other, &error))
}

fn read_appearance(source: &str) -> Result<AppearanceSettings, CoreError> {
    let appearance: Value =
        serde_json::from_str(source).map_err(|error| CoreError::new(Problem::Other, &error))?;
    let stored = Map::from_iter([("appearance".to_owned(), appearance)]);
    Ok(VaultSettings::read(&stored).appearance)
}

fn json(looks: &Looks) -> Result<String, CoreError> {
    serde_json::to_string(looks).map_err(|error| CoreError::new(Problem::Other, &error))
}

#[derive(Serialize)]
struct Looks {
    light: Look,
    dark: Look,
}

impl Looks {
    fn new(look: impl Fn(ColorScheme) -> Look) -> Self {
        Self {
            light: look(ColorScheme::Light),
            dark: look(ColorScheme::Dark),
        }
    }
}

/// One variant of a theme, as the app draws it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Look {
    name: String,
    /// For native screens, by what each color is for.
    colors: IndexMap<&'static str, String>,
    /// For pages in a WebView. They are the values that the core settled on, so they win over what
    /// the stylesheet of the theme gives the same names.
    variables: IndexMap<String, String>,
    /// For `body`, from the options of the theme.
    classes: Vec<String>,
    /// What the options of the theme set, which goes before its stylesheet.
    option_css: String,
}

impl Look {
    fn new(theme: &Theme, options: OptionStyles) -> Self {
        let colors = colors(theme).into_iter();
        Self {
            name: theme.name.to_string(),
            colors: colors
                .map(|(role, color)| (role, color.to_string()))
                .collect(),
            variables: theme.css_variables(),
            option_css: options.stylesheet().unwrap_or_default(),
            classes: options.classes,
        }
    }
}

fn faded(color: Color, share: f32) -> Color {
    Color {
        alpha: color.alpha * share,
        ..color
    }
}

fn colors(theme: &Theme) -> Vec<(&'static str, Color)> {
    let tokens = &theme.tokens;
    let (semantic, status) = (&tokens.semantic, &tokens.status);
    let (bg, text, accent) = (&semantic.bg, &semantic.text, &semantic.accent);
    let callout = |kind| {
        let callout = tokens.markdown.callouts.get(kind);
        callout.map_or(accent.default, |callout| callout.color)
    };
    let shade = |scale: &Scale, step| scale.get(step).unwrap_or(text.muted);
    let primitive = &tokens.primitive;
    let mut colors = vec![
        ("background", bg.primary),
        ("groupedBackground", bg.primary),
        ("secondaryBackground", bg.secondary),
        ("elevated", bg.elevated),
        ("cell", tokens.component.settings_group_bg),
        ("fill", bg.tertiary),
        ("hover", bg.hover),
        ("codeBackground", bg.code),
        ("label", text.primary),
        ("secondaryLabel", text.secondary),
        ("tertiaryLabel", text.muted),
        ("placeholder", text.placeholder),
        ("disabled", text.disabled),
        ("tint", accent.text),
        ("tintFill", accent.default),
        ("onTint", text.on_accent),
        ("accentSubtle", accent.subtle),
        ("accentBorder", accent.border),
        ("separator", tokens.component.settings_group_divider),
        ("border", semantic.border.default),
        ("borderSubtle", semantic.border.subtle),
        ("destructive", status.error),
        ("destructiveText", status.error_foreground),
        ("onDestructive", status.error_on_solid),
        ("errorBackground", status.error_bg),
        ("errorBorder", status.error_border),
        ("success", status.success),
        ("successText", status.success_foreground),
        ("successBackground", status.success_bg),
        ("successBorder", status.success_border),
        ("warning", status.warning),
        ("warningText", status.warning_foreground),
        ("warningBackground", status.warning_bg),
        ("warningBorder", status.warning_border),
        ("tagBackground", tokens.tag.bg),
        ("tagText", tokens.tag.text),
        ("inverseSurface", tokens.component.tooltip_bg),
        ("inverseOnSurface", tokens.component.tooltip_text),
        ("blue", callout("note")),
        ("violet", callout("example")),
        ("swatchGreen", shade(&primitive.green, "400")),
        ("swatchYellow", shade(&primitive.yellow, "400")),
        ("swatchRed", shade(&primitive.red, "400")),
        ("swatchGraphite", shade(&primitive.mist, "700")),
    ];
    colors.extend(glass(theme));
    colors
}

/// Glass floats over the page: a surface that is lighter at its top, with an edge and a shadow.
fn glass(theme: &Theme) -> [(&'static str, Color); 14] {
    const WHITE: Color = Color::rgb(0xffffff);
    let semantic = &theme.tokens.semantic;
    let (ink, surface) = (semantic.text.primary, semantic.bg.elevated);
    let hairline = theme.tokens.controls.hairline;
    let raised = |share| ink.mix(surface, share);
    if theme.is_dark {
        let shadow = |share| faded(Color::BLACK, share);
        [
            ("glass", faded(semantic.bg.tertiary, 0.72)),
            ("glassEdge", faded(ink, 0.12)),
            ("glassHairline", hairline),
            ("glassShine", faded(ink, 0.14)),
            ("glassControl", raised(8.)),
            ("glassControlTop", raised(10.5)),
            ("glassControlBottom", raised(5.)),
            ("glassMenuTop", raised(8.5)),
            ("glassMenuBottom", raised(4.)),
            ("glassSegment", raised(14.)),
            ("shadow", shadow(0.35)),
            ("shadowNear", shadow(0.5)),
            ("shadowFar", shadow(0.65)),
            ("shadowDeep", shadow(0.8)),
        ]
    } else {
        let shadow = |share| faded(ink, share);
        let top = WHITE.mix(surface, 60.);
        [
            ("glass", faded(surface, 0.74)),
            ("glassEdge", faded(semantic.border.default, 0.7)),
            ("glassHairline", hairline),
            ("glassShine", Color::TRANSPARENT),
            ("glassControl", surface),
            ("glassControlTop", top),
            ("glassControlBottom", raised(2.)),
            ("glassMenuTop", top),
            ("glassMenuBottom", raised(2.)),
            ("glassSegment", top),
            ("shadow", shadow(0.12)),
            ("shadowNear", shadow(0.1)),
            ("shadowFar", shadow(0.18)),
            ("shadowDeep", shadow(0.3)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const MANIFEST: &str = r#"{
        "id": "warm", "name": "warm", "displayName": "Warm", "author": "Test", "version": "1.2.0",
        "colorschemes": { "light": "./light.css", "dark": "css/dark.css" },
        "options": [{ "id": "wide", "name": "Wide", "type": "toggle", "default": false }]
    }"#;

    fn read(looks: &str) -> Value {
        serde_json::from_str(looks).unwrap()
    }

    /// `UPDATE_THEMES=1` writes the file again.
    #[test]
    fn the_app_starts_with_the_built_in_themes_of_the_core() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/mobile/src/theme/builtinThemes.json"
        );
        let looks = Looks::new(|scheme| Look::new(Theme::builtin(scheme), OptionStyles::default()));
        assert_eq!(
            read(&builtin_themes("{}").unwrap()),
            read(&json(&looks).unwrap())
        );
        let current = serde_json::to_string_pretty(&looks).unwrap() + "\n";
        if std::env::var_os("UPDATE_THEMES").is_some() {
            std::fs::write(path, &current).unwrap();
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), current);
    }

    #[test]
    fn a_community_theme_reaches_screens_and_pages_with_what_the_person_chose() {
        let appearance = r##"{
            "theme": "warm", "themeOptions": { "warm": { "wide": true } },
            "accentColor": "#0a84ff", "editorFontSize": 18
        }"##;
        let light = "body { --bg-primary: rgb(251 241 199); --bg-hover: banana; --accent: red }";
        let dark = "body.theme-warm-dark { --bg-primary: #1d2021; --bg-elevated: #282828 }";
        let looks = read(&community_themes(appearance, MANIFEST, light, dark).unwrap());

        assert_eq!(looks["light"]["name"], "warm-light");
        assert_eq!(looks["light"]["classes"][0], "option-wide");
        for (scheme, background) in [("light", "#fbf1c7"), ("dark", "#1d2021")] {
            let look = &looks[scheme];
            assert_eq!(look["colors"]["background"], background);
            assert_eq!(look["variables"]["--bg-primary"], background);
            assert_eq!(look["colors"]["tintFill"], "#0a84ff");
            assert_eq!(look["variables"]["--accent"], "#0a84ff");
            assert_eq!(look["variables"]["--editor-font-size"], "18px");
        }
        let builtin = read(&builtin_themes("{}").unwrap());
        let hover = |looks: &Value| looks["light"]["colors"]["hover"].clone();
        assert_eq!(hover(&looks), hover(&builtin));
        let glass = |looks: &Value| looks["dark"]["colors"]["glassControl"].clone();
        assert_ne!(glass(&looks), glass(&builtin));
    }

    #[test]
    fn a_manifest_that_leaves_its_folder_is_refused() {
        let manifest = read_theme_manifest(MANIFEST).unwrap();
        assert_eq!(
            (&*manifest.light, &*manifest.dark),
            ("light.css", "css/dark.css")
        );
        let outside = MANIFEST.replace("css/dark.css", "../dark.css");
        assert!(read_theme_manifest(&outside).is_err());
    }
}
