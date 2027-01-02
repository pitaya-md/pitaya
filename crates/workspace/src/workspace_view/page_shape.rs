use std::{cell::RefCell, rc::Rc};

use gpui::{
    App, Background, Bounds, Div, Fill, Hsla, IntoElement, ParentElement, Path, PathBuilder,
    Pixels, Point, Size, Styled, Window, canvas, fill, point, prelude::FluentBuilder, px, size,
};
use ui::{RaisedTab, RaisedTabs, TabBar};

/// The most that the inner corner of the notch is round.
const INNER_RADIUS: Pixels = px(12.);
/// How round the active tab is, at its top and where it opens into the page.
const TAB_RADIUS: Pixels = px(12.);
/// A tab that is closer to the edge of its page lies on it.
const AT_EDGE: Pixels = px(2.);

/// What is at the top of a page.
#[derive(Clone, Default)]
pub(crate) struct PageTop {
    /// The corner that the page leaves to the buttons of the window.
    pub notch: Option<Size<Pixels>>,
    /// The row of tabs, which is no part of the page but for the active tab.
    pub strip: Option<Strip>,
}

#[derive(Clone, Default)]
pub(crate) struct Strip {
    /// What the theme puts behind the tabs, in place of what is behind the window's pages.
    pub fill: Option<Background>,
    pub tabs: RaisedTabs,
}

/// The pages of a window, each where it was laid out in this frame.
#[derive(Clone, Default)]
pub(crate) struct Pages(Rc<RefCell<Vec<Placed>>>);

type Placed = (Bounds<Pixels>, PageTop);

impl Pages {
    /// Makes the element around it a page.
    pub fn place(&self, top: PageTop) -> impl IntoElement + use<> {
        let pages = self.clone();
        let add = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let shown = bounds.intersect(&window.content_mask().bounds);
            if shown.size.width >= px(1.) && shown.size.height >= px(1.) {
                pages.0.borrow_mut().push((shown, top));
            }
        };
        canvas(add, |_, (), _, _| {}).absolute().inset_0()
    }
}

/// What a page is painted with. It reaches the edges of the window, which has its corners and its
/// border from the system. Only the side to the sidebar has some of its own.
pub(super) struct PagePaint {
    fill: Option<Background>,
    border: Hsla,
    border_width: Pixels,
    radius: Pixels,
}

impl PagePaint {
    /// Takes the paint out of the style of a page, which then keeps only its layout.
    pub fn take(page: &mut Div, rem_size: Pixels) -> Self {
        let style = page.style();
        let fill = style.background.take().map(|Fill::Color(color)| color);
        let border = style.border_color.take().unwrap_or_default();
        style.box_shadow = None;
        let radius = std::mem::take(&mut style.corner_radii).top_left;
        let border_width = std::mem::take(&mut style.border_widths).top;
        Self {
            fill,
            border,
            border_width: border_width.unwrap_or_default().to_pixels(rem_size),
            radius: radius.unwrap_or_default().to_pixels(rem_size),
        }
    }

    /// Paints a page that is `left` away from the edge of the window as a plain box.
    pub fn box_of(&self, page: Div, left: Pixels) -> Div {
        page.when_some(self.fill, |page, fill| page.bg(fill))
            .when(left > Pixels::ZERO, |page| {
                page.border_l(self.border_width)
                    .border_color(self.border)
                    .rounded_l(self.radius.min(left))
            })
    }

