//! Where the pages are, one below the other.

use std::ops::Range;

use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use pdf::PageSize;
use serde::{Deserialize, Serialize};

/// Pixels for a point at 100 %, as in browsers.
const ACTUAL_SIZE: f32 = 96. / 72.;
const MARGIN: f32 = 16.;
const GAP: f32 = 12.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Zoom {
    #[default]
    FitWidth,
    /// 1 is the actual size.
    Scale(f32),
}

impl Zoom {
    pub const MIN: f32 = 0.25;
    pub const MAX: f32 = 5.;

    pub fn scale(scale: f32) -> Self {
        Self::Scale(if scale.is_finite() {
            scale.clamp(Self::MIN, Self::MAX)
        } else {
            1.
        })
    }
}

/// A place in the document that stays when the pages get another size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// Counted from 0.
    pub page: usize,
    /// How far down on the page in points.
    pub top: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageLayout {
    /// Pixels for a point.
    scale: f32,
    pages: Vec<Bounds<Pixels>>,
    size: Size<Pixels>,
}

impl PageLayout {
    pub fn new(pages: &[PageSize], zoom: Zoom, viewport: Size<Pixels>) -> Self {
        let widest = pages.iter().map(|page| page.width).fold(1., f32::max);
        let available = f32::from(viewport.width) - 2. * MARGIN;
        let scale = match zoom {
            Zoom::FitWidth => (available / widest).max(Zoom::MIN * ACTUAL_SIZE),
            Zoom::Scale(scale) => scale * ACTUAL_SIZE,
        };
        let width = viewport.width.max(px(widest * scale + 2. * MARGIN));
        let mut top = px(MARGIN);
        let pages = pages.iter().map(|page| {
            let size = size(px(page.width * scale), px(page.height * scale));
            let bounds = Bounds::new(point((width - size.width) / 2., top), size);
            top = bounds.bottom() + px(GAP);
            bounds
        });
        let pages = pages.collect();
        let height = top - px(GAP) + px(MARGIN);
        Self {
            scale,
            pages,
            size: size(width, height),
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The share of the actual size.
    pub fn zoom(&self) -> f32 {
        self.scale / ACTUAL_SIZE
    }

    pub fn size(&self) -> Size<Pixels> {
        self.size
    }

    pub fn page(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.pages.get(index).copied()
    }

    /// The pages that are at least in part between two heights.
    pub fn pages_in(&self, area: Range<Pixels>) -> Range<usize> {
        let start = self
            .pages
            .partition_point(|page| page.bottom() <= area.start);
        let end = self.pages.partition_point(|page| page.top() < area.end);
        start..end.max(start)
    }

    /// The page at a height, or the nearest one.
    pub fn page_at(&self, y: Pixels) -> usize {
        let next = self
            .pages
            .partition_point(|page| page.bottom() + px(GAP / 2.) <= y);
        next.min(self.pages.len().saturating_sub(1))
    }

    /// The place on a page in points.
    pub fn on_page(&self, index: usize, position: Point<Pixels>) -> Point<f32> {
        let origin = self.page(index).unwrap_or_default().origin;
        (position - origin).map(|distance| f32::from(distance) / self.scale.max(f32::EPSILON))
    }

    pub fn place_at(&self, y: Pixels) -> Place {
        let page = self.page_at(y);
        let top = self.on_page(page, point(Pixels::ZERO, y)).y;
        Place { page, top }
    }

    pub fn top_of(&self, place: Place) -> Pixels {
        let page = place.page.min(self.pages.len().saturating_sub(1));
        let page = self.page(page).unwrap_or_default();
        page.top() + px(place.top * self.scale)
    }
}
