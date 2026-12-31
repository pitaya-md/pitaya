//! Vim mode, tested with the keys that a person presses.

#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod line;
mod modes;
mod motions;
mod operators;
mod repeating;
mod support;
