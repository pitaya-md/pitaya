use gpui::{
    App, Background, Bounds, Div, Fill, Hsla, IntoElement, ParentElement, Path, PathBuilder,
    Pixels, Size, Styled, Window, canvas, point, prelude::FluentBuilder, px,
};

/// The most that the inner corner of the notch is round.
const INNER_RADIUS: Pixels = px(12.);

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

    /// Paints a page that is `left` away from the edge of the window, without the corner where the
    /// buttons of the window are on what is behind.
    pub fn shape_of(self, page: Div, left: Pixels, notch: Option<Size<Pixels>>) -> Div {
        let border_width = self.border_width;
        let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let half = border_width / 2.;
            let mut page = bounds.dilate(half);
            if left > Pixels::ZERO {
                page.origin.x += border_width;
                page.size.width -= border_width;
            }
            let radii = Radii {
                notch: self.radius,
                left: self.radius.min(left),
            };
            if let Some(fill) = self.fill
                && let Ok(path) = outline(PathBuilder::fill(), page, notch, radii)
            {
                window.paint_path(path, fill);
            }
            if border_width > Pixels::ZERO
                && let Ok(path) = outline(PathBuilder::stroke(border_width), page, notch, radii)
            {
                window.paint_path(path, self.border);
            }
        };
        page.when(left > Pixels::ZERO, |page| page.pl(border_width))
            .child(canvas(|_, _, _| (), paint).absolute().inset_0())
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

#[derive(Clone, Copy)]
struct Radii {
    notch: Pixels,
    left: Pixels,
}

fn outline(
    mut path: PathBuilder,
    page: Bounds<Pixels>,
    notch: Option<Size<Pixels>>,
    radii: Radii,
) -> anyhow::Result<Path> {
    let side = radii.left.min(page.size.height / 2.);
    let (left, top) = (page.left(), page.top());
    let (right, bottom) = (page.right(), page.bottom());
    let mut corners = vec![(point(left + side, bottom), point(left, bottom - side), true)];
    let start = match notch {
        Some(notch) => {
            let radius = radii.notch.min(notch.height);
            let inner = inner_radius(notch, radius);
            let below = side.min(notch.width - inner);
            let (edge, floor) = (left + notch.width, top + notch.height);
            let start = point(edge + radius, top);
            corners.extend([
                (point(left, floor + below), point(left + below, floor), true),
                (
                    point(edge - inner, floor),
                    point(edge, floor - inner),
                    false,
                ),
                (point(edge, top + radius), start, true),
            ]);
            start
        }
        None => {
            let start = point(left + side, top);
            corners.push((point(left, top + side), start, true));
            start
        }
    };
    path.move_to(start);
    path.line_to(point(right, top));
    path.line_to(point(right, bottom));
    for (from, to, is_outer) in corners {
        path.line_to(from);
        let size = (to.x - from.x).abs();
        if size > Pixels::ZERO {
            path.arc_to(point(size, size), px(0.), false, is_outer, to);
        }
    }
    path.close();
    path.build()
}
