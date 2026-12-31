//! The way between two places that talk to each other, such as the browser and the app.

use std::{ops::Range, time::Duration};

use gpui::{
    Animation, AnimationExt, App, Div, Hsla, IntoElement, ParentElement, Styled, div, ease_in_out,
    ease_out_quint, relative,
};
use ui::{Icon, IconName, ThemeContext, rems_from_px};

use crate::{
    motion::{FRAMES, WAVE, arrival, within},
    pieces::{PICTURE, own_tile, tile},
};

const LENGTH: f32 = 64.;
const POINTS: usize = 9;
const THICKNESS: f32 = 2.;
const MESSAGE: f32 = 6.;
const MESSAGES: usize = 2;
/// A check or a cross at the corner of a tile.
const BADGE: f32 = 14.;

/// How long the picture of the return stays before the one of the next screen takes its place.
const RETURN: Duration = Duration::from_millis(920);
const NOTICED: Range<f32> = 0.1..0.4;
const LEAVES: Range<f32> = 0.68..0.84;
const FOLLOWS: Range<f32> = 0.78..1.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Talk {
    Quiet,
    /// One of them waits for the other.
    Waiting,
    /// The answer is there.
    Answered,
    Failed,
}

/// From the browser to the app.
pub fn from_browser(talk: Talk, cx: &App) -> Div {
    bridge(IconName::Globe, own_tile(cx), way(talk, cx), cx)
}

/// From this computer to a server.
pub fn to_server(talk: Talk, cx: &App) -> Div {
    let has_failed = talk == Talk::Failed;
    let server = tile(IconName::Server, PICTURE, !has_failed, cx);
    let colors = &cx.theme().colors;
    let (color, edge) = (colors.warning_text, colors.background);
    let warning = has_failed.then(|| badge(IconName::Close, color, edge, 1.));
    let server = server.relative().children(warning);
    bridge(IconName::Laptop, server, way(talk, cx), cx)
}

/// The person is back from the browser. The picture says so, and then turns into `icon`, which
/// stands for what comes now.
pub fn returned(icon: IconName, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let (color, edge) = (colors.success_text, colors.background);
    let app = own_tile(cx).relative().with_animation(
        "check",
        Animation::new(RETURN),
        move |app, time| {
            let part = ease_out_quint()(within(time, NOTICED));
            app.child(badge(IconName::Check, color, edge, part))
        },
    );
    let whole = points(cx).child(done(color).w_full());
    let before = bridge(IconName::Globe, app, whole, cx)
        .mb_0()
        .with_animation("before", Animation::new(RETURN), |before, time| {
            before.opacity(1. - within(time, LEAVES))
        });
    let after = tile(icon, PICTURE, true, cx).absolute().with_animation(
        "after",
        Animation::new(RETURN),
        |after, time| after.opacity(within(time, FOLLOWS)),
    );
    div()
        .relative()
        .mb(rems_from_px(12.))
        .flex()
        .items_center()
        .justify_center()
        .child(before)
        .child(after)
}

fn bridge(from: IconName, to: impl IntoElement, way: Div, cx: &App) -> Div {
    div()
        .mb(rems_from_px(12.))
        .flex()
        .items_center()
        .gap(rems_from_px(8.))
        .child(tile(from, PICTURE, false, cx))
        .child(way)
        .child(to)
}

fn points(cx: &App) -> Div {
    let color = cx.theme().colors.border_strong;
    div()
        .relative()
        .w(rems_from_px(LENGTH))
        .h(rems_from_px(THICKNESS))
        .flex()
        .justify_between()
        .children((0..POINTS).map(|_| div().size(rems_from_px(THICKNESS)).rounded_full().bg(color)))
}

fn done(color: Hsla) -> Div {
    let line = div().absolute().left_0().top_0().h_full();
    line.rounded_full().bg(color)
}

fn way(talk: Talk, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let points = points(cx);
    match talk {
        Talk::Quiet | Talk::Failed => points,
        Talk::Waiting => {
            let color = colors.accent;
            let walk = Animation::new(WAVE).repeat().with_max_fps(FRAMES);
            let messages = div().absolute().inset_0();
            points.child(messages.with_animation("messages", walk, move |way, time| {
                way.children((0..MESSAGES).map(|message| {
                    let part = (time + message as f32 / MESSAGES as f32).fract();
                    let shows = within(part, 0.0..0.2).min(1. - within(part, 0.8..1.));
                    div()
                        .absolute()
                        .left(rems_from_px((LENGTH - MESSAGE) * ease_in_out(part)))
                        .top(rems_from_px((THICKNESS - MESSAGE) / 2.))
                        .size(rems_from_px(MESSAGE))
                        .rounded_full()
                        .bg(color)
                        .opacity(shows)
                }))
            }))
        }
        Talk::Answered => {
            let line = done(colors.success_text);
            points.child(
                line.with_animation("answer", arrival(Duration::ZERO), |line, part| {
                    line.w(relative(part))
                }),
            )
        }
    }
}

/// `part` goes from 0 to 1 while it comes.
fn badge(icon: IconName, color: Hsla, edge: Hsla, part: f32) -> Div {
    let size = BADGE * (0.6 + 0.4 * part);
    let place = -4. + (BADGE - size) / 2.;
    div()
        .absolute()
        .right(rems_from_px(place))
        .bottom(rems_from_px(place))
        .size(rems_from_px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color)
        .opacity(part)
        .child(Icon::new(icon).size(rems_from_px(size * 0.8)).color(edge))
}
