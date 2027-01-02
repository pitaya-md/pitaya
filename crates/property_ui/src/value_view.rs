use gpui::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled, div, prelude::FluentBuilder,
};
use jiff::{Timestamp, tz::TimeZone};
use language::{Text, tr};
use markdown::Date;
use markdown_ui::WholeLink;
use properties::{
    Actor, BaseType, BuiltInType, PropertyType, ResolvedProperty, Value, is_empty, tag_list,
    value_list,
};
use ui::{Icon, IconName, IconSize, Label, ThemeContext, Tone, rems_from_px};
use uuid::Uuid;

use crate::{
    ValueContext,
    look::{Chip, near_date, option_color, person, short_date},
};

fn text(text: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .truncate()
        .child(text.into())
        .into_any_element()
}

fn muted(words: Text) -> AnyElement {
    Label::new(words).tone(Tone::Muted).into_any_element()
}

/// Stands where a value would be.
pub(crate) fn nothing(words: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .min_w_0()
        .truncate()
        .text_color(cx.theme().colors.text_placeholder)
        .child(words.into())
        .into_any_element()
}

/// The site of an address and the way to the page there, which is cut in the middle.
fn address_parts(address: &str) -> (&str, String) {
    const START: usize = 8;
    const END: usize = 6;
    let address = address.trim();
    let shown = address.split_once("://").map_or(address, |(_, rest)| rest);
    let shown = shown.strip_prefix("www.").unwrap_or(shown);
    let end = shown.find(['/', '?', '#']).unwrap_or(shown.len());
    let (site, way) = shown.split_at(end);
    let count = way.chars().count();
    let way = match count {
        1 => String::new(),
        _ if count > START + END + 1 => {
            let start = way.chars().take(START);
            let end = way.chars().skip(count - END);
            start.chain(['…']).chain(end).collect()
        }
        _ => way.to_owned(),
    };
    (site, way)
}

/// A link stands out by a line below it, and an address also by its site.
fn link(site: &str, way: String, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    let way = (!way.is_empty()).then(|| {
        let way = div().min_w_0().truncate().child(way);
        way.text_color(colors.text_muted)
    });
    div()
        .min_w_0()
        .max_w_full()
        .flex()
        .border_b_1()
        .border_color(colors.border)
        .child(
            div()
                .flex_none()
                .max_w_full()
                .truncate()
                .child(site.to_owned()),
        )
        .children(way)
        .into_any_element()
}

fn chips(chips: impl IntoIterator<Item = Chip>, room: ValueRoom) -> AnyElement {
    let mut chips: Vec<_> = chips.into_iter().collect();
    if room == ValueRoom::Line
        && let Some(last) = chips.pop()
    {
        chips.push(last.may_shrink());
    }
    div()
        .min_w_0()
        .flex()
        .gap(rems_from_px(5.))
        .map(|row| match room {
            ValueRoom::Free => row.flex_wrap().py(rems_from_px(3.)),
            ValueRoom::Line => row.overflow_hidden(),
        })
        .children(chips)
        .into_any_element()
}

fn people(names: impl Iterator<Item = String>, room: ValueRoom, cx: &App) -> AnyElement {
    div()
        .min_w_0()
        .flex()
        .gap_x(rems_from_px(12.))
        .gap_y(rems_from_px(4.))
        .map(|row| match room {
            ValueRoom::Free => row.flex_wrap(),
            ValueRoom::Line => row.overflow_hidden(),
        })
        .children(names.map(|name| person(name, cx.theme())))
        .into_any_element()
}

/// How much room a value has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueRoom {
    /// As many lines as it needs, and words for a value that is not there.
    #[default]
    Free,
    /// One line, in a table or on a card.
    Line,
}

