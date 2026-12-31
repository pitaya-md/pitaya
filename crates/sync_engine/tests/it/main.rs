#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod engine;
mod leaks;
mod linking;
mod live;
mod live_simulation;
mod lost;
mod note_rules;
mod origins;
mod room_simulation;
mod secrecy;
mod simulation;
mod starts;
mod trades;
mod world;
