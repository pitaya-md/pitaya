//! The properties of Notion: what the rows of a database say about one, and what it becomes.

use std::collections::HashSet;

use import::{Column as NewColumn, Content};
use language::{Text, tr};
use markdown::Value;
use properties::{BuiltInType, Color, Label};

use crate::{
    Finding,
    date::{Order, Stamp},
    number::number,
};
use html_markdown::dom::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    Select,
    MultiSelect,
    Status,
    Date,
    Person,
    File,
    Checkbox,
    Url,
    Email,
    Phone,
    Place,
    Formula,
    Relation,
    Rollup,
    CreatedTime,
    CreatedBy,
    EditedTime,
    EditedBy,
    Id,
    Verification,
    Unknown,
}

impl Kind {
    /// Takes the names of the export and of the API.
    pub(crate) fn read(name: &str) -> Self {
        match name {
            "text" | "rich_text" => Self::Text,
            "number" => Self::Number,
            "select" => Self::Select,
            "multi_select" => Self::MultiSelect,
            "status" => Self::Status,
            "date" => Self::Date,
            "person" | "people" => Self::Person,
            "file" | "files" => Self::File,
            "checkbox" => Self::Checkbox,
            "url" => Self::Url,
            "email" => Self::Email,
            "phone_number" => Self::Phone,
            "place" => Self::Place,
            "formula" => Self::Formula,
            "relation" => Self::Relation,
            "rollup" => Self::Rollup,
            "created_time" => Self::CreatedTime,
            "created_by" => Self::CreatedBy,
            "last_edited_time" => Self::EditedTime,
            "last_edited_by" => Self::EditedBy,
            "auto_increment_id" | "unique_id" => Self::Id,
            "verification" => Self::Verification,
            _ => Self::Unknown,
        }
    }

    /// As Notion calls it.
    pub(crate) fn name(self) -> Text {
        match self {
            Self::Text => tr!("Text"),
            Self::Number => tr!("Number"),
            Self::Select => tr!("Select"),
            Self::MultiSelect => tr!("Multi-select"),
            Self::Status => tr!("Status"),
            Self::Date => tr!("Date"),
            Self::Person => tr!("Person"),
            Self::File => tr!("Files & media"),
            Self::Checkbox => tr!("Checkbox"),
            Self::Url => tr!("URL"),
            Self::Email => tr!("Email"),
            Self::Phone => tr!("Phone"),
            Self::Place => tr!("Place"),
            Self::Formula => tr!("Formula"),
            Self::Relation => tr!("Relation"),
            Self::Rollup => tr!("Rollup"),
            Self::CreatedTime => tr!("Created time"),
            Self::CreatedBy => tr!("Created by"),
            Self::EditedTime => tr!("Last edited time"),
            Self::EditedBy => tr!("Last edited by"),
            Self::Id => tr!("ID"),
            Self::Verification => tr!("Verification"),
            Self::Unknown => tr!("Unknown"),
        }
    }
}

/// The value of a property in one page.
pub(crate) struct Cell<'a> {
    pub name: String,
    pub kind: Kind,
    pub value: Node<'a>,
}