    /// Paints `pages`, which share an area that is `left` away from the edge of the window.
    pub fn shapes_of(self, area: Div, left: Pixels, pages: Pages) -> Div {
        let border_width = self.border_width;
        let laid_out = pages.clone();
        let forget = move |_, _: &mut Window, _: &mut App| laid_out.0.borrow_mut().clear();
        let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let pages = pages.0.take();
            let rights = pages.iter().map(|(page, _)| page.right());
            let bottoms = pages.iter().map(|(page, _)| page.bottom());
            let (Some(right), Some(bottom)) =
                (rights.reduce(Pixels::max), bottoms.reduce(Pixels::max))
            else {
                return;
            };
            for (page, top) in pages {
                let sides = Sides {
                    is_left: page.left() <= bounds.left() + border_width + px(0.5),
                    is_top: page.top() <= bounds.top() + px(0.5),
                    is_right: page.right() >= right - px(0.5),
                    is_bottom: page.bottom() >= bottom - px(0.5),
                };
                self.paint(page, bounds, sides, top, left, window);
            }
        };
        area.when(left > Pixels::ZERO, |area| area.pl(border_width))
            .child(canvas(forget, paint).absolute().inset_0())
    }

    fn paint(
        &self,
        page: Bounds<Pixels>,
        area: Bounds<Pixels>,
        sides: Sides,
        top: PageTop,
        left: Pixels,
        window: &mut Window,
    ) {
        let half = self.border_width / 2.;
        let outer = |is_outer: bool, edge: Pixels, own: Pixels| if is_outer { edge } else { own };
        let inset = if left > Pixels::ZERO { half } else { -half };
        let strip_top = page.top();
        let bounds = Bounds::from_corners(
            point(
                outer(sides.is_left, area.left() + inset, page.left()),
                outer(sides.is_top, area.top() - half, page.top()),
            ),
            point(
                outer(sides.is_right, area.right() + half, page.right()),
                outer(sides.is_bottom, area.bottom() + half, page.bottom()),
            ),
        );
        let corner = if sides.is_left {
            self.radius.min(left)
        } else {
            Pixels::ZERO
        };
        let mut edge = Edge::from_bottom(bounds, if sides.is_bottom { corner } else { px(0.) });
        let has_strip = top.strip.is_some();
        match (top.strip, top.notch) {
            (Some(strip), _) => {
                if let Some(color) = strip.fill {
                    let row = size(bounds.size.width, TabBar::HEIGHT);
                    window.paint_quad(fill(
                        Bounds::new(point(bounds.left(), strip_top), row),
                        color,
                    ));
                }
                let floor = strip_top + TabBar::HEIGHT - half;
                let height = TabBar::HEIGHT - TabBar::ABOVE_ACTIVE - self.border_width;
                let tabs = strip.tabs.get().into_iter().map(|tab| RaisedTab {
                    left: tab.left + half,
                    right: tab.right - half,
                    ..tab
                });
                let tabs: Vec<_> = tabs.collect();
                match &tabs[..] {
                    [] => edge.along_strip(floor, corner, None),
                    [tab] if (tab.rise - 1.).abs() < 0.002 => {
                        let (start, end) = (tab.left, tab.right);
                        let tab =
                            Bounds::from_corners(point(start, floor - height), point(end, floor));
                        edge.along_strip(floor, corner, Some(tab));
                    }
                    _ => edge.over_moving(floor, height, corner, &tabs),
                }
            }
            (None, Some(notch)) => edge.around_notch(notch, self.radius, corner),
            (None, None) => edge.along_top(corner),
        }
        if let Some(color) = self.fill
            && let Ok(path) = edge.filled()
        {
            window.paint_path(path, color);
        }
        if self.border_width > Pixels::ZERO
            && (sides.is_left || has_strip)
            && let Ok(path) = edge.line(self.border_width, sides.is_left)
        {
            window.paint_path(path, self.border);
        }
    }
}

/// The part of the row beside the notch that the inner corner of the notch leaves free. It goes at
/// the end of the notch, over the page.
pub(super) fn inner_corner(
    fill: Background,
    notch: Size<Pixels>,
    radius: Pixels,
) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let line = px(0.5);
        let inner = inner_radius(notch, radius.min(notch.height));
        let end = bounds.bottom_right();
        let curve = inner + line;
        let mut path = PathBuilder::fill();
        path.move_to(point(end.x - curve, end.y));
        path.line_to(end);
        path.line_to(point(end.x, end.y - curve));
        path.arc_to(
            point(curve, curve),
            px(0.),
            false,
            true,
            point(end.x - curve, end.y),
        );
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, fill);
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

fn inner_radius(notch: Size<Pixels>, radius: Pixels) -> Pixels {
    INNER_RADIUS
        .min(notch.width / 2.)
        .min(notch.height - radius)
}

