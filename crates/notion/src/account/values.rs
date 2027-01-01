//! The properties of a row, from what the API says about them.

use import::Fitted;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use markdown::PropertyChange;
use notion_client::Id;
use properties::{Color, Label};
use serde_json::Value as Json;

use super::{address_of, id_of, page::Writer, text::plain};
use crate::{
    Finding,
    column::{Kind, Reading, Sight, color_named, words},
    date::Stamp,
};

type Value = markdown::Value;

/// What the settings of a property say about its column.
pub(super) fn options(schema: &Json, kind: Kind) -> Sight {
    match kind {
        Kind::Select | Kind::MultiSelect | Kind::Status => {
            let settings = &schema[schema["type"].as_str().unwrap_or_default()];
            let options = settings["options"].as_array().into_iter().flatten();
            Sight::Choices(options.filter_map(choice).collect())
        }
        Kind::Number => {
            let format = schema["number"]["format"].as_str().unwrap_or("number");
            Sight::Number(Some(match format {
                "number" | "number_with_commas" => String::new(),
                format => format.replace('_', " "),
            }))
        }
        Kind::Id => {
            let prefix = schema["unique_id"]["prefix"].as_str();
            Sight::Number(Some(prefix.unwrap_or_default().to_owned()))
        }
        _ => Sight::Any,
    }
}

fn choice(option: &Json) -> Option<(Label, Color)> {
    let label = Label::parse(&words(option["name"].as_str()?)).ok()?;
    let color = option["color"].as_str().unwrap_or_default();
    Some((label, color_named(color)))
}

/// What a value says about its column, when it says more than the settings.
pub(super) fn sight(value: &Json, time_zone: &TimeZone) -> Option<Sight> {
    let kind = value["type"].as_str()?;
    let own = &value[kind];
    match Kind::read(kind) {
        Kind::Select | Kind::Status => choice(own).map(|choice| Sight::Choices(vec![choice])),
        Kind::MultiSelect => {
            let choices: Vec<_> = own.as_array()?.iter().filter_map(choice).collect();
            (!choices.is_empty()).then_some(Sight::Choices(choices))
        }
        Kind::Date => days(own, Some(time_zone)).map(|(stamp, _)| Sight::Stamp(Some(stamp))),
        Kind::CreatedTime | Kind::EditedTime => {
            let (day, _, _) = moment(own.as_str()?, Some(time_zone))?;
            Some(Sight::Stamp(Some(Stamp::known(day, true))))
        }
        Kind::Url | Kind::Email | Kind::Phone => {
            let text = own.as_str()?.trim();
            (!text.is_empty()).then(|| Sight::Checked(text.to_owned()))
        }
        // A prefix that the settings do not say.
        Kind::Id => own["prefix"]
            .as_str()
            .map(|prefix| Sight::Number(Some(prefix.to_owned()))),
        _ => None,
    }
}

/// The day of a time, the time as a person reads it, and whether it has an hour. Notion gives an hour
/// in the time zone that the person chose for it, and its own times in that of Greenwich.
fn moment(text: &str, time_zone: Option<&TimeZone>) -> Option<(Date, String, bool)> {
    if let Some(time_zone) = time_zone.filter(|_| text.ends_with('Z')) {
        let time: Timestamp = text.parse().ok()?;
        let time = time.to_zoned(time_zone.clone());
        let shown = time.strftime("%Y-%m-%d %H:%M").to_string();
        return Some((time.date(), shown, true));
    }
    let day = text.get(..10)?;
    let date = day.parse().ok()?;
    Some(match text.get(10..16) {
        Some(hour) => (
            date,
            format!("{day} {}", hour.trim_start_matches('T')),
            true,
        ),
        None => (date, day.to_owned(), false),
    })
}

/// The first day of a date of Notion, and all of it as a person reads it.
pub(super) fn days(date: &Json, time_zone: Option<&TimeZone>) -> Option<(Stamp, String)> {
    let (day, mut whole, mut has_more) = moment(date["start"].as_str()?, time_zone)?;
    let end = date["end"].as_str().and_then(|end| moment(end, time_zone));
    if let Some((_, end, _)) = end {
        whole.push_str(" → ");
        whole.push_str(&end);
        has_more = true;
    }
    if let Some(zone) = date["time_zone"].as_str() {
        whole.push_str(&format!(" ({zone})"));
    }
    Some((Stamp::known(day, has_more), whole))
}

