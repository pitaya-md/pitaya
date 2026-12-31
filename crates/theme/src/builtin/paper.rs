use css::{Color, ColorScheme, FontWeight, Insets, RelativeLength, Shadows};

use super::*;
use crate::tokens::{
    Accent, AliasSources, Aliases, Backgrounds, Border, Component, Controls, Link, Selection,
    Semantic, Status, Syntax, Tag, Text, Tokens,
};

palette! {
    SLATE {
        "50" = 0xf2f4f7;
        "100" = 0xd7dbe2;
        "200" = 0x9da4b0;
        "300" = 0x69717f;
        "400" = 0x424a57;
        "500" = 0x2f3541;
        "600" = 0x252a34;
        "700" = 0x1a1f28;
        "800" = 0x11151b;
        "900" = 0x090b10;
    }
}

const PAGE: Color = Color::rgb(0xfffefc);
const SIDE: Color = Color::rgb(0xf5f3ef);
const BLOCK: Color = Color::rgb(0xf6f4f0);
const CHIP: Color = Color::rgb(0xefede9);
const RAISED_HOVER: Color = Color::rgb(0xf8f6f2);
const INK: Color = Color::rgb(0x24221f);
const INK_HOVER: Color = Color::rgb(0x3b3834);
const QUIET: Color = Color::rgb(0x5d5852);
const MUTE: Color = Color::rgb(0x6b665e);
const FAINT: Color = Color::rgb(0x8b857b);
const DISABLED: Color = Color::rgb(0xa8a297);
const LINE: Color = Color::rgb(0xe3dfd7);
const STRONG_LINE: Color = Color::rgb(0xb9b2a6);
const GREEN: Color = Color::rgb(0x5e7e50);
const DARK_GREEN: Color = Color::rgb(0x4f6e42);
const PALE_GREEN: Color = Color::rgb(0xedf1e8);
const WINE: Color = Color::rgb(0xa93a58);
const OCHRE: Color = Color::rgb(0xb98a2f);
const DARK_OCHRE: Color = Color::rgb(0x7a5a12);
const PINK: Color = Color::rgb(0xef476f);
const CODE_RED: Color = Color::rgb(0xb4232f);
const CODE_BLUE: Color = Color::rgb(0x1f578f);
const CODE_GREEN: Color = Color::rgb(0x3c6b30);
const CODE_PURPLE: Color = Color::rgb(0x7440be);
const CODE_ORANGE: Color = Color::rgb(0x8f4300);

/// For what lies on the page and on the sidebar alike.
const fn tone(alpha: f32) -> Color {
    Color::rgba(0x33302c, alpha)
}

pub(super) fn tokens() -> Tokens {
    let semantic = semantic();
    let status = status();
    let component = component();
    let aliases = Aliases::from(AliasSources {
        semantic: &semantic,
        status: &status,
        component: &component,
    });
    Tokens {
        primitive: primitive(SLATE),
        semantic,
        fonts: fonts(),
        typography: typography(),
        status,
        component,
        controls: Controls {
            surface_raised: PAGE,
            surface_raised_hover: RAISED_HOVER,
            hairline: tone(0.1),
            fill_quiet: tone(0.045),
            fill_quiet_strong: tone(0.085),
            fill_selected: tone(0.075),
        },
        tag: Tag {
            bg: CHIP,
            active_bg: PALE_GREEN,
            text: QUIET,
            active_text: DARK_GREEN,
            font_size: RelativeLength::px(12.0),
            font_weight: FontWeight::NORMAL,
            border_radius: RelativeLength::px(6.0),
            padding: Insets::symmetric(RelativeLength::px(2.0), RelativeLength::px(7.0)),
        },
        heading: heading(INK, MUTE),
        markdown: markdown(
            INK,
            Color::rgba(0xef476f, 0.16),
            callouts(
                9.0,
                PAGE,
                &CalloutColors {
                    blue: (0x275ea8, 0x2f6fc4),
                    teal: (0x0c6f6d, 0x00a09e),
                    green: (0x2b733c, 0x34964a),
                    orange: (0x955005, 0xe27c12),
                    red: (0xb32c3c, 0xde3c48),
                    purple: (0x6547be, 0x7a58dc),
                    grey: (0x625d56, 0x6e685e),
                },
            ),
        ),
        sizing: sizing(),
        layout: layout(Shadows::new([shadow([0.0, 0.0, 0.0, 1.0], tone(0.09))])),
        aliases,
        color_scheme: ColorScheme::Light,
    }
}

