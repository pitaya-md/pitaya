mod ink;
mod paper;

use std::sync::{Arc, LazyLock};

use css::{
    Color, ColorScheme, FontFamilies, FontFamily, FontWeight, GenericFamily, LineHeight,
    RelativeLength, Shadow, Shadows,
};

use crate::Theme;
use crate::hooks::HookStyles;
use crate::icons::ThemeIcons;
use crate::tokens::{
    Callout, Callouts, EditorTypography, Fonts, Heading, Layout, Markdown, Primitive, Scale,
    Sizing, Typography, UiTypography,
};

static PAPER: LazyLock<Theme> = LazyLock::new(|| Theme {
    name: "paper".into(),
    display_name: "Paper (Light)".into(),
    is_dark: false,
    tokens: paper::tokens(),
    hooks: HookStyles::default(),
    icons: ThemeIcons::new(),
    pictures: Vec::new(),
    own_variables: Arc::default(),
});

static INK: LazyLock<Theme> = LazyLock::new(|| Theme {
    name: "ink".into(),
    display_name: "Ink (Dark)".into(),
    is_dark: true,
    tokens: ink::tokens(),
    hooks: HookStyles::default(),
    icons: ThemeIcons::new(),
    pictures: Vec::new(),
    own_variables: Arc::default(),
});

impl Theme {
    /// The built-in theme for a scheme, Paper or Ink. Community themes start from it too.
    pub fn builtin(scheme: ColorScheme) -> &'static Self {
        match scheme {
            ColorScheme::Light => &PAPER,
            ColorScheme::Dark => &INK,
        }
    }
}

/// Scales for community themes. The built-in themes have colors of their own.
macro_rules! palette {
    ($($scale:ident { $($step:literal = $hex:literal;)* })*) => {$(
        const $scale: &[(&str, Color)] = &[$(($step, Color::rgb($hex)),)*];
    )*};
}
use palette;

palette! {
    MIST {
        "50" = 0xfbfbfc;
        "100" = 0xf5f5f7;
        "150" = 0xeeeef1;
        "200" = 0xe5e6eb;
        "300" = 0xd2d4dc;
        "400" = 0xb5b8c4;
        "500" = 0x8b8f9d;
        "600" = 0x6a6d7c;
        "700" = 0x4d5060;
        "800" = 0x303342;
        "900" = 0x1f222c;
        "950" = 0x11131a;
    }
    STONE {
        "50" = 0xfcfcfb;
        "100" = 0xf6f5f3;
        "150" = 0xeeece9;
        "200" = 0xe8e5e1;
        "300" = 0xdcd8d2;
        "400" = 0xb8b2ab;
        "500" = 0x8a847d;
        "600" = 0x57534e;
        "700" = 0x44403c;
        "800" = 0x1c1917;
        "900" = 0x141210;
        "950" = 0x0c0a09;
    }
    ROSE {
        "50" = 0xfff1f2;
        "100" = 0xffe4e6;
        "200" = 0xfecdd3;
        "300" = 0xfda4af;
        "400" = 0xfb7185;
        "500" = 0xf43f5e;
        "600" = 0xe11d48;
        "700" = 0xbe123c;
    }
    ROSE_DARK {
        "900" = 0x3a101a;
        "800" = 0x74122f;
        "400" = 0xfb7185;
        "300" = 0xfda4af;
        "200" = 0xfecdd3;
    }
    RED {
        "100" = 0xfdeaea;
        "400" = 0xd45e6a;
        "600" = 0xa83848;
        "d-900" = 0x220a12;
    }
    GREEN {
        "100" = 0xeaf4f0;
        "400" = 0x4a9b7a;
        "d-900" = 0x0a1e16;
    }
    YELLOW {
        "100" = 0xf9f4e8;
        "400" = 0xb89b3a;
        "d-900" = 0x1a1608;
    }
}

fn primitive(slate: &[(&str, Color)]) -> Primitive {
    let scale = |steps: &[(&str, Color)]| steps.iter().copied().collect::<Scale>();
    Primitive {
        stone: scale(STONE),
        mist: scale(MIST),
        ink: scale(slate),
        slate: scale(slate),
        amber: scale(ROSE),
        rose: scale(ROSE),
        amber_dark: scale(ROSE_DARK),
        rose_dark: scale(ROSE_DARK),
        red: scale(RED),
        green: scale(GREEN),
        yellow: scale(YELLOW),
    }
}

fn families<const N: usize>(
    first: GenericFamily,
    names: [&str; N],
    last: GenericFamily,
) -> FontFamilies {
    let names = names.into_iter().map(|name| FontFamily::Named(name.into()));
    FontFamilies::new(
        FontFamily::Generic(first),
        names.chain([FontFamily::Generic(last)]),
    )
}

fn fonts() -> Fonts {
    let system = families(
        GenericFamily::SystemUi,
        ["-apple-system", "BlinkMacSystemFont", "Segoe UI"],
        GenericFamily::SansSerif,
    );
    Fonts {
        ui: system.clone(),
        editor: system,
        mono: families(
            GenericFamily::UiMonospace,
            [
                "SF Mono",
                "JetBrains Mono",
                "Menlo",
                "Monaco",
                "Consolas",
                "Liberation Mono",
            ],
            GenericFamily::Monospace,
        ),
    }
}

