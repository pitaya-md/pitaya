//! What moves on the page and in the screens of an account. It says what happens and never holds
//! anything back: what a person can press works from the first frame. Nothing moves for a person
//! who asks the system for less motion.

use std::{f32::consts::TAU, ops::Range, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, Div, HighlightStyle, InteractiveElement,
    Interactivity, IntoElement, ParentElement, SharedString, SpringAnimation, SpringConfig, Styled,
    StyledText, div, ease_out_quint, prelude::FluentBuilder, px, relative,
};
use ui::{IconName, ThemeContext, rems_from_px};

use crate::pieces::{PICTURE, tile};

pub(crate) const ARRIVAL: Duration = Duration::from_millis(280);
pub(crate) const WAVE: Duration = Duration::from_millis(1200);
pub(crate) const FRAMES: f32 = 30.;
/// How much later each part of a screen comes than the one above it.
const STAGGER: Duration = Duration::from_millis(40);
const MOST_STAGGERED: usize = 5;
/// A wait that is over sooner never shows.
const PATIENCE: Duration = Duration::from_millis(200);
const RISE: f32 = 10.;
const SLIDE: f32 = 20.;
const SHAKE: f32 = 6.;
const NOTES: usize = 2;
/// It never goes past where it ends.
const FILLING: SpringConfig = SpringConfig::new(120., 22., 1.);

/// One of the screens that a person goes through, and where they come from.
#[derive(Clone, Copy, Default)]
pub struct Step {
    number: usize,
    way: Way,
}

#[derive(Clone, Copy, Default)]
enum Way {
    #[default]
    Up,
    Forward,
    Back,
}

impl Step {
    pub fn go_on(&mut self) {
        self.number += 1;
        self.way = Way::Forward;
    }

    /// Says that the step which was just taken leads back.
    pub fn turn_back(&mut self) {
        self.way = Way::Back;
    }
}

/// A screen, whose parts arrive one after the other.
pub struct Screen {
    body: Div,
    parts: Vec<AnyElement>,
    is_waiting: bool,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            body: div().max_w_full().flex().flex_col().items_center(),
            parts: Vec::new(),
            is_waiting: false,
        }
    }
}

impl Screen {
    /// A screen that is there until something answers. What comes after it arrives as a step.
    pub fn waiting(mut self) -> Self {
        self.is_waiting = true;
        self
    }

    pub fn arrive(self, step: Step) -> impl IntoElement {
        let is_waiting = self.is_waiting;
        let parts = self
            .parts
            .into_iter()
            .enumerate()
            .map(move |(index, part)| {
                let delay = match is_waiting {
                    true => PATIENCE,
                    false => STAGGER * index.min(MOST_STAGGERED) as u32,
                };
                let part = div()
                    .relative()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(part);
                part.with_animation(index, arrival(delay), move |part, here| {
                    let left = 1. - here;
                    let part = part.opacity(here);
                    match step.way {
                        _ if is_waiting => part,
                        Way::Up => part.top(px(RISE * left)),
                        Way::Forward => part.left(px(SLIDE * left)),
                        Way::Back => part.left(px(-SLIDE * left)),
                    }
                })
            });
        let name = if is_waiting { "wait" } else { "step" };
        self.body.id((name, step.number)).children(parts)
    }
}

impl ParentElement for Screen {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.parts.extend(elements);
    }
}

impl InteractiveElement for Screen {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.body.interactivity()
    }
}

impl FluentBuilder for Screen {}

/// From 0 to 1, after a while.
pub(crate) fn arrival(delay: Duration) -> Animation {
    let all = delay + ARRIVAL;
    let start = delay.div_duration_f32(all);
    let ease = ease_out_quint();
    Animation::new(all).with_easing(move |time| ease(within(time, start..1.)))
}

/// How far `time` is through a part of an animation, from 0 to 1.
pub(crate) fn within(time: f32, part: Range<f32>) -> f32 {
    ((time - part.start) / (part.end - part.start)).clamp(0., 1.)
}

