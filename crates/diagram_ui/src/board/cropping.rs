use std::collections::HashSet;

use drawing::turned;
use gpui::{AppContext, Context};

use super::{
    DrawingBoard, Tool,
    pointer::{Gesture, Selected},
};

type Place = (f64, f64);

/// The picture of which the user chooses the part that shows.
pub(super) struct Cropping {
    pub id: String,
    /// How many pixels its file has.
    pub pixels: Place,
}

/// Which sides the pointer pulls: the first or the last one, across and down. With none it takes
/// the part that shows elsewhere on the picture.
pub(super) type Sides = [Option<bool>; 2];

/// From the top left one on, clockwise.
const HANDLES: [Sides; 8] = [
    [Some(false), Some(false)],
    [None, Some(false)],
    [Some(true), Some(false)],
    [Some(true), None],
    [Some(true), Some(true)],
    [None, Some(true)],
    [Some(false), Some(true)],
    [Some(false), None],
];

impl DrawingBoard {
    /// The picture that is selected alone, when it may change.
    pub(super) fn croppable(&self) -> Option<&str> {
        let id = self.sheet.only(&self.selected)?;
        self.sheet.is_picture(id).then_some(id)
    }

    pub(super) fn start_cropping(&mut self, id: &str, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        if self.is_read_only(cx) || self.problem.is_some() {
            return;
        }
        self.tool = Tool::Select;
        self.selected = HashSet::from([id.to_owned()]);
        let (sheet, id) = (self.sheet.clone(), id.to_owned());
        let pixels = cx.background_spawn({
            let id = id.clone();
            async move { sheet.pixels_of(&id) }
        });
        self.measuring = Some(cx.spawn(async move |this, cx| {
            let pixels = pixels.await;
            this.update(cx, |this, cx| {
                this.measuring = None;
                if let Some(pixels) = pixels {
                    this.crop(id, pixels, cx);
                }
            })
            .ok();
        }));
        cx.notify();
    }

    fn crop(&mut self, id: String, pixels: (f64, f64), cx: &mut Context<Self>) {
        // The picture can be gone, or something else selected by now.
        if self.is_read_only(cx) || self.croppable() != Some(id.as_str()) {
            return;
        }
        self.cropping = Some(Cropping { id, pixels });
        self.sheet_version += 1;
        cx.notify();
    }

    pub(super) fn crop_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(picture) = self.croppable().map(str::to_owned) {
            self.start_cropping(&picture, cx);
        }
    }

    /// Says whether a picture was being cropped.
    pub(super) fn finish_cropping(&mut self, cx: &mut Context<Self>) -> bool {
        self.measuring = None;
        let was_cropping = self.cropping.take().is_some();
        if was_cropping {
            self.gesture = None;
            self.draft = None;
            self.sheet_version += 1;
            cx.notify();
        }
        was_cropping
    }

    /// Lets go of a picture that is gone or was left.
    pub(super) fn keep_cropping(&mut self) {
        let Some(cropping) = &self.cropping else {
            return;
        };
        if self.croppable() != Some(cropping.id.as_str()) {
            self.cropping = None;
            self.sheet_version += 1;
        }
    }

    pub(super) fn show_whole_picture(&mut self, cx: &mut Context<Self>) {
        let ids = self.selected.clone();
        self.change(|sheet| sheet.uncropped(&ids), cx);
    }

    /// The part that shows, and the whole picture around it.
    pub(super) fn cropping_areas(&self) -> Option<[Selected; 2]> {
        let cropping = self.cropping.as_ref()?;
        let sheet = self.draft();
        let (area, angle) = sheet.straight(&cropping.id)?;
        let part = Selected {
            area,
            angle,
            room: 0.,
        };
        let whole = sheet.whole_picture(&cropping.id)?;
        Some([
            part,
            Selected {
                area: whole,
                ..part
            },
        ])
    }

    /// Where the whole picture has its corners. It turns around the middle of the part that shows.
    pub(super) fn whole_corners(&self) -> Option<[Place; 4]> {
        let [part, whole] = self.cropping_areas()?;
        let [left, top, right, bottom] = whole.area;
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
        Some(corners.map(|corner| turned(corner, part.center(), part.angle)))
    }

    pub(super) fn cropping_handles(&self) -> Vec<(Sides, Place)> {
        let Some([part, _]) = self.cropping_areas() else {
            return Vec::new();
        };
        let [left, top, right, bottom] = part.area;
        let place = |side: Option<bool>, first: f64, last: f64| match side {
            Some(false) => first,
            Some(true) => last,
            None => (first + last) / 2.,
        };
        let handles = HANDLES.map(|sides| {
            let at = (place(sides[0], left, right), place(sides[1], top, bottom));
            (sides, turned(at, part.center(), part.angle))
        });
        handles.into()
    }

    /// What a press does while a picture is cropped. `None` when it is not on the part that shows.
    pub(super) fn grab_crop(&self, at: Place) -> Option<Gesture> {
        let [part, whole] = self.cropping_areas()?;
        let handles = self.cropping_handles().into_iter();
        let handle = handles
            .map(|(sides, place)| (sides, (place.0 - at.0).hypot(place.1 - at.1)))
            .filter(|(_, distance)| *distance <= self.reach() * 1.5)
            .min_by(|(_, one), (_, other)| one.total_cmp(other));
        let from = turned(at, part.center(), -part.angle);
        let [left, top, right, bottom] = part.area;
        let is_inside = from.0 > left && from.0 < right && from.1 > top && from.1 < bottom;
        let sides = match handle {
            Some((sides, _)) => sides,
            None if is_inside => [None, None],
            None => return None,
        };
        Some(Gesture::Crop {
            sides,
            from,
            part,
            whole: whole.area,
        })
    }
}

/// The part that shows after the pointer went from one place to another. It stays on the picture.
pub(super) fn part_after(
    sides: Sides,
    part: [f64; 4],
    whole: [f64; 4],
    by: Place,
    smallest: f64,
) -> [f64; 4] {
    let mut after = part;
    for (side, by) in [by.0, by.1].into_iter().enumerate() {
        let (first, last) = (part[side], part[side + 2]);
        let (from, to) = (whole[side].min(first), whole[side + 2].max(last));
        match sides[side] {
            Some(false) => after[side] = (first + by).clamp(from, (last - smallest).max(from)),
            Some(true) => after[side + 2] = (last + by).clamp((first + smallest).min(to), to),
            None if sides == [None, None] => {
                let by = by.clamp(from - first, to - last);
                (after[side], after[side + 2]) = (first + by, last + by);
            }
            None => {}
        }
    }
    after
}
