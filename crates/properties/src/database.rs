//! Databases: folders whose folder note has a `database` property with views and row templates.
//!
//! [`Database`] holds the rows of one folder. [`Database::evaluate`] filters, sorts and groups
//! them for a view, and [`Evaluation::apply`] brings the result up to date after one row changes.

mod calendar;
mod config;
mod entries;
mod environment;
mod evaluation;
mod field;
mod filter;
mod note;
mod path;
mod preset;
mod row;
mod sort;
mod store;

pub use calendar::{CalendarDay, IsoDay, month_grid};
pub use config::{
    ConfigError, DatabaseConfig, DatabaseNote, Filter, FilterOperator, RowTemplate, Sort,
    SortDirection, View, ViewKind,
};
pub use entries::Entries;
pub use environment::Environment;
pub use evaluation::{Evaluation, Group, GroupKey};
pub use note::{SettingsError, change_settings, new_row_text};
pub use path::{
    database_folder, database_note_path, is_database_note_path, is_row_path, row_title,
};
pub use preset::{
    BuiltPreset, Preset, PresetError, PresetNote, PresetOption, PresetProperty, shared_values,
};
pub use row::{Row, RowFace, excerpt};
pub use sort::reorder_titles;
pub use store::{Change, Database, RowId};

/// Stands for the title of the note in filters and sorts.
pub const TITLE_KEY: &str = "$title";
/// Stands for the time of the last change to the file in filters and sorts.
pub const EDITED_KEY: &str = "$edited";
