use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(200);

/// The way of a sidebar between closed and open.
///
/// Its content stays in place and fades while the page of the note moves over it or away from it.
#[derive(Debug, Default)]
pub(super) struct Slide {
    motion: Option<Motion>,
}

#[derive(Debug)]
struct Motion {
    from: f32,
    started: Instant,
    elapsed: Duration,
}

impl Slide {
    /// Goes on from the part that is in sight now, also when the user turns around on the way.
    pub fn start(&mut self, was_open: bool, now: Instant) {
        self.motion = Some(Motion {
            from: self.shown(was_open),
            started: now,
            elapsed: Duration::ZERO,
        });
    }

    pub fn stop(&mut self) {
        self.motion = None;
    }

    pub fn is_moving(&self) -> bool {
        self.motion.is_some()
    }

    /// Whether another frame is needed.
    pub fn advance(&mut self, now: Instant) -> bool {
        if let Some(motion) = &mut self.motion {
            motion.elapsed = now.duration_since(motion.started);
            if motion.elapsed >= DURATION {
                self.motion = None;
            }
        }
        self.is_moving()
    }

    /// How much of the sidebar is in sight, from 0 to 1.
    pub fn shown(&self, is_open: bool) -> f32 {
        let to = if is_open { 1.0 } else { 0.0 };
        self.motion.as_ref().map_or(to, |motion| {
            let time = motion.elapsed.as_secs_f32() / DURATION.as_secs_f32();
            let eased = 1.0 - (1.0 - time).powi(3);
            motion.from + (to - motion.from) * eased
        })
    }
}
