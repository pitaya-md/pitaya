use gpui::SharedString;
use markdown::{PropertyChange, Value};
use properties::NOTE_ICON;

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
    use properties::{PropertyMap, is_note_icon, note_icon};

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
