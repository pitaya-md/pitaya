//! Incremental Markdown parsing: blocks, inline spans, frontmatter, links, tags and tasks.
//!
//! [`Document::parse`] reads a whole note and [`Document::edit`] updates it after a change. Every
//! element keeps the ranges of its syntax markers, so that a preview can hide them.

mod block;
mod block_parser;
mod callout;
mod chars;
mod conflict;
mod cursor;
mod date;
mod document;
mod embed;
mod frontmatter;
mod frontmatter_patch;
mod html;
mod inline;
mod inline_parser;
mod link;
mod metadata;
mod patch;
mod span;
mod table;
mod tag;
mod task;
mod task_patch;
mod wikilink;
mod yaml_writer;

pub use block::{
    Alignment, Block, BlockKind, Callout, CodeBlock, Fence, FencedText, Fold, FootnoteDefinition,
    Heading, HeadingMarkers, Line, LinkDefinition, List, ListItem, ListKind, Quote, Table,
    TableCell, TableRow, TaskMarker,
};
pub use callout::{callout_family, callout_names};
pub use conflict::{Conflict, ConflictSide};
pub use date::{ClockTime, Date};
pub use document::{BlockId, Changes, Document, Edit, Error, Located, Piece, Section};
pub use embed::{is_image, split_size};
pub use frontmatter::{Frontmatter, FrontmatterError, Property, Value};
pub use frontmatter_patch::{
    PatchError, PropertyChange, create_frontmatter, patch_frontmatter, remove_frontmatter,
};
pub use inline::{
    Autolink, AutolinkKind, Inline, InlineKind, Link, LinkTarget, Marker, Segments, Styled,
    Subpath, Verbatim, WikiLink, WikiLinkKind,
};
pub use link::unescape;
pub use metadata::{NoteLink, OutlineHeading, Tag, Task};
pub use patch::{Patch, Replacement};
pub use span::Span;
pub use table::{is_table_cell, split_table_row};
pub use task::{Reminder, Repeat, RepeatUnit, TaskFields};
pub use task_patch::{ToggledTask, patch_task, toggle_task};

language::translations!();
