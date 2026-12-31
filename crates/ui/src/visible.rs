//! What shows where the keyboard is, or which row is selected, stays visible with every theme.

use gpui::{FontWeight, Hsla, StyleRefinement};
use theme::Tokens;

use crate::control::over;
use crate::hook_style::{LEAST_CONTRAST, drawn_colors, hsla, is_readable};
use css::Gradient;

/// How far apart two backgrounds are at least, as a share of the strongest channel.
pub(crate) const LEAST_DIFFERENCE: f32 = 0.03;
/// As [`LEAST_DIFFERENCE`], for thin strokes of text.
const LEAST_TEXT_DIFFERENCE: f32 = 0.25;
pub(crate) const LEAST_RING_CONTRAST: f32 = 1.5;
const LEAST_FAINT_CONTRAST: f32 = 1.5;

pub fn css_color(color: Hsla) -> css::Color {
    let color = color.to_rgb();
    css::Color {
        red: color.r,
        green: color.g,
        blue: color.b,
        alpha: color.a,
    }
}

pub(crate) fn difference(one: Hsla, other: Hsla) -> f32 {
    let (one, other) = (one.to_rgb(), other.to_rgb());
    let red = (one.r - other.r).abs();
    let green = (one.g - other.g).abs();
    red.max(green).max((one.b - other.b).abs())
}

/// `text`, or black or white where `text` is hard to read on `ground`. For small text on a color of
/// the theme, which an imported theme may have chosen for marks only.
pub fn readable_on(text: Hsla, ground: Hsla) -> Hsla {
    const LEAST_READABLE: f32 = 4.5;
    let ground = css_color(ground);
    if css_color(over(hsla(ground), text)).contrast(ground) >= LEAST_READABLE {
        text
    } else {
        hsla(ground.readable_ink())
    }
}

/// The colors that something lies on, from one end to the other.
pub(crate) type Ground = [Hsla; 5];

/// `ring`, or black or white where `ring` cannot be seen on `ground`.
pub(crate) fn ring_on(ring: Hsla, ground: Hsla) -> Hsla {
    let ground = css_color(ground);
    let shown = css_color(over(hsla(ground), ring));
    if shown.contrast(ground) >= LEAST_RING_CONTRAST {
        ring
    } else {
        hsla(ground.readable_ink())
    }
}

/// The colors of a ring from the outside in. A gradient can have no color that is seen on all of it,
/// and gets a white ring with a black one inside.
pub(crate) fn rings_on(ring: Hsla, ground: &Ground) -> Vec<Hsla> {
    let is_seen = |ring: Hsla| ground.iter().all(|ground| ring_on(ring, *ground) == ring);
    let mut choices = [ring, ring_on(ring, ground[0]), gpui::black(), gpui::white()].into_iter();
    match choices.find(|ring| is_seen(*ring)) {
        Some(ring) => vec![ring],
        None => vec![gpui::white(), gpui::black()],
    }
}

/// Changes the backgrounds of the interface that leave its text unreadable, such as when a person
/// gives both one color. Notes keep what the theme says.
pub(crate) fn make_readable(tokens: &mut Tokens) {
    let semantic = &mut tokens.semantic;
    let text = semantic.text.primary;
    let ink = text.readable_ink();
    let page = &mut semantic.bg.primary;
    let is_page_new = !is_readable(text, *page);
    if is_page_new {
        *page = ink;
    }
    let page = semantic.bg.primary;
    let component = &mut tokens.component;
    let controls = &mut tokens.controls;
    for ground in [
        &mut semantic.bg.secondary,
        &mut semantic.bg.elevated,
        &mut component.sidebar_bg,
        &mut component.settings_group_bg,
        &mut component.input_bg,
        &mut component.menu_bg,
        &mut component.modal_bg,
        &mut controls.surface_raised,
    ] {
        if !is_readable(text, blend(*ground, page)) {
            *ground = ink;
        }
    }
    // A theme can give what is chosen or pointed at a strong color with a text of its own.
    if is_page_new {
        for highlight in [
            &mut component.menu_hover,
            &mut controls.surface_raised_hover,
            &mut controls.fill_quiet,
            &mut controls.fill_quiet_strong,
            &mut controls.fill_selected,
        ] {
            if !is_readable(text, blend(*highlight, page)) {
                *highlight = text.mix(ink, 15.);
            }
        }
    }
    for faint in [
        &mut semantic.text.secondary,
        &mut semantic.text.muted,
        &mut semantic.text.placeholder,
        &mut semantic.accent.text,
        &mut tokens.status.error_foreground,
    ] {
        let shown = blend(*faint, page);
        if shown.contrast(page) < LEAST_FAINT_CONTRAST {
            *faint = shown.readable_on(page, LEAST_CONTRAST);
        }
    }
}

