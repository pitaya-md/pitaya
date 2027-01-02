//! What moves in the conversation. Nothing does for a person who asks the system for less motion.

use std::{f32::consts::TAU, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, Div, ElementId, InteractiveElement, IntoElement,
    ParentElement, Role, StatefulInteractiveElement, Styled, div, ease_out_quint, px,
};
use language::tr;
use ui::{ThemeContext, rems_from_px};

pub(crate) const ARRIVAL: Duration = Duration::from_millis(280);
const RISE: f32 = 10.;
const WAVE: Duration = Duration::from_millis(1200);
const FRAMES: f32 = 30.;
const DOTS: usize = 3;
/// The time between two parts of a short text that arrives.
const TYPING: Duration = Duration::from_millis(32);
/// Each part lays out the whole text again, so every so many letters add a [`TYPING`] to the wait.
const SLOWER_EVERY: usize = 2_000;
/// Which share of the text that shows comes with each part at least.
const GROWTH: usize = 250;
/// Which share of the text that is left comes with each part, so that it never falls behind.
const SHARE: usize = 6;
/// How many words a part grows at most to end outside bold text or a link.
const MOST_AHEAD: usize = 40;

/// Fades in and rises to its place, which it takes from the start.
pub(crate) fn arrive(id: impl Into<ElementId>, element: Div) -> AnyElement {
    let arrival = Animation::new(ARRIVAL).with_easing(ease_out_quint());
    element
        .relative()
        .with_animation(id, arrival, |element, part| {
            element.opacity(part).top(px(RISE * (1. - part)))
        })
        .into_any_element()
}

/// How bright a part of a wave is, from 0 to 1.
fn wave(time: f32, behind: f32) -> f32 {
    0.5 - 0.5 * ((time - behind) * TAU).cos()
}

/// The three dots of someone who is about to write.
pub(crate) fn thinking(cx: &App) -> impl IntoElement + use<> {
    let colors = &cx.theme().colors;
    let color = colors.text_secondary;
    let dots = Animation::new(WAVE).repeat().with_max_fps(FRAMES);
    div()
        .id("pip-thinking")
        .role(Role::ProgressIndicator)
        .aria_label(tr!("Pip is thinking"))
        .flex()
        .flex_none()
        .items_center()
        .gap(rems_from_px(5.))
        .h(rems_from_px(34.))
        .px(rems_from_px(14.))
        .rounded_full()
        .bg(colors.fill_quiet)
        .with_animation("dots", dots, move |bubble, time| {
            bubble.children((0..DOTS).map(|dot| {
                let part = wave(time, dot as f32 * 0.16);
                div()
                    .size(rems_from_px(6.))
                    .rounded_full()
                    .bg(color.opacity(0.35 + 0.55 * part))
                    .relative()
                    .top(px(-2. * part))
            }))
        })
}

/// Text about something that runs now. It breathes.
pub(crate) fn breathing(id: impl Into<ElementId>, text: impl IntoElement) -> impl IntoElement {
    let breath = Animation::new(WAVE).repeat().with_max_fps(FRAMES);
    div()
        .id("pip-working")
        .role(Role::ProgressIndicator)
        .aria_label(tr!("Pip is working"))
        .child(text)
        .with_animation(id, breath, |text, time| {
            text.opacity(1. - 0.5 * wave(time, 0.))
        })
}

/// The time until the next part of a text of which `shown` letters show.
pub(crate) fn typing(shown: usize) -> Duration {
    TYPING * u32::try_from(1 + shown / SLOWER_EVERY).unwrap_or(u32::MAX)
}

/// How much of `text` shows after `shown`. It ends after a word, and not inside bold text or a link,
/// whose marks would show for a moment.
pub(crate) fn next_part(text: &str, shown: usize) -> usize {
    let least = shown + ((text.len() - shown) / SHARE).max(1 + shown / GROWTH);
    let spaces = text
        .char_indices()
        .filter(|(place, letter)| *place >= least && letter.is_whitespace());
    let mut ends = spaces.map(|(place, _)| place).chain([text.len()]);
    let first = ends.next().unwrap_or(text.len());
    let mut ends = [first].into_iter().chain(ends).take(MOST_AHEAD);
    ends.find(|end| is_closed(&text[..*end])).unwrap_or(first)
}

fn is_closed(text: &str) -> bool {
    let line = text.rsplit('\n').next().unwrap_or(text);
    let is_even = |mark| line.matches(mark).count() % 2 == 0;
    is_even("*") && is_even("`") && line.matches('[').count() == line.matches(']').count()
}

#[cfg(test)]
mod tests {
    use super::next_part;

    #[test]
    fn every_part_moves_on_and_ends_at_a_whole_word() {
        for text in [
            "São **dois** dias, [[Por que]] não?\n\n* a *b",
            "**é",
            "word",
        ] {
            let mut shown = 0;
            while shown < text.len() {
                let next = next_part(text, shown);
                assert!(next > shown);
                assert!(next == text.len() || text[next..].starts_with(char::is_whitespace));
                shown = next;
            }
        }
        assert_eq!(next_part("a [[b c]] d", 1), "a [[b c]]".len());
    }
}
