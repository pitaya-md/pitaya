//! The GPUI text editor: buffer, selections, history, layout and decorations.

mod accessible;
pub mod actions;
mod blink;
mod brackets;
mod buffer;
mod decoration;
mod display;
mod editing;
mod element;
mod folding;
mod height_map;
mod hover;
mod input;
mod line_layout;
mod line_numbers;
mod link;
mod modal;
mod motion;
mod mouse;
mod pairs;
mod reading;
mod style;
mod table;
mod table_tools;
mod view;
mod viewport;
mod widget;

pub use actions::bind_default_keys;
pub use buffer::{Buffer, BufferEvent};
pub use decoration::{
    Decoration, DecorationError, DecorationKind, DecorationRef, DecorationSet, LeadingBar,
    LineBorder, LineStyle, MarkHover, MarkStyle, Replacement, TableStyle,
};
pub use display::LayerId;
pub use folding::{FoldControl, Folding};
pub use link::ClickableLink;
pub use modal::CaretShape;
pub use pairs::Pairs;
pub use style::EditorStyle;
pub use table::CellEdit;
pub use table_tools::{TableChange, TableEdit};
pub use text::{
    Bias, ChangeSet, Edit, EditError, EditKind, FindError, FindOptions, FindQuery, LineEnding,
    Origin, Selection, Selections, Snapshot, Transaction, Version,
};
pub use view::{Editor, EditorEvent};
pub use widget::{Widget, WidgetContext};