/// Shakes a field each time that what is in it was wrong.
pub fn refused(times: usize, field: Div) -> AnyElement {
    if times == 0 {
        return field.into_any_element();
    }
    let shake = Animation::new(ARRIVAL);
    field
        .relative()
        .with_animation(("refused", times), shake, |field, time| {
            field.left(px(SHAKE * (1. - time) * (time * TAU * 2.).sin()))
        })
        .into_any_element()
}

/// A long key, whose groups show one after the other in the place that they have from the start.
pub fn spelled(key: &SharedString, words: Div) -> impl IntoElement + use<> {
    let mut end = 0;
    let groups: Vec<_> = key
        .split_inclusive('-')
        .map(|group| {
            let start = end;
            end += group.len();
            start..end
        })
        .collect();
    let all = STAGGER * groups.len() as u32 + ARRIVAL;
    let key = key.clone();
    words.with_animation("spelled", Animation::new(all), move |words, time| {
        let now = all.mul_f32(time);
        let groups = groups.iter().enumerate().map(|(index, group)| {
            let since = now.saturating_sub(STAGGER * index as u32);
            let here = ease_out_quint()(since.div_duration_f32(ARRIVAL).min(1.));
            let style = HighlightStyle {
                fade_out: Some(1. - here),
                ..HighlightStyle::default()
            };
            (group.clone(), style)
        });
        words.child(StyledText::new(key.clone()).with_highlights(groups))
    })
}

/// The picture of a download: notes fall into it while they come.
pub fn falling(is_coming: bool, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let (paper, edge, ink) = (colors.background, colors.border_strong, colors.accent);
    let notes = (is_coming && !cx.reduce_motion()).then(|| {
        let fall = Animation::new(WAVE).repeat().with_max_fps(FRAMES);
        div()
            .absolute()
            .inset_0()
            .with_animation("notes", fall, move |notes, time| {
                notes.children((0..NOTES).map(|note| {
                    let part = (time + note as f32 / NOTES as f32).fract();
                    let shows = within(part, 0.0..0.25).min(1. - within(part, 0.75..1.));
                    let line = |color| div().h(px(1.)).w_full().bg(color);
                    div()
                        .absolute()
                        .left(rems_from_px(11.))
                        .top(rems_from_px(-38. + 46. * part * part))
                        .w(rems_from_px(14.))
                        .h(rems_from_px(17.))
                        .p(rems_from_px(3.))
                        .flex()
                        .flex_col()
                        .gap(rems_from_px(2.))
                        .rounded(rems_from_px(3.))
                        .border_1()
                        .border_color(edge)
                        .bg(paper)
                        .opacity(shows)
                        .child(line(ink))
                        .child(line(edge))
                        .child(line(edge))
                }))
            })
    });
    let tile = tile(IconName::Download, PICTURE, true, cx);
    let ground = tile_ground().children(notes);
    ground.child(tile.relative())
}

/// The picture of something that is here now.
pub fn here(cx: &App) -> Div {
    let tile = tile(IconName::CircleCheck, PICTURE, true, cx);
    tile_ground().child(
        tile.with_animation("here", arrival(Duration::ZERO), |tile, part| {
            tile.opacity(part)
                .size(rems_from_px(PICTURE * (0.6 + 0.4 * part)))
        }),
    )
}

/// The place of a picture, for one that moves in it.
fn tile_ground() -> Div {
    div()
        .relative()
        .size(rems_from_px(PICTURE))
        .mb(rems_from_px(12.))
        .flex()
        .items_center()
        .justify_center()
}

/// A bar that runs after `share`, which goes from 0 to 1.
pub fn filling(share: f32, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let spring = SpringAnimation::new(FILLING).to(share).from(0.);
    div()
        .h(rems_from_px(6.))
        .rounded_full()
        .overflow_hidden()
        .bg(colors.fill_quiet_strong)
        .child(div().h_full().rounded_full().bg(colors.accent).with_spring(
            "share",
            spring,
            |bar, share| bar.w(relative(share)),
        ))
}
