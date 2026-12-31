//! Draws the DOM of a plugin with GPUI.
//!
//! [`PluginDocument`] is the interface's copy of a plugin's document. It follows the mutations that
//! the plugin sends and keeps the style of every node that shows. A [`DomView`] draws one node of
//! it, such as the content of a tab, and sends what the user does back to the plugin.

mod application_sheets;
mod area;
mod boxes;
mod control;
mod document;
mod events;
mod extent;
mod inline;
mod layout;
mod paint;
mod selection;
mod style;
mod svg;
mod text;
mod thumb;
mod told;
mod unsupported;
mod view;

pub use application_sheets::application_sheets;
pub use document::PluginDocument;
pub use unsupported::Unsupported;
pub use view::{DomView, ImageState, LayoutChanged, Resources, Sizes, Sizing};