/// The properties of a page that is a row of a database.
pub(crate) fn cells(root: Node<'_>) -> Vec<Cell<'_>> {
    let Some(table) = root.find(|node| node.name() == "table" && node.has_class("properties"))
    else {
        return Vec::new();
    };
    let rows = table.walk().filter(|node| node.name() == "tr");
    let rows = rows.filter_map(|row| {
        let mut cells = row.elements();
        let (name, value) = (cells.next()?, cells.next()?);
        let kind = row
            .classes()
            .find_map(|class| class.strip_prefix("property-row-"));
        Some(Cell {
            name: words(&shown_text(name)),
            kind: Kind::read(kind.unwrap_or_default()),
            value,
        })
    });
    rows.filter(|cell| !cell.name.is_empty()).collect()
}

/// The text of a node without its icons.
pub(crate) fn shown_text(node: Node<'_>) -> String {
    if let Some(text) = node.own_text() {
        return text.to_owned();
    }
    if node.has_class("icon") || matches!(node.name(), "svg" | "style" | "script") {
        return String::new();
    }
    node.children().map(shown_text).collect()
}

pub(crate) fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The chosen options of a cell, with the color that Notion gives them.
pub(crate) fn choices(value: Node<'_>) -> Vec<(Label, Color)> {
    let is_choice = |node: &Node<'_>| is_choice(*node);
    let mut choices = value.walk().filter(is_choice).peekable();
    let whole = choices.peek().is_none().then_some(value);
    let choices = choices.chain(whole);
    let choices = choices.filter_map(|choice| {
        let label = Label::parse(&words(&shown_text(choice))).ok()?;
        let color = choice
            .walk()
            .find_map(|node| node.classes().find_map(color));
        Some((label, color.unwrap_or(Color::Gray)))
    });
    choices.collect()
}

pub(crate) fn is_choice(node: Node<'_>) -> bool {
    node.has_class("selected-value") || node.has_class("status-value")
}

fn color(class: &str) -> Option<Color> {
    let (_, name) = class.split_once("-color-")?;
    Some(color_named(&name.to_ascii_lowercase()))
}

pub(crate) fn color_named(name: &str) -> Color {
    match name {
        "blue" => Color::Blue,
        "green" => Color::Green,
        "red" => Color::Red,
        "yellow" => Color::Amber,
        "purple" => Color::Purple,
        "pink" => Color::Pink,
        "orange" => Color::Custom([0xd9, 0x73, 0x0d]),
        "brown" => Color::Custom([0x9f, 0x6b, 0x53]),
        _ => Color::Gray,
    }
}

/// The days of a cell, as one text and as what a program reads.
pub(crate) fn stamp(value: Node<'_>, year: Option<i16>) -> (String, Option<Stamp>) {
    let text = words(&shown_text(value).replace('@', " "));
    let times = || value.walk().filter(|node| node.name() == "time");
    let first = times().next();
    let machine = first.and_then(|time| time.attribute("datetime"));
    let stamp = Stamp::read(&text, machine, year);
    let stamp = stamp.map(|mut stamp| {
        stamp.has_more |= times().nth(1).is_some();
        stamp
    });
    (text, stamp)
}

/// What one page says about a property, which is all that deciding its type needs.
pub(crate) struct Seen {
    pub name: String,
    pub kind: Kind,
    pub sight: Sight,
}

#[derive(Clone)]
pub(crate) enum Sight {
    Empty,
    Any,
    Number(Option<String>),
    Choices(Vec<(Label, Color)>),
    Stamp(Option<Stamp>),
    /// A text that has to fit a type.
    Checked(String),
    /// Where its first link leads.
    Link(Option<String>),
}

impl Seen {
    pub(crate) fn of(cell: &Cell<'_>, year: Option<i16>) -> Self {
        let text = || words(&shown_text(cell.value));
        let sight = match cell.kind {
            Kind::Checkbox => Sight::Any,
            Kind::Select | Kind::MultiSelect | Kind::Status => match choices(cell.value) {
                choices if choices.is_empty() => Sight::Empty,
                choices => Sight::Choices(choices),
            },
            Kind::Relation => {
                let link = cell.value.find(|node| node.attribute("href").is_some());
                let link = link.and_then(|link| link.attribute("href"));
                Sight::Link(link.map(str::to_owned))
            }
            _ if text().is_empty() => Sight::Empty,
            Kind::Number | Kind::Id => Sight::Number(number(&text()).map(|(_, unit)| unit)),
            Kind::Date | Kind::CreatedTime | Kind::EditedTime => {
                Sight::Stamp(stamp(cell.value, year).1)
            }
            Kind::Url | Kind::Email | Kind::Phone => Sight::Checked(text()),
            _ => Sight::Any,
        };
        Self {
            name: cell.name.clone(),
            kind: cell.kind,
            sight,
        }
    }

    pub(crate) fn link(&self) -> Option<&str> {
        match &self.sight {
            Sight::Link(link) => link.as_deref(),
            _ => None,
        }
    }
}

/// How the cells of a column are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    Text,
    Number,
    Checkbox,
    Choice { is_multiple: bool },
    Date(Option<Order>),
    People,
    Links,
}

/// A property of a database of Notion.
pub(crate) struct Column {
    pub name: String,
    pub kind: Kind,
    pub reading: Reading,
    content: Content,
    /// What stood around its numbers.
    pub unit: Option<String>,
    /// Whether the whole value is in a second column, because a date of Pitaya is only a day.
    pub has_whole: bool,
    /// Whether some value did not fit the type, so that the column is text.
    pub is_unread: bool,
    /// The databases that a relation leads to.
    pub targets: Vec<usize>,
}

