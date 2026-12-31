use css::{Color, ColorScheme, FontWeight, Insets, RelativeLength, Shadows};

use super::*;
use crate::tokens::{
    Accent, AliasSources, Aliases, Backgrounds, Border, Component, Controls, Link, Selection,
    Semantic, Status, Syntax, Tag, Text, Tokens,
};

palette! {
    SLATE {
        "50" = 0xf3f3f3;
        "100" = 0xdcdcdc;
        "200" = 0xb8b8b8;
        "300" = 0x8c8c8c;
        "400" = 0x686868;
        "500" = 0x515151;
        "600" = 0x373737;
        "700" = 0x282828;
        "800" = 0x1e1e1e;
        "900" = 0x101010;
    }
}

const PAGE: Color = Color::rgb(0x1a1a19);
const SIDE: Color = Color::rgb(0x141413);
const BLOCK: Color = Color::rgb(0x222120);
const MENU: Color = Color::rgb(0x232221);
const CHIP: Color = Color::rgb(0x2a2928);
const RAISED_HOVER: Color = Color::rgb(0x333230);
const INK: Color = Color::rgb(0xf3f0e9);
const INK_HOVER: Color = Color::rgb(0xdedad1);
const QUIET: Color = Color::rgb(0xc4bfb5);
const MUTE: Color = Color::rgb(0xa29e95);
const FAINT: Color = Color::rgb(0x8a867d);
const DISABLED: Color = Color::rgb(0x6d6962);
const LINE: Color = Color::rgb(0x33312e);
const STRONG_LINE: Color = Color::rgb(0x5a5650);
const GREEN: Color = Color::rgb(0x87a878);
const PALE_GREEN: Color = Color::rgb(0xa9c89a);
const WINE: Color = Color::rgb(0xf0a3b4);
const RED: Color = Color::rgb(0xe0707b);
const OCHRE: Color = Color::rgb(0xcfae4f);
const PALE_OCHRE: Color = Color::rgb(0xe2c66f);
const PINK: Color = Color::rgb(0xef476f);
const CODE_RED: Color = Color::rgb(0xff7b75);
const CODE_BLUE: Color = Color::rgb(0xa2d5fc);
const CODE_GREEN: Color = Color::rgb(0xb2ceaa);
const CODE_PURPLE: Color = Color::rgb(0xd6a7fb);
const CODE_ORANGE: Color = Color::rgb(0xffa761);
const GREEN_GROUND: Color = Color::rgba(0x87a878, 0.17);

/// For what lies on the page and on the sidebar alike.
const fn tone(alpha: f32) -> Color {
    Color::rgba(0xf0ece2, alpha)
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
            surface_raised: CHIP,
            surface_raised_hover: RAISED_HOVER,
            hairline: tone(0.1),
            fill_quiet: tone(0.05),
            fill_quiet_strong: tone(0.1),
            fill_selected: tone(0.085),
        },
        tag: Tag {
            bg: CHIP,
            active_bg: GREEN_GROUND,
            text: QUIET,
            active_text: PALE_GREEN,
            font_size: RelativeLength::px(12.0),
            font_weight: FontWeight::NORMAL,
            border_radius: RelativeLength::px(6.0),
            padding: Insets::symmetric(RelativeLength::px(2.0), RelativeLength::px(7.0)),
        },
        heading: heading(INK, MUTE),
        markdown: markdown(
            INK,
            Color::rgba(0xef476f, 0.28),
            callouts(
                12.0,
                PAGE,
                &CalloutColors {
                    blue: (0x82b4f8, 0x589af5),
                    teal: (0x66d3ce, 0x3cc8c4),
                    green: (0x7cd193, 0x56c470),
                    orange: (0xf0b070, 0xec9842),
                    red: (0xfa9294, 0xf86064),
                    purple: (0xbca4fa, 0xa484fa),
                    grey: (0xb8b3a8, 0xbeb8ac),
                },
            ),
        ),
        sizing: sizing(),
        layout: layout(Shadows::new([shadow([0.0, 0.0, 0.0, 1.0], tone(0.09))])),
        aliases,
        color_scheme: ColorScheme::Dark,
    }
}

fn semantic() -> Semantic {
    Semantic {
        bg: Backgrounds {
            primary: PAGE,
            secondary: SIDE,
            tertiary: CHIP,
            elevated: MENU,
            hover: tone(0.05),
            active: tone(0.1),
            selected: tone(0.085),
            code: BLOCK,
            tag: CHIP,
        },
        selection: Selection {
            background: Color::rgba(0xef476f, 0.24),
            search_match: Color::rgba(0xef476f, 0.22),
            search_match_active: Color::rgba(0xef476f, 0.42),
        },
        text: Text {
            primary: INK,
            secondary: QUIET,
            muted: MUTE,
            disabled: DISABLED,
            placeholder: FAINT,
            on_accent: SIDE,
            caret: PINK,
        },
        accent: Accent {
            default: GREEN,
            hover: Color::rgb(0x97b688),
            active: PALE_GREEN,
            subtle: GREEN_GROUND,
            border: Color::rgb(0x4f6645),
            text: PALE_GREEN,
        },
        link: Link {
            default: WINE,
            hover: Color::rgb(0xf8c5d0),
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
        error: RED,
        error_bg: Color::rgb(0x2d1b1d),
        error_foreground: WINE,
        error_border: RED,
        error_on_solid: SIDE,
        success: GREEN,
        success_bg: GREEN_GROUND,
        success_foreground: PALE_GREEN,
        success_border: GREEN,
        success_on_solid: SIDE,
        warning: OCHRE,
        warning_bg: Color::rgb(0x2a2412),
        warning_foreground: PALE_OCHRE,
        warning_border: OCHRE,
        warning_on_solid: SIDE,
    }
}

fn component() -> Component {
    Component {
        btn_primary_bg: INK,
        btn_primary_text: PAGE,
        btn_primary_hover: INK_HOVER,
        input_bg: tone(0.07),
        input_border: Color::TRANSPARENT,
        input_focus_ring: GREEN,
        menu_bg: MENU,
        menu_border: tone(0.1),
        menu_shadow: floating(),
        menu_hover: tone(0.085),
        modal_bg: MENU,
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
        tab_active_bg: tone(0.12),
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
            shadow([0.0, 2.0, 4.0, 0.0], Color::rgba(0x000000, 0.3)),
            shadow([0.0, 10.0, 24.0, -8.0], Color::rgba(0x000000, 0.6)),
        ]),
        shadow_primary: Shadows::new([]),
    }
}

fn floating() -> Shadows {
    Shadows::new([
        shadow([0.0, 4.0, 8.0, 0.0], Color::rgba(0x000000, 0.3)),
        shadow([0.0, 12.0, 24.0, -4.0], Color::rgba(0x000000, 0.45)),
    ])
}

fn overlay() -> Shadows {
    Shadows::new([shadow([0.0, 16.0, 40.0, -12.0], Color::rgba(0x000000, 0.7))])
}
