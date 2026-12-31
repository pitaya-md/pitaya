use css::{Color, ColorScheme, RelativeLength};
use pretty_assertions::assert_eq;
use proptest::collection::vec;
use proptest::prelude::*;
use theme::{Hook, Manifest, PictureFit, Theme, ThemeFile, ThemeFiles, ThemeIcon};

use crate::{MANIFEST, reports, resolve, resolve_light};

#[test]
fn an_empty_stylesheet_keeps_the_built_in_tokens() {
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let resolved = resolve("", scheme);
        assert_eq!(resolved.diagnostics, []);
        let mut expected = Theme::builtin(scheme).css_variables();
        let mut actual = resolved.theme.css_variables();
        for derived in [
            "--surface-raised",
            "--surface-raised-hover",
            "--hairline",
            "--fill-quiet",
            "--fill-quiet-strong",
            "--fill-selected",
        ] {
            expected.swap_remove(derived);
            assert!(actual.swap_remove(derived).is_some());
        }
        assert_eq!(actual, expected);
    }
}

/// Mixes were computed by hand as CSS Color 5 defines them for sRGB.
#[test]
fn reads_tokens_from_the_body() {
    let resolved = resolve_light(
        "body.theme-quiet-light {
            --bg-primary: #f9f5d7;
            --border: #d5c4a1;
            --accent: #af3a03;
            --accent-border: color-mix(in srgb, var(--accent) 16%, var(--border));
            --bg-hover: color-mix(in srgb, var(--accent) 9%, var(--bg-primary));
            --accent-subtle: color-mix(in srgb, var(--accent) 18%, transparent);
            --radius: 0.5rem;
            --h1-font-size: calc(1em + 2px);
            --shadow-raised: 0 1px 2px var(--accent-subtle);
        }",
    );
    assert_eq!(reports(&resolved), [""; 0]);
    let tokens = resolved.theme.tokens;
    let accent = tokens.semantic.accent;
    assert_eq!(accent.default, Color::rgb(0xaf3a03));
    assert_eq!(accent.border.to_string(), "#cfae88");
    assert_eq!(tokens.semantic.bg.hover.to_string(), "#f2e4c4");
    assert_eq!(accent.subtle.to_string(), "rgba(175, 58, 3, 0.18)");
    assert_eq!(tokens.sizing.radius, RelativeLength::px(8.0));
    assert_eq!(tokens.heading.h1_font_size.to_string(), "calc(2px + 1em)");
    assert_eq!(
        tokens.component.shadow_raised.to_string(),
        "0px 1px 2px 0px rgba(175, 58, 3, 0.18)"
    );
}