impl Writer<'_> {
    /// `fitted` are the properties of the vault for the columns of the table, in their order.
    pub(super) fn properties(
        &mut self,
        page: &Json,
        table: usize,
        fitted: &[Fitted],
    ) -> Vec<PropertyChange> {
        let account = self.account;
        let values = page["properties"].as_object();
        let value_of = |id: &str| {
            let mut values = values?.values();
            values.find(|value| value["id"] == id)
        };
        let mut changes = Vec::new();
        let mut fitted = fitted.iter();
        let fields = &account.tables[table].fields;
        for (column, field) in account.databases[table].columns.iter().zip(fields) {
            let mut places = fitted.by_ref().take(column.width());
            let (Some(own), whole) = (places.next(), places.next()) else {
                break;
            };
            let Some(value) = value_of(&field.id) else {
                continue;
            };
            let mut set = |fitted: &Fitted, value: Option<Value>| {
                let key = fitted.key.clone();
                changes.extend(value.map(|value| PropertyChange::Set { key, value }));
            };
            if let Reading::Date(order) = column.reading {
                let days = self.days(value);
                let (stamp, text) = days.unzip();
                let day = stamp.and_then(|stamp: Stamp| stamp.day(order));
                set(own, day.map(Value::String));
                if let Some(whole) = whole {
                    let has_more = stamp.is_some_and(|stamp| stamp.has_more);
                    set(whole, text.filter(|_| has_more).map(Value::String));
                }
                continue;
            }
            set(own, self.value(value, column.reading, own));
        }
        changes
    }

    fn days(&self, value: &Json) -> Option<(Stamp, String)> {
        let zone = Some(&self.account.time_zone);
        let own = &value[value["type"].as_str()?];
        match own.as_str() {
            Some(time) => {
                let (day, whole, has_hour) = moment(time, zone)?;
                Some((Stamp::known(day, has_hour), whole))
            }
            None => days(own, zone),
        }
    }

    fn value(&mut self, value: &Json, reading: Reading, fitted: &Fitted) -> Option<Value> {
        let own = &value[value["type"].as_str()?];
        let list = |items: Vec<Value>| (!items.is_empty()).then_some(Value::List(items));
        match reading {
            Reading::Text | Reading::Date(_) => {
                let text = self.text(value);
                (!text.is_empty()).then_some(Value::String(text))
            }
            Reading::Number => number(own).or_else(|| number(&own["number"])),
            Reading::Checkbox => own.as_bool().map(Value::Bool),
            Reading::Choice { is_multiple } => {
                let chosen = own
                    .as_array()
                    .map_or(std::slice::from_ref(own), Vec::as_slice);
                let names = chosen.iter().filter_map(|option| option["name"].as_str());
                let mut ids = names.filter_map(|name| fitted.option(&words(name)));
                match is_multiple {
                    true => list(ids.collect()),
                    false => ids.next(),
                }
            }
            Reading::People => {
                let people = own.as_array().into_iter().flatten();
                let names = people.map(|person| self.person(person));
                list(names.map(Value::String).collect())
            }
            Reading::Links if value["type"] == "files" => list(self.files(value, own)),
            Reading::Links => {
                let pages = own.as_array().into_iter().flatten().filter_map(id_of);
                let links: Vec<_> = pages.map(|page| self.related(&page)).collect();
                list(links.into_iter().map(Value::String).collect())
            }
        }
    }

    /// A related page, or its address when it is not here, because nothing says its name.
    fn related(&mut self, page: &Id) -> String {
        match self.account.note_of(page) {
            Some(note) => self.links.to(note, ""),
            None => {
                self.findings.add(Finding::LinkToNotion, self.name);
                address_of(page)
            }
        }
    }

    fn files(&mut self, value: &Json, files: &Json) -> Vec<Value> {
        let id = value["id"].as_str().unwrap_or_default();
        let mut links = Vec::new();
        for (index, file) in files.as_array().into_iter().flatten().enumerate() {
            let address = file["external"]["url"].as_str();
            let link = match address {
                Some(address) => address.to_owned(),
                None => {
                    let name = file["name"].as_str().unwrap_or("file");
                    match self
                        .account
                        .file_of(self.page.clone(), format!("{id}/{index}"))
                    {
                        Some(path) => self.links.to(path, ""),
                        None => {
                            self.miss(name);
                            name.to_owned()
                        }
                    }
                }
            };
            links.push(Value::String(link));
        }
        links
    }

    pub(super) fn person(&self, person: &Json) -> String {
        let id = id_of(person);
        let known = id.as_ref().and_then(|id| self.account.people.get(id));
        let name = person["name"].as_str().or(known.map(String::as_str));
        match (name.map(words).filter(|name| !name.is_empty()), id) {
            (Some(name), _) => name,
            // Two people without a name are still two.
            (None, Some(id)) => format!("Person {}", &id.as_str()[..8]),
            (None, None) => String::new(),
        }
    }

    /// Any value as text.
    fn text(&mut self, value: &Json) -> String {
        let kind = value["type"].as_str().unwrap_or_default();
        let own = &value[kind];
        match kind {
            "rich_text" | "title" => self.plain_line(own),
            "formula" | "rollup" => self.text(own),
            "array" => {
                let values = own.as_array().into_iter().flatten();
                let texts: Vec<_> = values.map(|value| self.text(value)).collect();
                let texts: Vec<_> = texts.into_iter().filter(|text| !text.is_empty()).collect();
                texts.join(", ")
            }
            "unsupported" | "incomplete" => {
                self.findings.add(Finding::NotComputed, self.name);
                String::new()
            }
            "date" | "created_time" | "last_edited_time" => {
                self.days(value).map_or(String::new(), |(_, whole)| whole)
            }
            "select" | "status" => own["name"].as_str().unwrap_or_default().to_owned(),
            "multi_select" => {
                let names = own.as_array().into_iter().flatten();
                let names = names.filter_map(|option| option["name"].as_str());
                names.collect::<Vec<_>>().join(", ")
            }
            "people" => {
                let people = own.as_array().into_iter().flatten();
                let names = people.map(|person| self.person(person));
                names.collect::<Vec<_>>().join(", ")
            }
            "created_by" | "last_edited_by" if own.is_object() => self.person(own),
            "relation" => {
                let pages = own.as_array().into_iter().flatten().filter_map(id_of);
                let links = pages.map(|page| self.related(&page));
                links.collect::<Vec<_>>().join(", ")
            }
            "files" => {
                let files = own.as_array().into_iter().flatten();
                let names = files.filter_map(|file| file["name"].as_str());
                names.collect::<Vec<_>>().join(", ")
            }
            "unique_id" => match (own["prefix"].as_str(), own["number"].as_i64()) {
                (Some(prefix), Some(number)) => format!("{prefix}-{number}"),
                (None, Some(number)) => number.to_string(),
                _ => String::new(),
            },
            "place" => {
                let text = |name: &str| own[name].as_str().filter(|text| !text.is_empty());
                let place: Vec<_> = text("name").into_iter().chain(text("address")).collect();
                match (own["lat"].as_f64(), own["lon"].as_f64()) {
                    (Some(lat), Some(lon)) if place.is_empty() => format!("{lat}, {lon}"),
                    _ => place.join(", "),
                }
            }
            "verification" => own["state"].as_str().unwrap_or_default().to_owned(),
            _ => match own {
                Json::String(text) => text.trim().to_owned(),
                Json::Number(_) | Json::Bool(_) => own.to_string(),
                Json::Array(_) => plain(own),
                _ => String::new(),
            },
        }
    }
}

pub(super) fn number(number: &Json) -> Option<Value> {
    let whole = number.as_i64().map(Value::Integer);
    whole.or_else(|| number.as_f64().map(Value::Float))
}
