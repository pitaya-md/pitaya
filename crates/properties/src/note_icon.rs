use markdown::Value;

use crate::PropertyMap;

/// The property that holds the emoji of a note.
pub const NOTE_ICON: &str = "icon";

/// The emoji that the properties of a note give it. Any other icon there is a property like others.
pub fn note_icon(properties: &PropertyMap) -> Option<&str> {
    match properties.get(NOTE_ICON)? {
        Value::String(text) => emoji::parse_emoji(text),
        _ => None,
    }
}

/// Whether a property is the icon that the note already shows above its title.
pub fn is_note_icon(key: &str, properties: &PropertyMap) -> bool {
    key == NOTE_ICON && note_icon(properties).is_some()
}
