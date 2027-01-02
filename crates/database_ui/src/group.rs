use gpui::{AnyElement, App, Hsla, IntoElement, SharedString};
use language::tr;
use properties::database::GroupKey;
use property_ui::{Chip, ValueContext, ValueRoom, option_color, property_name, value_view};
use ui::{Label, ThemeContext, Tone};

use crate::open_database::Ready;

/// What tells the groups of a view apart.
pub(crate) fn group_id(key: &GroupKey) -> String {
    match key {
        GroupKey::All => String::new(),
        GroupKey::Option(option) => option.id.to_string(),
        GroupKey::Checked(is_on) => is_on.to_string(),
        GroupKey::Value { key, .. } => format!("={key}"),
        GroupKey::NoValue => "-".to_owned(),
    }
}

fn property_of(ready: &Ready) -> Option<SharedString> {
    let key = ready.group_key()?;
    let property = ready.database.property(key)?;
    Some(property_name(property).to_owned().into())
}

/// The name of a group for people who hear it.
pub(crate) fn group_name(key: &GroupKey, ready: &Ready) -> SharedString {
    let property = property_of(ready).unwrap_or_default();
    match key {
        GroupKey::All => tr!("All notes").into(),
        GroupKey::Checked(true) => property,
        GroupKey::Checked(false) => tr!("Not {property}").into(),
        GroupKey::NoValue => tr!("No {property}").into(),
        key => key.label().unwrap_or_default().into(),
    }
}

/// The color that the person chose for the option of a group.
pub(crate) fn group_color(key: &GroupKey, cx: &App) -> Option<Hsla> {
    match key {
        GroupKey::Option(option) => Some(option_color(option.color, cx.theme())),
        _ => None,
    }
}

pub(crate) fn group_label(
    key: &GroupKey,
    ready: &Ready,
    context: &ValueContext,
    cx: &App,
) -> AnyElement {
    match key {
        GroupKey::Option(option) => {
            Chip::new(option.label.to_string(), group_color(key, cx)).into_any_element()
        }
        GroupKey::Value { value, .. } => {
            let property = ready.group_key();
            match property.and_then(|key| ready.database.property(key)) {
                Some(property) => value_view(property, Some(value), ValueRoom::Line, context, cx),
                None => Label::new(group_name(key, ready)).into_any_element(),
            }
        }
        _ => {
            let name = Label::new(group_name(key, ready));
            name.tone(Tone::Secondary).into_any_element()
        }
    }
}