/// The sides of a page that are at the end of the area of all pages.
#[derive(Clone, Copy)]
struct Sides {
    is_left: bool,
    is_top: bool,
    is_right: bool,
    is_bottom: bool,
}

/// The left and the top edge of a page, from its bottom left corner to its top right one.
struct Edge {
    page: Bounds<Pixels>,
    start: Point<Pixels>,
    steps: Vec<(Point<Pixels>, Turn)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Turn {
    Straight,
    /// Round, with the page inside.
    Outer,
    /// Round, with the page outside.
    Inner,
}

impl Edge {
    fn from_bottom(page: Bounds<Pixels>, corner: Pixels) -> Self {
        let corner = corner.min(page.size.height / 2.);
        let (left, bottom) = (page.left(), page.bottom());
        Self {
            page,
            start: point(left + corner, bottom),
            steps: vec![(point(left, bottom - corner), Turn::Outer)],
        }
    }

    fn line_to(&mut self, x: Pixels, y: Pixels) {
        self.steps.push((point(x, y), Turn::Straight));
    }

    fn turn_to(&mut self, x: Pixels, y: Pixels, turn: Turn) {
        self.steps.push((point(x, y), turn));
    }

    fn along_top(&mut self, corner: Pixels) {
        let corner = corner.min(self.page.size.height / 2.);
        let (left, top) = (self.page.left(), self.page.top());
        self.line_to(left, top + corner);
        self.turn_to(left + corner, top, Turn::Outer);
        self.line_to(self.page.right(), top);
    }

    fn around_notch(&mut self, notch: Size<Pixels>, radius: Pixels, corner: Pixels) {
        let radius = radius.min(notch.height);
        let inner = inner_radius(notch, radius);
        let below = corner.min(notch.width - inner);
        let (left, top) = (self.page.left(), self.page.top());
        let (edge, floor) = (left + notch.width, top + notch.height);
        self.line_to(left, floor + below);
        self.turn_to(left + below, floor, Turn::Outer);
        self.line_to(edge - inner, floor);
        self.turn_to(edge, floor - inner, Turn::Inner);
        self.line_to(edge, top + radius);
        self.turn_to(edge + radius, top, Turn::Outer);
        self.line_to(self.page.right(), top);
    }

    /// Goes along the bottom of the row of tabs, and around the active one.
    fn along_strip(&mut self, floor: Pixels, corner: Pixels, tab: Option<Bounds<Pixels>>) {
        let (left, right) = (self.page.left(), self.page.right());
        let Some(tab) = tab else {
            self.line_to(left, floor + corner);
            self.turn_to(left + corner, floor, Turn::Outer);
            self.line_to(right, floor);
            return;
        };
        let before = tab.left() - left;
        let before = if before < AT_EDGE { px(0.) } else { before };
        let start = left + before;
        let end = tab.right().min(right);
        let most = ((end - start) / 2.).max(px(0.)).min(tab.size.height / 2.);
        let opening = TAB_RADIUS.min(before).min(most);
        let closing = TAB_RADIUS.min(right - end).min(most);
        // The first tab takes the place of the corner of the page, and is as round.
        let first = corner.max(TAB_RADIUS);
        let first = TAB_RADIUS + (first - TAB_RADIUS) * (1. - opening / TAB_RADIUS);
        let (first, last) = (first.min(most), TAB_RADIUS.min(most));
        if before > px(0.) {
            let corner = corner.min(before - opening);
            self.line_to(left, floor + corner);
            self.turn_to(left + corner, floor, Turn::Outer);
            self.line_to(start - opening, floor);
            self.turn_to(start, floor - opening, Turn::Inner);
        }
        self.line_to(start, tab.top() + first);
        self.turn_to(start + first, tab.top(), Turn::Outer);
        self.line_to(end - last, tab.top());
        self.turn_to(end, tab.top() + last, Turn::Outer);
        self.line_to(end, floor - closing);
        self.turn_to(end + closing, floor, Turn::Inner);
        self.line_to(right, floor);
    }