impl Column {
    /// `seen` is the same property in every page that has it.
    pub(crate) fn plan(seen: &[&Seen], targets: Vec<usize>) -> Option<Self> {
        let first = seen.first()?;
        let kind = first.kind;
        let mut column = Self {
            name: first.name.clone(),
            kind,
            reading: Reading::Text,
            content: Content::One(BuiltInType::Text),
            unit: None,
            has_whole: false,
            is_unread: false,
            targets,
        };
        if seen.iter().any(|seen| seen.kind != kind) {
            column.is_unread = true;
            return Some(column);
        }
        let sights = || seen.iter().map(|seen| &seen.sight);
        let read = match kind {
            Kind::Number | Kind::Id => {
                let mut units = HashSet::new();
                let is_number = sights().all(|sight| match sight {
                    Sight::Number(Some(unit)) => {
                        units.insert(unit);
                        true
                    }
                    Sight::Number(None) => false,
                    _ => true,
                });
                let unit = units.iter().next().filter(|unit| !unit.is_empty());
                // The id of a row can have letters, and is a name then.
                let is_name = kind == Kind::Id && unit.is_some();
                if !is_number || units.len() > 1 || is_name {
                    column.is_unread = kind == Kind::Number;
                    return Some(column);
                }
                column.unit = unit.map(|unit| (*unit).clone());
                Some((Reading::Number, Content::One(BuiltInType::Number)))
            }
            Kind::Checkbox => Some((Reading::Checkbox, Content::One(BuiltInType::Checkbox))),
            Kind::Select | Kind::MultiSelect | Kind::Status => {
                let is_multiple = kind == Kind::MultiSelect;
                let mut labels = HashSet::new();
                let mut options = Vec::new();
                for sight in sights() {
                    if let Sight::Choices(choices) = sight {
                        let choices = choices.iter();
                        options.extend(
                            choices
                                .filter(|(label, _)| labels.insert(label.as_str().to_lowercase()))
                                .cloned(),
                        );
                    }
                }
                let content = Content::Choice {
                    is_multiple,
                    options,
                };
                Some((Reading::Choice { is_multiple }, content))
            }
            Kind::Date | Kind::CreatedTime | Kind::EditedTime => {
                let stamps = || {
                    sights().filter_map(|sight| match sight {
                        Sight::Stamp(stamp) => Some(stamp.as_ref()),
                        _ => None,
                    })
                };
                let orders = || stamps().flatten().filter_map(|stamp| stamp.order);
                let order = orders().next();
                let is_one = orders().all(|found| Some(found) == order);
                let is_date = |stamp: Option<&Stamp>| stamp.and_then(|stamp| stamp.day(order));
                if is_one && stamps().all(|stamp| is_date(stamp).is_some()) {
                    column.has_whole = stamps().flatten().any(|stamp| stamp.has_more);
                    Some((Reading::Date(order), Content::One(BuiltInType::Date)))
                } else {
                    None
                }
            }
            Kind::Url | Kind::Email | Kind::Phone => {
                let wanted = match kind {
                    Kind::Url => BuiltInType::Url,
                    Kind::Email => BuiltInType::Email,
                    _ => BuiltInType::Phone,
                };
                let fits = |sight: &Sight| match sight {
                    Sight::Checked(text) => wanted.validate(&Value::String(text.clone())).is_ok(),
                    _ => true,
                };
                let fits = sights().all(fits);
                fits.then_some((Reading::Text, Content::One(wanted)))
            }
            Kind::Person => Some((Reading::People, Content::People)),
            Kind::Relation | Kind::File => Some((Reading::Links, Content::Links)),
            Kind::Text
            | Kind::Place
            | Kind::Formula
            | Kind::Rollup
            | Kind::CreatedBy
            | Kind::EditedBy
            | Kind::Verification
            | Kind::Unknown => Some((Reading::Text, Content::One(BuiltInType::Text))),
        };
        match read {
            Some((reading, content)) => {
                column.reading = reading;
                column.content = content;
            }
            None => column.is_unread = true,
        }
        Some(column)
    }

    /// What the vault needs for it: one property, or two.
    pub(crate) fn wanted(&self) -> impl Iterator<Item = NewColumn> {
        let name = Label::parse(&self.name).ok();
        let whole = self.has_whole.then(|| format!("{} (Notion)", self.name));
        let whole = whole.and_then(|name| Label::parse(&name).ok());
        let own = name.map(|name| NewColumn {
            name,
            content: self.content.clone(),
        });
        let whole = whole.map(|name| NewColumn {
            name,
            content: Content::One(BuiltInType::Text),
        });
        own.into_iter().chain(whole)
    }

    /// How many properties [`Self::wanted`] has.
    pub(crate) fn width(&self) -> usize {
        1 + usize::from(self.has_whole)
    }

    /// The name of its type here.
    pub(crate) fn type_name(&self) -> &'static str {
        match &self.content {
            Content::One(kind) => kind.info().display_name,
            Content::People => BuiltInType::Person.info().display_name,
            Content::Choice { .. } => BuiltInType::Select.info().display_name,
            Content::Links => tr!("Links").as_str(),
        }
    }

    pub(crate) fn findings(&self) -> impl Iterator<Item = Finding> {
        let of_kind = match self.kind {
            Kind::Relation => Some(Finding::Relation),
            Kind::Formula | Kind::Rollup => Some(Finding::Computed),
            Kind::Unknown => Some(Finding::UnknownProperty),
            _ => None,
        };
        let others = [
            (self.unit.is_some(), Finding::Unit),
            (self.has_whole, Finding::WholeDate),
            (self.is_unread, Finding::UnreadColumn),
        ];
        let others = others.into_iter().filter(|(is_so, _)| *is_so);
        of_kind
            .into_iter()
            .chain(others.map(|(_, finding)| finding))
    }
}
