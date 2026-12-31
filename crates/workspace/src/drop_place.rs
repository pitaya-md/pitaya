use gpui::{
    App, Bounds, InteractiveElement, IntoElement, Pixels, Point, Styled, div,
    prelude::FluentBuilder, relative,
};
use ui::ThemeContext;

use crate::pane_tree::{SplitDirection, SplitSide};

/// How much of a pane at each edge splits it.
const EDGE: f32 = 0.25;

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

    /// Covers the part of the pane that a drop would take.
    pub fn mark(self, cx: &App) -> impl IntoElement + use<> {
        let half = relative(0.5);
        div()
            .debug_selector(|| "drop-mark".into())
            .absolute()
            .map(|mark| match self {
                Self::Inside => mark.inset_0(),
                Self::Beside(Edge::Left) => mark.top_0().bottom_0().left_0().w(half),
                Self::Beside(Edge::Right) => mark.top_0().bottom_0().right_0().w(half),
                Self::Beside(Edge::Top) => mark.top_0().left_0().right_0().h(half),
                Self::Beside(Edge::Bottom) => mark.bottom_0().left_0().right_0().h(half),
            })
            .bg(cx.theme().colors.accent.opacity(0.15))
    }
}
