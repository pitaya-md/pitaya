//! Reads PDF files in a process of their own.
//!
//! A file from outside can make its reader loop, use up memory or crash. So the app never reads one
//! itself: a [`Reader`] starts a child that gets the bytes of the file through a pipe and answers
//! with pictures, text and the outline. The child ends when it takes too long, when it needs too much memory, and
//! when the pipe closes. On Linux the system also keeps it from files, the network and other programs.

mod child;
mod draw;
mod fonts;
mod links;
mod memory;
mod outline;
mod page;
mod protocol;
mod reader;

language::translations!();
#[cfg(feature = "test-support")]
pub mod sample;
mod text;

pub use child::run_as_child;
pub use outline::OutlineEntry;
pub use page::{CharBox, Link, LinkTarget, PageSize, PageText, PixelSize, Rect, WebAddress};
pub use protocol::Failure;
pub use reader::{Drawing, Error, Launch, Reader};

/// The argument with which the app starts itself as the child.
pub const CHILD_ARGUMENT: &str = "--read-pdf";
