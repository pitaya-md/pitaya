use crate::{
    BuiltInType, NoteSource, PropertyMap, PropertyType, ResolvedProperty, is_empty,
    resolved::{DATABASE_KEY, TAGS_KEY},
    system_value,
};

/// The properties that a note shows, with its tags first.
///
/// `is_revealed` tells whether a person asked to see an empty property of this note.
pub fn visible_properties(
    properties: &[ResolvedProperty],
    note: &PropertyMap,
    source: &NoteSource,
    is_revealed: impl Fn(&str) -> bool,
) -> Vec<ResolvedProperty> {
    let mut visible: Vec<_> = properties
        .iter()
        .filter(|property| is_visible(property, note, source, &is_revealed))
        .cloned()
        .collect();
    if let Some(index) = visible
        .iter()
        .position(|property| property.key() == TAGS_KEY)
    {
        visible[..=index].rotate_right(1);
    } else if !properties.iter().any(|property| property.key() == TAGS_KEY)
        && (note.contains_key(TAGS_KEY) || is_revealed(TAGS_KEY))
    {
        visible.insert(0, ResolvedProperty::Tags);
    }
    visible
}

/// The properties that the menu offers to add.
pub fn hidden_properties(
    properties: &[ResolvedProperty],
    visible: &[ResolvedProperty],
) -> Vec<ResolvedProperty> {
    properties
        .iter()
        .filter(|property| !visible.iter().any(|shown| shown.key() == property.key()))
        .cloned()
        .collect()
}

fn is_visible(
    property: &ResolvedProperty,
    note: &PropertyMap,
    source: &NoteSource,
    is_revealed: impl Fn(&str) -> bool,
) -> bool {
    let key = property.key();
    if key == DATABASE_KEY {
        return false;
    }
    if is_revealed(key) {
        return true;
    }
    let value = note.get(key);
    let has_value = value.is_some_and(|value| !is_empty(value));
    let kind = property.kind();
    match kind {
        PropertyType::BuiltIn(BuiltInType::CreatedTime) => {
            system_value(&kind, value, source).is_some_and(|value| !is_empty(&value))
        }
        PropertyType::BuiltIn(
            BuiltInType::Id
            | BuiltInType::CreatedBy
            | BuiltInType::LastEditedTime
            | BuiltInType::LastEditedBy,
        ) => has_value,
        _ => {
            let hides_empty = property.definition().is_some_and(|definition| {
                definition.default_option_id.is_some() || definition.hide_when_empty == Some(true)
            });
            has_value || (value.is_some() && !hides_empty)
        }
    }
}