fn semantic() -> Semantic {
    Semantic {
        bg: Backgrounds {
            primary: PAGE,
            secondary: SIDE,
            tertiary: CHIP,
            elevated: PAGE,
            hover: tone(0.045),
            active: tone(0.085),
            selected: tone(0.075),
            code: BLOCK,
            tag: CHIP,
        },
        selection: Selection {
            background: Color::rgba(0xef476f, 0.16),
            search_match: Color::rgba(0xef476f, 0.14),
            search_match_active: Color::rgba(0xef476f, 0.3),
        },
        text: Text {
            primary: INK,
            secondary: QUIET,
            muted: MUTE,
            disabled: DISABLED,
            placeholder: FAINT,
            on_accent: PAGE,
            caret: PINK,
        },
        accent: Accent {
            default: GREEN,
            hover: Color::rgb(0x526f46),
            active: Color::rgb(0x45613a),
            subtle: PALE_GREEN,
            border: Color::rgb(0xc9d8c0),
            text: DARK_GREEN,
        },
        link: Link {
            default: WINE,
            hover: Color::rgb(0x8a2c46),
            broken: MUTE,
        },
        border: Border {
            default: LINE,
            subtle: tone(0.1),
            strong: STRONG_LINE,
            focus: GREEN,
        },
        syntax: Syntax {
            keyword: CODE_RED,
            string: CODE_BLUE,
            comment: MUTE,
            number: CODE_GREEN,
            function: INK,
            r#type: CODE_PURPLE,
            operator: CODE_RED,
            property: CODE_ORANGE,
            heading: INK,
            meta: CODE_ORANGE,
        },
    }
}

fn status() -> Status {
    Status {
        error: WINE,
        error_bg: Color::rgb(0xfbedf0),
        error_foreground: WINE,
        error_border: WINE,
        error_on_solid: PAGE,
        success: GREEN,
        success_bg: PALE_GREEN,
        success_foreground: DARK_GREEN,
        success_border: GREEN,
        success_on_solid: PAGE,
        warning: OCHRE,
        warning_bg: Color::rgb(0xf8f1e1),
        warning_foreground: DARK_OCHRE,
        warning_border: OCHRE,
        warning_on_solid: INK,
    }
}

fn component() -> Component {
    Component {
        btn_primary_bg: INK,
        btn_primary_text: PAGE,
        btn_primary_hover: INK_HOVER,
        input_bg: tone(0.06),
        input_border: Color::TRANSPARENT,
        input_focus_ring: GREEN,
        menu_bg: PAGE,
        menu_border: tone(0.1),
        menu_shadow: floating(),
        menu_hover: tone(0.075),
        modal_bg: PAGE,
        modal_border: tone(0.1),
        modal_shadow: overlay(),
        tooltip_bg: INK,
        tooltip_text: PAGE,
        sidebar_bg: SIDE,
        sidebar_border: tone(0.1),
        sidebar_guide: Color::TRANSPARENT,
        settings_group_bg: BLOCK,
        settings_group_border: Color::TRANSPARENT,
        settings_group_divider: tone(0.09),
        tab_bg: Color::TRANSPARENT,
        tab_active_bg: tone(0.085),
        tab_accent: GREEN,
        statusbar_bg: PAGE,
        statusbar_border: tone(0.1),
        scrollbar_track: Color::TRANSPARENT,
        scrollbar_thumb: LINE,
        scrollbar_hover: STRONG_LINE,
        shadow_raised: Shadows::new([shadow([0.0, 0.0, 0.0, 1.0], tone(0.09))]),
        shadow_floating: floating(),
        shadow_overlay: overlay(),
        shadow_floating_pill: Shadows::new([
            shadow([0.0, 0.0, 0.0, 1.0], tone(0.09)),
            shadow([0.0, 2.0, 4.0, 0.0], tone(0.05)),
            shadow([0.0, 10.0, 24.0, -8.0], tone(0.18)),
        ]),
        shadow_primary: Shadows::new([]),
    }
}

fn floating() -> Shadows {
    Shadows::new([
        shadow([0.0, 1.0, 2.0, 0.0], tone(0.05)),
        shadow([0.0, 4.0, 8.0, 0.0], tone(0.05)),
        shadow([0.0, 12.0, 24.0, -4.0], tone(0.09)),
    ])
}

fn overlay() -> Shadows {
    Shadows::new([shadow([0.0, 16.0, 40.0, -12.0], tone(0.24))])
}
