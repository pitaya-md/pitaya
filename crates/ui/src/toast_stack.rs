use std::time::{Duration, Instant};

use gpui::{Pixels, ease_out_quint, px};

const DURATION: Duration = Duration::from_millis(500);
/// How many toasts show while they lie on each other.
const MOST_SHOWN: usize = 3;
/// How much smaller each toast is than the one in front of it.
const SHRINK: f32 = 0.1;

/// Where a toast is in the stack, and how much of it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    /// From the bottom of the stack to the bottom of the toast.
    pub(crate) bottom: Pixels,
    pub(crate) height: Pixels,
    /// How much of its full width the toast has.
    pub(crate) scale: f32,
    pub(crate) opacity: f32,
    pub(crate) content_opacity: f32,
}

impl Place {
    /// Below the stack, where a toast comes from and goes to.
    pub(crate) fn outside(self) -> Self {
        Self {
            bottom: self.height * -1.5,
            opacity: 0.0,
            ..self
        }
    }

    fn between(from: Self, to: Self, progress: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * progress;
        let mix_pixels = |from: Pixels, to: Pixels| from + (to - from) * progress;
        Self {
            bottom: mix_pixels(from.bottom, to.bottom),
            height: mix_pixels(from.height, to.height),
            scale: mix(from.scale, to.scale),
            opacity: mix(from.opacity, to.opacity),
            content_opacity: mix(from.content_opacity, to.content_opacity),
        }
    }
}

/// The places of toasts with these heights, the newest first. They lie on each other, with an edge
/// of the ones behind in sight, until the user looks at them.
pub(crate) fn places(heights: &[Pixels], gap: Pixels, is_open: bool) -> Vec<Place> {
    let front = heights.first().copied().unwrap_or_default();
    let mut below = px(0.0);
    let places = heights.iter().enumerate().map(|(index, height)| {
        if is_open {
            let bottom = below;
            below += *height + gap;
            return Place {
                bottom,
                height: *height,
                scale: 1.0,
                opacity: 1.0,
                content_opacity: 1.0,
            };
        }
        let scale = (1.0 - SHRINK * index as f32).max(0.0);
        Place {
            bottom: gap * index + front * (1.0 - scale),
            height: front * scale,
            scale,
            opacity: if index < MOST_SHOWN { 1.0 } else { 0.0 },
            content_opacity: if index == 0 { 1.0 } else { 0.0 },
        }
    });
    places.collect()
}

/// The way of a toast to its place.
pub(crate) struct Motion {
    from: Place,
    to: Place,
    start: Instant,
}

impl Motion {
    pub(crate) fn new(from: Place, to: Place, start: Instant) -> Self {
        Self { from, to, start }
    }

    pub(crate) fn target(&self) -> Place {
        self.to
    }

    pub(crate) fn is_over(&self, now: Instant) -> bool {
        now.duration_since(self.start) >= DURATION
    }

    pub(crate) fn place(&self, now: Instant) -> Place {
        if self.is_over(now) {
            return self.to;
        }
        let time = now.duration_since(self.start).as_secs_f32() / DURATION.as_secs_f32();
        Place::between(self.from, self.to, ease_out_quint()(time))
    }

    /// Goes on to another place from where the toast is now.
    pub(crate) fn turn(&mut self, to: Place, now: Instant) {
        if self.to != to {
            *self = Self::new(self.place(now), to, now);
        }
    }
}