fn code_fonts() -> FontFamilies {
    let fallbacks = ["Monaco", "Consolas", "Liberation Mono", "Courier New"]
        .map(|name| FontFamily::Named(name.into()))
        .into_iter()
        .chain([FontFamily::Generic(GenericFamily::Monospace)]);
    FontFamilies::new(FontFamily::Named("Menlo".into()), fallbacks)
}

fn typography() -> Typography {
    Typography {
        normal_weight: FontWeight::NORMAL,
        ui: UiTypography {
            font_weight: FontWeight::NORMAL,
            line_height: LineHeight::Number(1.54),
        },
        editor: EditorTypography {
            font_weight: FontWeight::NORMAL,
            line_height: LineHeight::Px(25.0),
        },
    }
}

fn heading(color: Color, quiet: Color) -> Heading {
    Heading {
        font_weight: FontWeight::SEMIBOLD,
        inline_title_margin_bottom: RelativeLength::px(18.0),
        h1_font_size: RelativeLength::em(20.0 / 14.0),
        h2_font_size: RelativeLength::em(16.0 / 14.0),
        h3_font_size: RelativeLength::em(1.0),
        h4_font_size: RelativeLength::em(1.0),
        h5_font_size: RelativeLength::em(13.0 / 14.0),
        h6_font_size: RelativeLength::em(13.0 / 14.0),
        h1_color: color,
        h2_color: color,
        h3_color: color,
        h4_color: quiet,
        h5_color: color,
        h6_color: quiet,
    }
}

fn markdown(inline_code_color: Color, highlight_color: Color, callouts: Callouts) -> Markdown {
    Markdown {
        content_width: RelativeLength::px(736.0),
        content_gutter: RelativeLength::px(48.0),
        block_radius: RelativeLength::px(12.0),
        block_spacing: RelativeLength::em(1.0),
        code_font_family: code_fonts(),
        code_font_size: RelativeLength::px(15.0),
        code_padding_inline: RelativeLength::px(23.0),
        code_padding_block: RelativeLength::px(9.0),
        callout_padding_block: RelativeLength::px(14.0),
        callout_padding_inline_start: RelativeLength::px(27.0),
        callout_padding_inline_end: RelativeLength::px(18.0),
        inline_code_color,
        link_mark_color: Color::TRANSPARENT,
        highlight_color,
        callouts,
    }
}

/// The text and the ground of a callout, whose background holds `share` percent of the ground over
/// `surface`.
struct CalloutColors {
    blue: (u32, u32),
    teal: (u32, u32),
    green: (u32, u32),
    orange: (u32, u32),
    red: (u32, u32),
    purple: (u32, u32),
    grey: (u32, u32),
}

fn callouts(share: f32, surface: Color, colors: &CalloutColors) -> Callouts {
    [
        ("note", colors.blue),
        ("abstract", colors.teal),
        ("info", colors.blue),
        ("todo", colors.blue),
        ("tip", colors.teal),
        ("success", colors.green),
        ("question", colors.orange),
        ("warning", colors.orange),
        ("failure", colors.red),
        ("danger", colors.red),
        ("bug", colors.red),
        ("example", colors.purple),
        ("quote", colors.grey),
    ]
    .into_iter()
    .map(|(kind, (text, ground))| {
        let callout = Callout {
            color: Color::rgb(text),
            background_color: Color::rgb(ground).mix(surface, share),
        };
        (kind, callout)
    })
    .collect()
}

fn sizing() -> Sizing {
    Sizing {
        radius: RelativeLength::px(12.0),
        ui_font_size: RelativeLength::px(13.0),
        editor_font_size: RelativeLength::px(16.0),
        editor_line_height: LineHeight::Px(25.0),
        editor_paragraph_spacing: RelativeLength::em(1.0),
    }
}

fn layout(workspace_card_shadow: Shadows) -> Layout {
    let px = RelativeLength::px;
    Layout {
        settings_group_radius: px(14.0),
        settings_row_height: px(44.0),
        settings_row_inset: px(14.0),
        settings_row_inset_icon: px(52.0),
        settings_row_icon: px(28.0),
        button_height_xs: px(24.0),
        button_height_sm: px(28.0),
        button_height_md: px(32.0),
        button_height_lg: px(44.0),
        control_height_sm: px(28.0),
        control_height_md: px(32.0),
        control_height_lg: px(44.0),
        input_height_md: px(32.0),
        row_height: px(28.0),
        row_radius: px(8.0),
        workspace_card_radius: px(18.0),
        workspace_card_shadow,
        titlebar_height: px(42.0),
        scrollbar_width: px(12.0),
        scrollbar_radius: px(3.0),
    }
}

fn shadow([offset_x, offset_y, blur, spread]: [f32; 4], color: Color) -> Shadow {
    Shadow {
        color,
        offset_x,
        offset_y,
        blur,
        spread,
        inset: false,
    }
}
