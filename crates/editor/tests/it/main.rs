#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod buffer;
mod clipboard;
mod decoration;
mod editing;
mod find;
mod folding;
mod geometry;
mod input_method;
mod movement;
mod reader;
#[cfg(target_os = "macos")]
mod shaping;
mod support;
mod viewport;
