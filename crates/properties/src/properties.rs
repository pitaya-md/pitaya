//! Typed frontmatter: property types, the vault schema, and databases over folders of notes.
//!
//! Everything here is a pure function or a value. The caller reads and writes the files, applies
//! the [`markdown::Patch`] of a [`markdown::PropertyChange`], and gives the clock, the identity
//! and the locale.

mod actor;
mod collation;
pub mod database;
mod definition;
mod edit;
mod kind;
mod note_icon;
mod property_map;
mod resolved;
mod schema;
mod suggestions;
mod system;
mod text;
mod value_edit;
mod visibility;

pub use actor::{Actor, Authors, Device, Person};
pub use collation::{Collation, CollationError, SortKey};
pub use definition::{
    Color, ColorError, Factory, IdError, Label, NewProperty, OptionId, OptionSort,
    PropertyDefinition, PropertyId, PropertyOption, Timestamp,
};
pub use edit::{
    EditError, InputKind, input_kind, missing_property_changes, property_change, property_link,
    read_draft, toggle_value,
};
pub use kind::{
    BaseType, BuiltInType, CustomPropertyType, InvalidValue, PropertyCodec, PropertyType,
    PropertyTypes, RegisterError, TypeInfo,
};
pub use markdown::Value;
pub use note_icon::{NOTE_ICON, is_note_icon, note_icon};
pub use property_map::{PropertyMap, from_json, is_empty, to_json, value_list};
pub use resolved::{ResolvedProperty, observe_lists, observe_properties, title_case};
pub use schema::{SchemaError, StoredSchema, VaultSchema};
pub use suggestions::{PropertyUsage, SuggestionIndex};
pub use system::{NoteEvent, NoteSource, NoteStamps, system_changes, system_value};
pub use value_edit::{ValueEdit, ValueEditError, tag_list};
pub use visibility::{hidden_properties, visible_properties};

language::translations!();
