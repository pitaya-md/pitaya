//! Pictures of which only a part shows. As in Excalidraw, the whole file stays in the drawing, and
//! `crop` says in pixels of the file which part shows.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Drawing, Sheet,
    change::{Area, SMALLEST, set_area, short},
    picture::size_of,
    scene::{Content, Element, Shape, turned},
};

/// A smaller part of a picture would make the rest of it huge.
const SMALLEST_SHARE: f64 = 0.000_1;
/// A part that misses less than this at a side reaches it.
const NOTHING: f64 = 0.001;
const OPACITY_BEHIND: f64 = 0.3;

/// The part of a file that shows, in pixels of the file.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub natural_width: f64,
    pub natural_height: f64,
}

/// How an element shows its file.
pub(crate) struct Shown {
    /// Where the whole picture would be, before it is turned.
    pub whole: Area,
    /// `None` for the whole file.
    pub crop: Option<Crop>,
    /// Whether left and right, and above and below, are the other way round.
    pub is_mirrored: [bool; 2],
}

fn crop(element: &Element) -> Option<Crop> {
    let Shape::Image { crop, .. } = &element.shape else {
        return None;
    };
    let crop = Crop::deserialize(crop).ok()?;
    let is_part = |start: f64, length: f64, whole: f64| {
        whole > 0. && start >= -NOTHING * whole && length >= SMALLEST_SHARE * whole
    };
    let is_valid = is_part(crop.x, crop.width, crop.natural_width)
        && is_part(crop.y, crop.height, crop.natural_height);
    is_valid.then_some(crop)
}

pub(crate) fn shown(element: &Element) -> Shown {
    let area = [
        element.x,
        element.y,
        element.x + element.width,
        element.y + element.height,
    ];
    let is_mirrored = match &element.shape {
        Shape::Image { scale, .. } => {
            [0, 1].map(|side| scale[side].as_f64().is_some_and(|scale| scale < 0.))
        }
        _ => [false; 2],
    };
    let Some(crop) = crop(element) else {
        return Shown {
            whole: area,
            crop: None,
            is_mirrored,
        };
    };
    let side = |start: f64, length: f64, whole: f64, is_mirrored: bool, from: f64, shown: f64| {
        let before = if is_mirrored {
            whole - start - length
        } else {
            start
        };
        let scale = shown / length;
        let from = from - before * scale;
        (from, from + whole * scale)
    };
    let (left, right) = side(
        crop.x,
        crop.width,
        crop.natural_width,
        is_mirrored[0],
        element.x,
        element.width,
    );
    let (top, bottom) = side(
        crop.y,
        crop.height,
        crop.natural_height,
        is_mirrored[1],
        element.y,
        element.height,
    );
    Shown {
        whole: [left, top, right, bottom],
        crop: Some(crop),
        is_mirrored,
    }
}

/// An area around which an element turns in place of the one that it had, so that nothing in it
/// moves.
fn around_same_center(element: &Element, area: Area) -> Area {
    let [left, top, right, bottom] = area;
    let center = ((left + right) / 2., (top + bottom) / 2.);
    let moved = turned(center, element.center(), element.angle);
    let (dx, dy) = (moved.0 - center.0, moved.1 - center.1);
    [left + dx, top + dy, right + dx, bottom + dy]
}

impl Drawing {
    /// Whether a file in it has more than what shows.
    pub fn has_cropped_pictures(&self) -> bool {
        let mut elements = self.elements.iter();
        elements.any(|element| crop(element).is_some())
    }
}

impl Sheet {
    /// Where the whole of a picture would be, before it is turned around the part that shows.
    pub fn whole_picture(&self, id: &str) -> Option<Area> {
        let element = self.element(id)?;
        matches!(element.shape, Shape::Image { .. }).then(|| shown(element).whole)
    }

    pub fn is_cropped(&self, id: &str) -> bool {
        self.element(id)
            .is_some_and(|element| shown(element).crop.is_some())
    }

    /// How many pixels the file of a picture has, which `cropped` needs. `None` when it cannot be
    /// read.
    pub fn pixels_of(&self, id: &str) -> Option<(f64, f64)> {
        let element = self.element(id)?;
        let Shape::Image { file_id, .. } = &element.shape else {
            return None;
        };
        match crop(element) {
            Some(crop) => Some((crop.natural_width, crop.natural_height)),
            None => match self.file(file_id.as_deref()?)?.shown()? {
                Content::Pixels(address) => size_of(address),
                Content::Shapes(shapes) => Some((shapes.width, shapes.height)),
            },
        }
    }

    /// Shows only the part of a picture that is in an area, which counts from before it was turned.
    pub fn cropped(&self, id: &str, (wide, high): (f64, f64), area: Area) -> Self {
        self.map(&HashSet::from([id.to_owned()]), |element, fields| {
            let Shown {
                whole, is_mirrored, ..
            } = shown(element);
            let side = |side: usize, pixels: f64| {
                let (from, to) = (whole[side], whole[side + 2]);
                let end = area[side + 2].clamp((from + SMALLEST).min(to), to);
                let start = area[side].clamp(from, (end - SMALLEST).max(from));
                let share = |place: f64| (place - from) / (to - from).max(f64::EPSILON);
                let (mut first, mut last) = (share(start), share(end));
                if is_mirrored[side] {
                    (first, last) = (1. - last, 1. - first);
                }
                let is_all = first < NOTHING && last > 1. - NOTHING;
                (start, end, first * pixels, (last - first) * pixels, is_all)
            };
            let (left, right, x, width, is_wide) = side(0, wide);
            let (top, bottom, y, height, is_high) = side(1, high);
            let crop = json!({
                "x": short(x),
                "y": short(y),
                "width": short(width),
                "height": short(height),
                "naturalWidth": wide,
                "naturalHeight": high,
            });
            let crop = if is_wide && is_high {
                Value::Null
            } else {
                crop
            };
            fields.insert("crop".into(), crop);
            set_area(
                fields,
                around_same_center(element, [left, top, right, bottom]),
            );
        })
    }

    /// Shows the whole of some pictures again.
    pub fn uncropped(&self, ids: &HashSet<String>) -> Self {
        self.map(ids, |element, fields| {
            let shown = shown(element);
            if shown.crop.is_some() {
                fields.insert("crop".into(), Value::Null);
                set_area(fields, around_same_center(element, shown.whole));
            }
        })
    }

    /// Puts the whole of a picture behind the part that shows, for the time in which it is cropped.
    pub fn with_whole_behind(&self, id: &str) -> Self {
        let only = HashSet::from([id.to_owned()]);
        let whole = self.uncropped(&only).map(&only, |element, fields| {
            fields.insert("id".into(), json!(format!("whole-{id}")));
            fields.insert("opacity".into(), json!(element.opacity * OPACITY_BEHIND));
            fields.insert("frameId".into(), Value::Null);
            fields.insert("link".into(), Value::Null);
        });
        self.with_piece_before(id, &whole)
    }
}
