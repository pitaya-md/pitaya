//! The thumbs that show where a box is scrolled to, as `ui::Scrollbar` draws them.

use gpui::{Bounds, Hsla, PaintQuad, Pixels, Point, fill, px};
use taffy::Point as Offset;

use crate::{area::Area, paint::Scroller};

const TRACK_WIDTH: f32 = 12.0;
const THUMB_WIDTH: f32 = 6.0;
const MIN_THUMB_LENGTH: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Across,
    Down,
}

impl Axis {
    pub(crate) const BOTH: [Self; 2] = [Self::Across, Self::Down];

    pub(crate) fn of(self, offset: Offset<f32>) -> f32 {
        match self {
            Self::Across => offset.x,
            Self::Down => offset.y,
        }
    }

    pub(crate) fn with(self, offset: Offset<f32>, value: f32) -> Offset<f32> {
        match self {
            Self::Across => Offset { x: value, ..offset },
            Self::Down => Offset { y: value, ..offset },
        }
    }

    fn position(self, point: Point<Pixels>) -> f32 {
        match self {
            Self::Across => point.x.into(),
            Self::Down => point.y.into(),
        }
    }
}

/// One thumb in its track, which lies over the end edge of the box.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Thumb {
    axis: Axis,
    track: Area,
    start: f32,
    length: f32,
    /// How far the box scrolls when the thumb moves by one pixel.
    ratio: f32,
}

impl Thumb {
    /// `None` when there is nothing to scroll or no room for a thumb.
    pub(crate) fn new(scroller: &Scroller, axis: Axis, offset: Offset<f32>) -> Option<Self> {
        let Area {
            left,
            top,
            right,
            bottom,
        } = scroller.area;
        let (does_scroll, track, length) = match axis {
            Axis::Across => {
                let end = if scroller.scrolls.y {
                    right - TRACK_WIDTH
                } else {
                    right
                };
                let track = Area {
                    top: bottom - TRACK_WIDTH,
                    right: end,
                    ..scroller.area
                };
                (scroller.scrolls.x, track, end - left)
            }
            Axis::Down => {
                let track = Area {
                    left: right - TRACK_WIDTH,
                    ..scroller.area
                };
                (scroller.scrolls.y, track, bottom - top)
            }
        };
        let hidden = axis.of(scroller.limit);
        if !does_scroll || hidden <= 0.5 || length <= MIN_THUMB_LENGTH {
            return None;
        }
        let thumb = (length * length / (length + hidden)).max(MIN_THUMB_LENGTH);
        let ratio = hidden / (length - thumb);
        Some(Self {
            axis,
            track,
            start: axis.of(offset).clamp(0.0, hidden) / ratio,
            length: thumb,
            ratio,
        })
    }

    fn position(&self, point: Point<Pixels>) -> f32 {
        let start = match self.axis {
            Axis::Across => self.track.left,
            Axis::Down => self.track.top,
        };
        self.axis.position(point) - start
    }

    /// Where the user takes hold of the thumb, counted from its start. A press beside the thumb
    /// brings its middle there.
    pub(crate) fn grab(&self, point: Point<Pixels>) -> Option<f32> {
        self.contains(point).then(|| {
            let within = self.position(point) - self.start;
            if (0.0..=self.length).contains(&within) {
                within
            } else {
                self.length / 2.0
            }
        })
    }

    pub(crate) fn contains(&self, point: Point<Pixels>) -> bool {
        self.track.contains(point.x.into(), point.y.into())
    }

    /// How far the box is scrolled when the thumb is held at a place.
    pub(crate) fn offset(&self, point: Point<Pixels>, grab: f32) -> f32 {
        (self.position(point) - grab) * self.ratio
    }

    pub(crate) fn quad(&self, color: Hsla) -> PaintQuad {
        let inset = (TRACK_WIDTH - THUMB_WIDTH) / 2.0;
        let (left, top) = (self.track.left, self.track.top);
        let area = match self.axis {
            Axis::Across => Area::new(left + self.start, top + inset, self.length, THUMB_WIDTH),
            Axis::Down => Area::new(left + inset, top + self.start, THUMB_WIDTH, self.length),
        };
        let bounds: Bounds<Pixels> = area.bounds();
        fill(bounds, color).corner_radii(px(THUMB_WIDTH / 2.0))
    }
}
