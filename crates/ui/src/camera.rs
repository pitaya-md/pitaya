use gpui::{Bounds, Pixels, Point, point, px};

const ZOOMS: std::ops::RangeInclusive<f64> = 0.1..=20.;
/// A long panorama shows whole even when that is smaller than the zoom goes by hand.
const SMALLEST_WHOLE: f64 = 0.01;
const ROOM: f64 = 40.;
const PAINTED_AROUND: f64 = 0.125;
/// How much closer or farther one step of the zoom goes.
pub const ZOOM_STEP: f64 = 1.25;

/// Which part of the endless canvas shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// The place of the canvas in the top left corner of the view.
    pub corner: (f64, f64),
    pub zoom: f64,
}

impl Camera {
    /// Shows the middle of the canvas in its own size.
    pub fn centered(view: Bounds<Pixels>) -> Self {
        let (width, height) = extent(view);
        Self {
            corner: (-width / 2., -height / 2.),
            zoom: 1.,
        }
    }

    /// Shows all of an area, with nothing larger than `most` times its size.
    pub fn around([left, top, right, bottom]: [f64; 4], view: Bounds<Pixels>, most: f64) -> Self {
        let (width, height) = extent(view);
        let wide = (width - 2. * ROOM) / (right - left).max(1.);
        let high = (height - 2. * ROOM) / (bottom - top).max(1.);
        let zoom = wide.min(high).clamp(SMALLEST_WHOLE, most);
        let corner = (
            (left + right - width / zoom) / 2.,
            (top + bottom - height / zoom) / 2.,
        );
        Self { corner, zoom }
    }

    /// The place of the canvas at a position in the window.
    pub fn scene(&self, position: Point<Pixels>, view: Bounds<Pixels>) -> (f64, f64) {
        let position = position - view.origin;
        (
            self.corner.0 + f64::from(position.x) / self.zoom,
            self.corner.1 + f64::from(position.y) / self.zoom,
        )
    }

    /// Where a place of the canvas is, from the corner of the view.
    pub fn shown(&self, (x, y): (f64, f64)) -> Point<Pixels> {
        point(
            px(((x - self.corner.0) * self.zoom) as f32),
            px(((y - self.corner.1) * self.zoom) as f32),
        )
    }

    pub fn area(&self, view: Bounds<Pixels>) -> [f64; 4] {
        let ((left, top), (width, height)) = (self.corner, extent(view));
        [
            left,
            top,
            left + width / self.zoom,
            top + height / self.zoom,
        ]
    }

    /// The area to paint, so that a small move does not need a new picture.
    pub fn painted(&self, view: Bounds<Pixels>) -> [f64; 4] {
        let [left, top, right, bottom] = self.area(view);
        let (wide, high) = (
            (right - left) * PAINTED_AROUND,
            (bottom - top) * PAINTED_AROUND,
        );
        [left - wide, top - high, right + wide, bottom + high]
    }

    pub fn moved(self, by: Point<Pixels>) -> Self {
        let corner = (
            self.corner.0 - f64::from(by.x) / self.zoom,
            self.corner.1 - f64::from(by.y) / self.zoom,
        );
        Self { corner, ..self }
    }

    /// Changes the size and keeps the place at a position in the window where it is.
    pub fn zoomed(self, zoom: f64, fixed: Point<Pixels>, view: Bounds<Pixels>) -> Self {
        let zoom = zoom.clamp(ZOOMS.start().min(self.zoom), *ZOOMS.end());
        self.zoomed_to(zoom, fixed, view)
    }

    /// The same for any size, for a canvas that is much larger than a window.
    pub fn zoomed_to(self, zoom: f64, fixed: Point<Pixels>, view: Bounds<Pixels>) -> Self {
        let (x, y) = self.scene(fixed, view);
        let part = self.zoom / zoom;
        let corner = (
            x - (x - self.corner.0) * part,
            y - (y - self.corner.1) * part,
        );
        Self { corner, zoom }
    }
}

fn extent(view: Bounds<Pixels>) -> (f64, f64) {
    (
        f64::from(view.size.width).max(1.),
        f64::from(view.size.height).max(1.),
    )
}