/// The value as people read it, in the text color of its place.
pub fn value_view(
    property: &ResolvedProperty,
    value: Option<&Value>,
    room: ValueRoom,
    context: &ValueContext,
    cx: &App,
) -> AnyElement {
    let properties = context.properties.read(cx);
    let Some(info) = property.info(properties.types()) else {
        let value = value.map(|value| value.to_text().into_owned());
        return div()
            .min_w_0()
            .flex()
            .gap(rems_from_px(6.))
            .child(text(value.unwrap_or_default()))
            .child(muted(tr!("Type unavailable")))
            .into_any_element();
    };
    let Some(value) = value.filter(|value| !is_empty(value)) else {
        return match room {
            ValueRoom::Free => nothing(tr!("Empty"), cx),
            ValueRoom::Line => div().into_any_element(),
        };
    };
    if matches!(property, ResolvedProperty::List { .. }) {
        let items = value_list(Some(value)).iter().map(|item| {
            let text = item.to_text();
            let link = WholeLink::read(&text);
            Chip::new(link.map_or(text.into_owned(), |link| link.label), None)
        });
        return chips(items, room);
    }
    match info.base {
        BaseType::Tags => {
            let tags = tag_list(Some(value)).into_iter();
            chips(
                tags.map(|tag| {
                    let color = context.tags.read(cx).color(&tag.to_lowercase());
                    Chip::tag(tag, color)
                }),
                room,
            )
        }
        BaseType::Select => {
            let items = value_list(Some(value)).iter();
            chips(
                items.map(|item| {
                    let id = item.to_text();
                    let option = property.definition().and_then(|it| it.option(&id));
                    match option {
                        Some(option) => {
                            let color = option_color(option.color, cx.theme());
                            Chip::new(option.label.to_string(), Some(color))
                        }
                        None => Chip::new(id.into_owned(), None),
                    }
                }),
                room,
            )
        }
        BaseType::Checkbox => {
            let is_on = *value == Value::Bool(true);
            let icon = Icon::new(IconName::Check).size(IconSize::XSmall);
            match is_on {
                true => icon.color(cx.theme().colors.accent).into_any_element(),
                false if room == ValueRoom::Line => div().into_any_element(),
                false => muted(tr!("Unchecked")),
            }
        }
        BaseType::Date => text(date_text(&property.kind(), &value.to_text(), room)),
        BaseType::Person => {
            let items = value_list(Some(value)).iter();
            let names = items.map(|item| author_name(&item.to_text(), context, cx));
            people(names, room, cx)
        }
        _ if is_author(property) => person(author_name(&value.to_text(), context, cx), cx.theme()),
        BaseType::Url => {
            let address = value.to_text();
            let (site, way) = address_parts(&address);
            link(site, way, cx)
        }
        BaseType::Email | BaseType::Phone => link(&value.to_text(), String::new(), cx),
        _ => text(value.to_text().into_owned()),
    }
}

fn is_author(property: &ResolvedProperty) -> bool {
    matches!(
        property.kind(),
        PropertyType::BuiltIn(BuiltInType::CreatedBy | BuiltInType::LastEditedBy)
    )
}

fn author_name(value: &str, context: &ValueContext, cx: &App) -> String {
    match context.properties.read(cx).authors().resolve(value) {
        Actor::Person { person, .. } => person.label.clone(),
        Actor::Device {
            is_current: true, ..
        } => tr!("This device").to_string(),
        Actor::Device { label, .. } => label.unwrap_or(tr!("Another device").as_str()).to_owned(),
        // The members are not known without a connection. Anything else is a name that someone wrote.
        Actor::Unknown if Uuid::try_parse(value).is_ok() => tr!("Unknown member").to_string(),
        Actor::Unknown => value.to_owned(),
    }
}

fn date_text(kind: &PropertyType, value: &str, room: ValueRoom) -> String {
    let has_time = matches!(
        kind,
        PropertyType::BuiltIn(BuiltInType::CreatedTime | BuiltInType::LastEditedTime)
    );
    if has_time && let Ok(time) = value.parse::<Timestamp>() {
        let time = time.to_zoned(TimeZone::system()).datetime().to_string();
        let (date, clock) = time.split_once('T').unwrap_or((&time, ""));
        if let Some(date) = Date::parse(date) {
            let clock = clock.get(..5).unwrap_or(clock);
            return format!("{}, {clock}", short_date(date));
        }
    }
    let date = value.get(..10).and_then(Date::parse);
    let Some(date) = date else {
        return value.to_owned();
    };
    match date_picker::today().filter(|_| room == ValueRoom::Line) {
        Some(today) => near_date(date, today),
        None => short_date(date),
    }
}
