use emoji_picker::parse_emoji;
use gpui::SharedString;
use markdown::{PropertyChange, Value};
use properties::PropertyMap;

/// The property that holds the emoji of a note.
pub const NOTE_ICON: &str = "icon";

/// The emoji that the properties of a note give it. Any other icon there is a property like others.
pub fn note_icon(properties: &PropertyMap) -> Option<SharedString> {
    match properties.get(NOTE_ICON)? {
        Value::String(text) => parse_emoji(text),
        _ => None,
    }
}

/// Whether a property is the icon that the note already shows above its title.
pub fn is_note_icon(key: &str, properties: &PropertyMap) -> bool {
    key == NOTE_ICON && note_icon(properties).is_some()
}

pub(crate) fn icon_change(icon: Option<SharedString>) -> PropertyChange {
    let key = NOTE_ICON.to_owned();
    match icon {
        Some(icon) => PropertyChange::Set {
            key,
            value: Value::String(icon.to_string()),
        },
        None => PropertyChange::Remove { key },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_is_read_back_from_the_note_that_it_was_written_to() {
        let patch = markdown::patch_frontmatter("Text", &[icon_change(Some("🚀".into()))]).unwrap();
        let written = patch.apply("Text");
        assert_eq!(
            note_icon(&PropertyMap::read(&written).unwrap()).unwrap(),
            "🚀"
        );

        let other = PropertyMap::read("---\nicon: book-open\n---\nText").unwrap();
        assert!(note_icon(&other).is_none() && !is_note_icon(NOTE_ICON, &other));
    }
}
