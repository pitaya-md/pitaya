use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, InteractiveElement, IntoElement, Pixels, Point, Size, SpringConfig, Styled, div,
    point, px, size,
};
use ui::{Spring, ThemeContext, spring};

use crate::pane_tree::{SplitDirection, SplitSide};

/// How much of a pane at each edge splits it.
const EDGE: f32 = 0.25;
/// The space around the mark of a drop.
const MARK_INSET: Pixels = px(8.);
/// How thin the mark is where it comes out of an edge.
const MARK_START: Pixels = px(40.);
const GLIDE: SpringConfig = spring(0.42, 0.06);
const FADE: SpringConfig = spring(0.16, 0.);
const LONGEST_STEP: Duration = Duration::from_millis(34);

/// Where a tab or a file goes that the user drags over the content of a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropPlace {
    /// Among the tabs of the pane.
    Inside,
    /// In a new pane beside it.
    Beside(Edge),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn split(self) -> (SplitDirection, SplitSide) {
        match self {
            Self::Left => (SplitDirection::Horizontal, SplitSide::Before),
            Self::Right => (SplitDirection::Horizontal, SplitSide::After),
            Self::Top => (SplitDirection::Vertical, SplitSide::Before),
            Self::Bottom => (SplitDirection::Vertical, SplitSide::After),
        }
    }
}

impl DropPlace {
    /// `None` when the position is not over the pane.
    pub fn at(position: Point<Pixels>, pane: Bounds<Pixels>) -> Option<Self> {
        if !pane.contains(&position) {
            return None;
        }
        let x = (position.x - pane.left()) / pane.size.width;
        let y = (position.y - pane.top()) / pane.size.height;
        let edges = [
            (x, Edge::Left),
            (1. - x, Edge::Right),
            (y, Edge::Top),
            (1. - y, Edge::Bottom),
        ];
        let nearest = edges.into_iter().min_by(|(a, _), (b, _)| a.total_cmp(b));
        let edge = nearest.filter(|(distance, _)| *distance < EDGE);
        Some(edge.map_or(Self::Inside, |(_, edge)| Self::Beside(edge)))
    }

    pub fn edge(self) -> Option<Edge> {
        match self {
            Self::Inside => None,
            Self::Beside(edge) => Some(edge),
        }
    }

    /// The part of a pane of this size that a drop would take, and where its mark comes from.
    fn mark(self, pane: Size<Pixels>) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let all = Bounds::new(Point::default(), pane).inset(MARK_INSET);
        let Self::Beside(edge) = self else {
            return (all, all);
        };
        let (width, height) = (all.size.width, all.size.height);
        let half = match edge {
            Edge::Left | Edge::Right => size((width - MARK_INSET) / 2., height),
            Edge::Top | Edge::Bottom => size(width, (height - MARK_INSET) / 2.),
        };
        let thin = match edge {
            Edge::Left | Edge::Right => size(MARK_START.min(half.width), height),
            Edge::Top | Edge::Bottom => size(width, MARK_START.min(half.height)),
        };
        let at_edge = |mark: Size<Pixels>| {
            let origin = match edge {
                Edge::Left | Edge::Top => all.origin,
                Edge::Right => point(all.right() - mark.width, all.top()),
                Edge::Bottom => point(all.left(), all.bottom() - mark.height),
            };
            Bounds::new(origin, mark)
        };
        (at_edge(half), at_edge(thin))
    }
}

/// Shows what a drop would take, and glides to another place.
pub(crate) struct DropMark {
    left: Spring,
    top: Spring,
    right: Spring,
    bottom: Spring,
    opacity: Spring,
    last: Instant,
}

impl DropMark {
    pub fn new(place: DropPlace, pane: Size<Pixels>, cx: &App) -> Self {
        let (_, from) = place.mark(pane);
        let at = |side: Pixels| Spring::at(f32::from(side), GLIDE);
        let mut mark = Self {
            left: at(from.left()),
            top: at(from.top()),
            right: at(from.right()),
            bottom: at(from.bottom()),
            opacity: Spring::at(0., FADE),
            last: cx.background_executor().now(),
        };
        mark.show(Some(place), pane);
        mark
    }

    /// Goes to another place, or away.
    pub fn show(&mut self, place: Option<DropPlace>, pane: Size<Pixels>) {
        self.opacity.go_to(if place.is_some() { 1. } else { 0. });
        if let Some(place) = place {
            let (to, _) = place.mark(pane);
            self.left.go_to(f32::from(to.left()));
            self.top.go_to(f32::from(to.top()));
            self.right.go_to(f32::from(to.right()));
            self.bottom.go_to(f32::from(to.bottom()));
        }
    }

    /// Goes on by one frame. Answers whether another one is needed.
    pub fn advance(&mut self, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let step = now.duration_since(self.last).min(LONGEST_STEP);
        self.last = now;
        let mut is_moving = false;
        for spring in [
            &mut self.left,
            &mut self.top,
            &mut self.right,
            &mut self.bottom,
            &mut self.opacity,
        ] {
            spring.advance(step, cx);
            is_moving |= !spring.is_still();
        }
        is_moving
    }

    pub fn is_gone(&self) -> bool {
        self.opacity.is_still() && self.opacity.target() == 0.
    }

    pub fn render(&self, cx: &App) -> impl IntoElement + use<> {
        let (left, top) = (px(self.left.value()), px(self.top.value()));
        let accent = cx.theme().colors.accent;
        div()
            .debug_selector(|| "drop-mark".into())
            .absolute()
            .left(left)
            .top(top)
            .w(px(self.right.value()) - left)
            .h(px(self.bottom.value()) - top)
            .rounded(px(10.))
            .border_1()
            .border_color(accent.opacity(0.4))
            .bg(accent.opacity(0.12))
            .opacity(self.opacity.value().clamp(0., 1.))
    }
}
