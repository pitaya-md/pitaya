use std::time::Instant;

use gpui::{
    Context, FontWeight, IntoElement, ParentElement, Pixels, Point, Render, SharedString, Styled,
    Window, div, prelude::FluentBuilder, px,
};

use crate::{Icon, Label, Spring, ThemeContext, ThemeFont, rems_from_px, spring};

/// How many of the dragged rows have a card.
pub(crate) const MOST_CARDS: usize = 3;
const WIDTH: f32 = 186.;
/// How far each card looks out from under the one before it.
const STEP: f32 = 5.;
/// A row is wider than a card, which the pointer holds by this much at most.
const MOST_GRIP: f32 = 150.;

/// What follows the pointer while the user drags rows of a tree.
pub(crate) struct Pile {
    cards: Vec<Card>,
    count: usize,
    /// Where on its row the pointer holds the first card.
    grip: Point<Pixels>,
    /// What happens when the user lets go here.
    hint: Option<SharedString>,
    last_frame: Option<Instant>,
}

struct Card {
    label: SharedString,
    icon: Option<Icon>,
    left: Spring,
    top: Spring,
}

impl Pile {
    /// Each row comes with its corner in the window, the one under the pointer first.
    pub(crate) fn new(
        rows: impl IntoIterator<Item = (SharedString, Option<Icon>, Point<Pixels>)>,
        count: usize,
        grip: Point<Pixels>,
    ) -> Self {
        let rows = rows.into_iter().take(MOST_CARDS).enumerate();
        let cards = rows.map(|(index, (label, icon, corner))| {
            let pace = spring(0.14 + 0.07 * index as f32, 0.);
            Card {
                label,
                icon,
                left: Spring::at(corner.x.as_f32(), pace),
                top: Spring::at(corner.y.as_f32(), pace),
            }
        });
        Self {
            cards: cards.collect(),
            count,
            grip,
            hint: None,
            last_frame: None,
        }
    }

    pub(crate) fn set_hint(&mut self, hint: Option<SharedString>, cx: &mut Context<Self>) {
        if self.hint != hint {
            self.hint = hint;
            cx.notify();
        }
    }
}

impl Render for Pile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let last = self.last_frame.replace(now).unwrap_or(now);
        // GPUI draws this view where the row would be.
        let origin = window.mouse_position() - self.grip;
        let left = (self.grip.x - px(MOST_GRIP)).max(px(0.));
        let mut is_moving = false;
        for (index, card) in self.cards.iter_mut().enumerate() {
            let step = px(STEP * index as f32);
            card.left.go_to((origin.x + left + step).as_f32());
            card.top.go_to((origin.y + step).as_f32());
            let elapsed = now.duration_since(last);
            for spring in [&mut card.left, &mut card.top] {
                spring.advance(elapsed, cx);
                is_moving |= !spring.is_still();
            }
        }
        if is_moving {
            window.request_animation_frame();
        }

        let theme = cx.theme();
        let colors = &theme.colors;
        let height = theme.sidebar_row.height;
        let round = rems_from_px(99.);
        let small = rems_from_px(12.);
        let cards =
            self.cards.iter().enumerate().rev().map(|(index, card)| {
                let count = (index == 0 && self.count > 1).then(|| {
                    div()
                        .absolute()
                        .top(rems_from_px(-8.))
                        .right(rems_from_px(-8.))
                        .min_w(rems_from_px(20.))
                        .h(rems_from_px(20.))
                        .px(rems_from_px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(round)
                        .bg(colors.accent)
                        .text_color(colors.text_on_accent)
                        .text_size(small)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(self.count.to_string()))
                });
                div()
                    .absolute()
                    .left(px(card.left.value()) - origin.x)
                    .top(px(card.top.value()) - origin.y)
                    .w(rems_from_px(WIDTH))
                    .h(height)
                    .px(rems_from_px(10.))
                    .flex()
                    .items_center()
                    .gap(rems_from_px(4.))
                    .rounded(theme.metrics.row_radius)
                    .bg(colors.background)
                    .shadow(theme.menu_shadow().to_vec())
                    .children(card.icon.clone())
                    .child(div().flex_1().min_w_0().child(
                        Label::new(card.label.clone()).font_size(theme.sidebar_row.text_size),
                    ))
                    .children(count)
            });
        let below = height + px(STEP) * self.cards.len() + px(8.);
        div()
            .relative()
            .theme_font(&theme.fonts.ui)
            .text_color(colors.text)
            .children(cards)
            .when_some(self.hint.clone(), |pile, hint| {
                pile.child(
                    div()
                        .absolute()
                        .left(left)
                        .top(below)
                        .h(rems_from_px(24.))
                        .px(rems_from_px(10.))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .rounded(round)
                        .bg(colors.text)
                        .text_color(colors.background)
                        .text_size(small)
                        .font_weight(FontWeight::MEDIUM)
                        .child(hint),
                )
            })
    }
}