    /// Goes over tabs that rise, go down or pass each other, by the highest one at each point.
    fn over_moving(&mut self, floor: Pixels, height: Pixels, corner: Pixels, tabs: &[RaisedTab]) {
        const STEP: f32 = 0.5;
        const BESIDE: f32 = 0.01;
        let (left, right) = (f32::from(self.page.left()), f32::from(self.page.right()));
        let corner = f32::from(corner);
        let around = f32::from(TAB_RADIUS.max(px(corner))) + 1.;
        let steps = (around * 2. / STEP) as i32;
        let near = |x: f32| (0..=steps).map(move |step| x - around + step as f32 * STEP);
        let edges = tabs.iter().flat_map(|tab| [tab.left, tab.right]);
        let mut points: Vec<f32> = edges
            .map(f32::from)
            .flat_map(|x| near(x).chain([x - BESIDE, x + BESIDE]))
            .chain(near(left))
            .chain([left, right])
            .filter(|x| (left..=right).contains(x))
            .collect();
        points.sort_by(f32::total_cmp);
        points.dedup();
        for x in points {
            let heights = tabs
                .iter()
                .map(|tab| height_at(x, tab, f32::from(height), left, corner));
            let highest = heights.fold(0., f32::max);
            let below = match highest > 0.3 {
                true => -highest,
                false => corner - arc(corner, x - left),
            };
            self.line_to(px(x), floor + px(below));
        }
    }

    fn filled(&self) -> anyhow::Result<Path> {
        let mut path = PathBuilder::fill();
        path.move_to(self.page.bottom_right());
        path.line_to(self.start);
        self.follow(&mut path, self.start, &self.steps);
        path.close();
        path.build()
    }

    /// The line on the edge. Beside another page, that page has the line of the left side.
    fn line(&self, width: Pixels, has_left: bool) -> anyhow::Result<Path> {
        let mut path = PathBuilder::stroke(width);
        let steps = if has_left {
            &self.steps[..]
        } else {
            &self.steps[1..]
        };
        let (start, steps) = match steps {
            [(first, _), rest @ ..] if !has_left => (*first, rest),
            _ => (self.start, steps),
        };
        path.move_to(start);
        self.follow(&mut path, start, steps);
        path.build()
    }

    fn follow(&self, path: &mut PathBuilder, from: Point<Pixels>, steps: &[(Point<Pixels>, Turn)]) {
        let mut at = from;
        for (to, turn) in steps {
            let radius = (to.x - at.x).abs();
            if *to == at {
                continue;
            }
            if *turn == Turn::Straight || radius == Pixels::ZERO {
                path.line_to(*to);
            } else {
                path.arc_to(
                    point(radius, radius),
                    px(0.),
                    false,
                    *turn == Turn::Outer,
                    *to,
                );
            }
            at = *to;
        }
    }
}

/// The height of a round corner with this radius, `x` after its start.
fn arc(radius: f32, x: f32) -> f32 {
    let rest = (radius - x).clamp(0., radius);
    (radius * radius - rest * rest).sqrt()
}

/// How far over the bottom of the row `tab` reaches at `x`.
fn height_at(x: f32, tab: &RaisedTab, height: f32, page_left: f32, corner: f32) -> f32 {
    let height = height * tab.rise;
    let (start, end) = (f32::from(tab.left), f32::from(tab.right));
    if height < 0.3 || end <= start {
        return 0.;
    }
    let most = f32::from(TAB_RADIUS);
    let half = (end - start) / 2.;
    let closing = most.min(height / 2.);
    let opening = closing.min((start - page_left).max(0.));
    if x < start {
        return opening - arc(opening, start - x);
    }
    if x > end {
        return closing - arc(closing, x - end);
    }
    let first = most + (corner.max(most) - most) * (1. - opening / closing);
    let first = first.min(height - opening).min(half);
    let last = most.min(height - closing).min(half);
    if x - start < first {
        height - first + arc(first, x - start)
    } else if end - x < last {
        height - last + arc(last, end - x)
    } else {
        height
    }
}
