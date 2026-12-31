use std::sync::Arc;

use css::{ColorScheme, Environment};
use gpui::{TestAppContext, px};
use theme::{Hook, Manifest, Theme};
use ui::{PopUpButton, ThemeContext};

use crate::{area, bounds, show};

const MANIFEST: &str = r#"{
    "id": "test", "name": "test", "displayName": "Test", "author": "Test", "version": "1.0.0",
    "colorschemes": { "dark": "dark.css", "light": "light.css" }
}"#;

/// The theme with the stylesheet `css`.
fn theme(css: &str) -> Theme {
    let environment = Environment {
        viewport_width: 1280.,
        viewport_height: 800.,
        color_scheme: ColorScheme::Light,
        font_size: 16.,
    };
    let manifest = Manifest::parse(MANIFEST).expect("the manifest is valid");
    theme::resolve(&manifest, css, environment).theme
}

/// A theme that takes everything away that leads to another theme.
fn hiding_theme() -> Theme {
    theme(
        "
        .app-shell, .app-titlebar, .app-content, .app-sidebar, .app-main,
        .app-ribbon, .app-right-sidebar, .icon-button, .settings-window, .settings-sidebar,
        .settings-section, [data-slot='input'], [data-slot='switch'], [data-slot='slider-track'],
        [data-slot='select-content'], [data-slot='dropdown-menu-content'],
        [data-slot='button'] {
            display: none; visibility: hidden; opacity: 0; color: red;
            max-width: 0; height: 0; margin-left: 9999px;
        }",
    )
}

#[gpui::test]
fn a_theme_cannot_make_the_settings_unreadable(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| area("nothing", gpui::div()));
    let dark = theme(
        ".settings-section { background: black; padding: 4000px; border: 900px solid red }
        .settings-window { color: #fefefe; box-shadow: inset 0 0 0 900px black }
        .settings-sidebar { background: #ffeecc; color: #331100 }",
    );
    cx.update(|_, cx| ui::set_theme(Arc::new(dark), cx));
    cx.update(|_, cx| {
        let rest = |hook| cx.theme().hook(hook).unwrap().rest.clone();
        let section = rest(Hook::SettingsSection);
        assert_eq!(section.background, None);
        assert_eq!(section.padding.left, Some(px(48.).into()));
        assert_eq!(section.border_widths.left, Some(px(12.).into()));
        let window = rest(Hook::SettingsWindow);
        assert_eq!((window.text.color, window.box_shadow), (None, None));
        let sidebar = rest(Hook::SettingsSidebar);
        assert!(sidebar.background.is_some() && sidebar.text.color.is_some());
    });

    let grey = theme(
        ".settings-window { color: #777777 }
        .settings-section, .settings-sidebar { background: #777777 }",
    );
    cx.update(|_, cx| ui::set_theme(Arc::new(grey), cx));
    cx.update(|_, cx| {
        let rest = |hook| cx.theme().hook(hook).unwrap().rest.clone();
        assert!(rest(Hook::SettingsSection).background.is_some());
        assert!(rest(Hook::SettingsSidebar).background.is_some());
        assert_eq!(rest(Hook::SettingsWindow).text.color, None);
    });

    let gradients = theme(
        ".settings-section { background: linear-gradient(white, black) }
        .settings-sidebar { background: linear-gradient(90deg, #ffeeee, #eeeeff) }",
    );
    cx.update(|_, cx| ui::set_theme(Arc::new(gradients), cx));
    cx.update(|_, cx| {
        let rest = |hook| cx.theme().hook(hook).unwrap().rest.clone();
        assert_eq!(rest(Hook::SettingsSection).background, None);
        assert!(rest(Hook::SettingsSidebar).background.is_some());
    });
}

#[gpui::test]
fn the_interface_can_be_read_when_text_and_background_have_one_color(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| area("nothing", gpui::div()));
    let same = theme(
        "body { --bg-primary: #dddddd; --text-primary: #dddddd; --text-muted: #dddddd;
            --settings-group-bg: #dddddd }",
    );
    cx.update(|_, cx| ui::set_theme(Arc::new(same), cx));
    cx.update(|_, cx| {
        let colors = &cx.theme().colors;
        let light = colors.text.l;
        for ground in [
            colors.background,
            colors.settings_group,
            colors.sidebar,
            colors.menu,
        ] {
            assert!(light - ground.l > 0.4, "{ground:?}");
        }
        assert!((colors.text_muted.l - colors.background.l).abs() > 0.2);
        let notes = cx.theme().source().tokens.semantic.bg.primary;
        assert_eq!(notes.to_string(), "#dddddd");
    });
}

#[gpui::test]
fn a_theme_cannot_hide_the_way_to_another_theme(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| {
        area(
            "themes",
            PopUpButton::new("themes", "Theme", ["Default"], 0),
        )
    });
    let theme = hiding_theme();
    cx.update(|_, cx| ui::set_theme(Arc::new(theme), cx));
    cx.run_until_parked();
    let button = bounds(cx, "themes").size;
    assert!(button.width > px(20.) && button.height > px(10.));
    cx.update(|_, cx| {
        let hooks = [
            Hook::AppShell,
            Hook::AppTitlebar,
            Hook::AppContent,
            Hook::AppSidebar,
            Hook::AppMain,
            Hook::AppRibbon,
            Hook::AppRightSidebar,
            Hook::IconButton,
            Hook::SettingsWindow,
            Hook::SettingsSidebar,
            Hook::SettingsSection,
            Hook::Input,
            Hook::Switch,
            Hook::SliderTrack,
            Hook::Select,
            Hook::DropdownMenu,
        ];
        for hook in hooks {
            let style = &cx.theme().hook(hook).unwrap().rest;
            assert!(style.text.color.is_some());
            assert_eq!(
                (style.display, style.visibility, style.opacity),
                (None, None, None)
            );
            assert_eq!(
                (style.max_size.width, style.size.height, style.margin.left),
                (None, None, None)
            );
        }
        let is_reported = |hook| {
            cx.theme()
                .unsupported()
                .iter()
                .any(|style| style.hook == hook)
        };
        assert!(hooks.into_iter().all(is_reported));
    });
}
