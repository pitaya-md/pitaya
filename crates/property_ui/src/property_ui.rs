//! The values of properties and the controls that change them, for the card of a note and for
//! databases.

mod choice_list;
mod definition_editor;
mod look;
mod text_editor;
mod value_cell;
mod value_edit;
mod value_list;
mod value_view;
mod vault_properties;

use gpui::App;

pub use choice_list::{Choice, ChoiceList};
pub use definition_editor::DefinitionEditor;
pub use look::{
    Chip, color_dot, color_name, option_color, property_icon, property_name, short_date, tint,
    type_icon,
};
pub use text_editor::TextEditor;
pub use value_cell::{ValueCell, ValueContext};
pub use value_edit::{PropertyEditError, edit_property};
pub use value_view::{ValueRoom, value_view};
pub use vault_properties::{VaultProperties, VaultSchemaError, read_schema};

language::translations!();

/// Binds the keys of the controls and reads the properties of every vault that opens. Every crate
/// that shows them calls it.
pub fn init(cx: &mut App) {
    vault_properties::follow_vaults(cx);
    date_picker::init(cx);
    choice_list::bind_keys(cx);
}
