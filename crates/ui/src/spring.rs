use std::{f32::consts::PI, time::Duration};

use gpui::{App, SpringConfig, SpringState};

/// What a person does not see any more, in pixels or in parts of a whole.
const STILL: f32 = 0.01;

/// A spring that takes this long to its target and then goes past it by `bounce`, from 0 to 1.
pub const fn spring(seconds: f32, bounce: f32) -> SpringConfig {
    let pace = 2. * PI / seconds;
    SpringConfig::new(pace * pace, 2. * pace * (1. - bounce), 1.)
}

/// A number on its way to a target. A new target keeps the speed that it has.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    state: SpringState,
    target: f32,
    config: SpringConfig,
}

impl Spring {
    pub fn at(value: f32, config: SpringConfig) -> Self {
        let state = SpringState {
            position: value,
            velocity: 0.,
        };
        Self {
            state,
            target: value,
            config,
        }
    }

    /// Starts with this many units a second.
    #[must_use]
    pub fn with_velocity(mut self, velocity: f32) -> Self {
        self.state.velocity = velocity;
        self
    }

    pub fn go_to(&mut self, target: f32) {
        self.target = target;
    }

    /// Moves the value without its target, for what was laid out in another place.
    pub fn shift(&mut self, by: f32) {
        self.state.position += by;
    }

    pub fn value(&self) -> f32 {
        self.state.position
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_still(&self) -> bool {
        self.is_near(STILL)
    }

    /// Whether it stays within this distance of its target.
    pub fn is_near(&self, distance: f32) -> bool {
        self.config.is_settled(self.state, self.target, distance)
    }

    /// Goes on for this long. With less motion it is at its target at once.
    pub fn advance(&mut self, elapsed: Duration, cx: &App) {
        let next = self
            .config
            .step(self.state, self.target, elapsed.as_secs_f32());
        let is_there = cx.reduce_motion() || self.config.is_settled(next, self.target, STILL);
        self.state = match is_there {
            true => SpringState {
                position: self.target,
                velocity: 0.,
            },
            false => next,
        };
    }
}