#[test]
fn the_scheme_selects_the_rules() {
    let source = "
        body[data-theme-scheme='dark'] { --accent: #000001 }
        body[data-theme-scheme='light'] { --accent: #000002 }
        @media (prefers-color-scheme: dark) { body { --link: #000003 } }
        .theme-quiet-dark { color-scheme: dark }";
    let light = resolve(source, ColorScheme::Light).theme.tokens;
    let dark = resolve(source, ColorScheme::Dark).theme.tokens;
    assert_eq!(light.semantic.accent.default, Color::rgb(0x000002));
    assert_eq!(dark.semantic.accent.default, Color::rgb(0x000001));
    assert_eq!(dark.semantic.link.default, Color::rgb(0x000003));
    assert_ne!(light.semantic.link.default, Color::rgb(0x000003));
    assert_eq!(dark.color_scheme, ColorScheme::Dark);
}

#[test]
fn an_invalid_token_keeps_the_built_in_value() {
    let resolved = resolve_light("body {\n  --accent: 4px;\n  --radius: red;\n}");
    assert_eq!(
        reports(&resolved),
        [
            "light.css:2:3: `--accent` cannot be `4px`",
            "light.css:3:3: `--radius` cannot be `red`",
        ]
    );
    let paper = Theme::builtin(ColorScheme::Light);
    assert_eq!(
        resolved.theme.tokens.semantic.accent,
        paper.tokens.semantic.accent
    );
    assert_eq!(resolved.theme.tokens.aliases, paper.tokens.aliases);
}

#[test]
fn a_theme_names_icons_inside_its_folder() {
    let source = r#"body {
            --task-checkbox-checked-icon: url("icons/done.svg");
            --callout-idea-icon: url(./icons/idea.svg);
            --callout-tip-icon: none;
            --callout-warning-icon: lucide-flame;
            --callout-example-icon: lucide-not-there;
            --list-bullet-icon: url("../dot.svg");
            --callout-bug-icon: url("data:image/svg+xml,<svg/>");
        }
        body.option-round { --task-checkbox-icon: url("icons/round.svg") }"#;
    let resolved = resolve_light(source);
    let icons = resolved.theme.icons.iter();
    let icons: Vec<_> = icons
        .map(|(place, icon)| match icon {
            ThemeIcon::File(file) => (place.variable(), file.as_str()),
            ThemeIcon::Named(icon) => (place.variable(), icon.path()),
        })
        .collect();
    assert_eq!(
        icons,
        [
            ("--task-checkbox-checked-icon".to_owned(), "icons/done.svg"),
            ("--callout-idea-icon".to_owned(), "icons/idea.svg"),
            ("--callout-warning-icon".to_owned(), "icons/flame.svg"),
        ]
    );
    let outside = reports(&resolved);
    assert!(
        outside
            .iter()
            .any(|report| report.contains("lucide-not-there"))
    );
    let outside = outside
        .iter()
        .filter(|report| report.contains("no `.svg` file"));
    assert_eq!(outside.count(), 2);
    let manifest = Manifest::parse(MANIFEST).unwrap();
    let files = ThemeFiles::named_by(&manifest, ColorScheme::Light, source);
    let files: Vec<_> = files.all().map(ThemeFile::as_str).collect();
    assert_eq!(
        files,
        ["icons/done.svg", "icons/idea.svg", "icons/round.svg"]
    );
}

#[test]
fn a_theme_puts_pictures_behind_parts_of_the_window() {
    let source = r#"
        .app-shell { background: #123 url("images/paper.png") center / cover no-repeat }
        .app-sidebar { background-image: url(images/leaf.svg); background-size: 100% 100% }
        .app-main { background-image: url(images/tile.png); background-size: 40px }
        .markdown-surface { background-image: url("../outside.png") }
        .tab-bar { background-image: url(images/paper.png) }
        body.option-dusk { --page: var(--dusk); --dusk: url(images/dusk.svg) }
        .reading-view-content { background: var(--page) }"#;
    let resolved = resolve_light(source);
    let picture = |hook| {
        let picture = resolved.theme.picture(hook)?;
        Some((picture.file.as_str(), picture.fit))
    };
    let paper = Some(("images/paper.png", PictureFit::Cover));
    assert_eq!(picture(Hook::AppShell), paper);
    let leaf = Some(("images/leaf.svg", PictureFit::Stretch));
    assert_eq!(picture(Hook::AppSidebar), leaf);
    for hook in [Hook::AppMain, Hook::MarkdownSurface, Hook::TabBar] {
        assert_eq!(picture(hook), None, "{hook:?}");
    }
    let manifest = Manifest::parse(MANIFEST).unwrap();
    let files = ThemeFiles::named_by(&manifest, ColorScheme::Light, source).pictures;
    let files: Vec<_> = files.iter().map(ThemeFile::as_str).collect();
    let named = [
        "images/paper.png",
        "images/leaf.svg",
        "images/tile.png",
        "images/dusk.svg",
    ];
    assert_eq!(files, named);
    let outside = "`../outside.png` is no";
    assert!(
        reports(&resolved)
            .iter()
            .any(|report| report.contains(outside))
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_themes_never_panic(
        declarations in vec(("(--)?[a-z]{0,3}(amber|callout|accent|red)?-[ -~é]{0,12}", "[ -~é]{0,16}"), 0..12),
        selector in "[ -~]{0,8}",
    ) {
        let block: String = declarations
            .iter()
            .map(|(name, value)| format!("{name}: {value};"))
            .collect();
        resolve_light(&format!("body {{ {block} }} {selector} {{ {block} }}"));
    }
}
