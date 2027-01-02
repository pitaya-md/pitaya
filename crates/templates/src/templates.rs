//! Note templates, the values in them, and daily notes.
//!
//! [`Library`] works with the files in `.pitaya/templates/`, which the TypeScript apps use too.
//! The caller gives the time, so that a preview and the note made from it agree.

mod bundle;
mod daily;
mod definition;

language::translations!();
#[cfg(test)]
mod fixture_tests;
mod group;
mod library;
mod render;
mod share;
mod value;

pub use bundle::{Bundle, BundleError};
pub use daily::{DailyNote, DailyNotes};
pub use definition::{Origin, Remote, Template};
pub use group::{GroupKind, TemplateGroup, group_templates};
pub use library::{
    Insertion, Library, NewTemplate, NotePreview, NoteRequest, TemplateChanges, TemplateError,
};
pub use render::{Context, RenderError, format_date, render, render_value, unknown_values};
pub use share::{Audience, Share, ShareKey, SharedDatabase, SharedTemplate};
pub use value::{
    CustomValue, Segment, Transform, ValueGroup, ValueOption, ValueSource, file_name_parts,
    file_name_pattern, is_custom_value_name, split_segments, value_groups, value_label,
};