fn blend(color: css::Color, ground: css::Color) -> css::Color {
    css_color(over(hsla(ground), hsla(color)))
}

/// The background of an element that lies on `page`.
pub(crate) fn ground(
    style: &StyleRefinement,
    gradient: Option<Gradient>,
    mut page: Ground,
) -> Ground {
    let fill = style.background.as_ref().and_then(|fill| fill.color());
    let solid = fill.and_then(|fill| fill.as_solid());
    let samples = gradient.map(|gradient| drawn_colors(gradient).map(hsla));
    if let Some(fills) = solid.map(|fill| [fill; 5]).or(samples) {
        for (page, fill) in page.iter_mut().zip(fills) {
            *page = over(*page, fill);
        }
    }
    page
}

/// Whether a selected row looks different from the others, with what each of them lies on.
pub(crate) fn stands_out(
    (selected, ground): (&StyleRefinement, Ground),
    (other, other_ground): (&StyleRefinement, Ground),
) -> bool {
    let weight = |style: &StyleRefinement| style.text.font_weight.unwrap_or(FontWeight::NORMAL);
    let grounds = ground.into_iter().zip(other_ground);
    let is_other_ground = grounds
        .into_iter()
        .any(|(one, other)| difference(one, other) >= LEAST_DIFFERENCE);
    let texts = selected.text.color.zip(other.text.color);
    let has_border = selected.border_color.is_some_and(|color| color.a > 0.)
        && (&selected.border_widths, selected.border_color)
            != (&other.border_widths, other.border_color);
    is_other_ground
        || texts.is_some_and(|(one, other)| difference(one, other) >= LEAST_TEXT_DIFFERENCE)
        || weight(selected) != weight(other)
        || has_border
}

#[cfg(test)]
mod tests {
    use gpui::{Styled, black, transparent_black, white};

    use css::ColorScheme;
    use theme::Theme;

    use super::*;

    #[test]
    fn a_ring_is_never_in_the_color_of_what_it_is_on() {
        let accent = gpui::rgb(0x7c3aed).into();
        assert_eq!(ring_on(accent, white()), accent);
        for hidden in [transparent_black(), white(), white().opacity(0.5)] {
            assert_ne!(ring_on(hidden, white()), hidden);
        }
        assert_ne!(ring_on(accent, accent), accent);
    }

    #[test]
    fn a_selected_row_needs_a_look_of_its_own() {
        let row = |fill: Hsla| StyleRefinement::default().bg(fill).text_color(black());
        let is_apart = |one: &StyleRefinement, other: &StyleRefinement| {
            let on_page = |style| ground(style, None, [white(); 5]);
            stands_out((one, on_page(one)), (other, on_page(other)))
        };
        assert!(!is_apart(&row(white()), &row(transparent_black())));
        assert!(!is_apart(&row(black().opacity(0.01)), &row(white())));
        assert!(is_apart(&row(black().opacity(0.06)), &row(white())));
        let bold = row(white()).font_weight(FontWeight::BOLD);
        assert!(is_apart(&bold, &row(white())));
    }

    #[test]
    fn a_ring_is_seen_on_all_of_a_gradient() {
        let accent = gpui::rgb(0x7c3aed).into();
        assert_eq!(rings_on(accent, &[white(); 5]), [accent]);
        let to_accent = [white(), white(), accent, accent, accent];
        assert_eq!(rings_on(accent, &to_accent), [black()]);
        let through_accent = [white(), white(), accent, black(), black()];
        assert_eq!(rings_on(accent, &through_accent), [white(), black()]);
    }

    #[test]
    fn a_gradient_counts_with_the_colors_that_are_drawn() {
        let stop = |channel: f32| css::GradientStop {
            color: css_color(gpui::hsla(0., 0., channel, 1.)),
            position: 1. - channel,
        };
        let drawn = drawn_colors(Gradient {
            angle: 180.,
            from: stop(1.),
            to: stop(0.),
        });
        let middle = if cfg!(target_os = "linux") { 55 } else { 128 };
        let greys = drawn.map(|color| color.to_rgba8()[0]);
        assert_eq!([greys[0], greys[2], greys[4]], [255, middle, 0]);
    }

    #[test]
    fn the_built_in_looks_stay_as_they_are() {
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            let builtin = Theme::builtin(scheme);
            for theme in [builtin.clone(), builtin.with_more_contrast()] {
                let mut tokens = theme.tokens.clone();
                make_readable(&mut tokens);
                assert_eq!(tokens, theme.tokens);
            }
        }
    }
}
