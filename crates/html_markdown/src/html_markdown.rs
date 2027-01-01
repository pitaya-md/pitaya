//! Reads a web page and writes it as Markdown.
//!
//! [`markdown_of`] does it for any page. The importers of other apps know more about theirs, so they
//! walk the [`dom`] on their own, and write with [`inline`] and [`blocks`].

pub mod blocks;
mod convert;
pub mod dom;
pub mod inline;

pub use convert::markdown_of;
