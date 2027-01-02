//! Reads a web page and writes it as Markdown.
//!
//! [`markdown_of`] does it for any page, and [`markdown_with`] for the pages of an app that adds a few
//! elements of its own. An importer that knows more about its pages walks the [`dom`] on its own, and writes
//! with [`inline`] and [`blocks`].

pub mod blocks;
mod convert;
pub mod dom;
pub mod inline;

pub use convert::{Page, checkbox, markdown_of, markdown_with};
