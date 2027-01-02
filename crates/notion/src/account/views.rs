//! Views, with their filters and their sorting, and what the report says about a database.

use import::Fitted;
use language::tr;
use markdown::Value;
use notion_client::Id;
use percent_encoding::percent_decode_str;
use properties::{
    PropertyMap,
    database::{
        DatabaseConfig, Filter, FilterOperator, Sort, SortDirection, TITLE_KEY, View, ViewKind,
    },
};
use serde_json::Value as Json;

use super::{Account, Table, TableView, values::number};
use crate::{
    column::{Column, Kind, Reading, words},
    report::{MOST_ORDERED, cell, table_head},
};
use html_markdown::blocks::code_of;

/// What a view of Notion became.
pub(super) struct ViewChange {
    pub name: String,
    /// As Notion calls its layout.
    layout: String,
    /// Nothing when this app has no such view.
    kind: Option<ViewKind>,
    /// What is not the same, or why it is not here.
    pub lost: Vec<String>,
}

/// A property of a table as a view names it.
#[derive(Clone, Copy)]
enum Target<'a> {
    Title,
    Column {
        column: &'a Column,
        schema: &'a Json,
        /// One property of the vault, or two for a date with its whole text.
        fitted: &'a [Fitted],
    },
}

impl Target<'_> {
    fn key(&self) -> Option<&str> {
        match self {
            Self::Title => Some(TITLE_KEY),
            Self::Column { fitted, .. } => fitted.first().map(|fitted| &*fitted.key),
        }
    }
}

/// The table of a view.
struct Fields<'a> {
    account: &'a Account,
    title: &'a str,
    columns: Vec<(&'a str, Target<'a>)>,
}

impl Account {
    /// The settings for the note of a database, and what became of every view.
    pub(super) fn settings(
        &self,
        table: usize,
        fitted: &[Fitted],
    ) -> (DatabaseConfig, Vec<ViewChange>) {
        let order = &self.databases[table].order;
        let fields = Fields::new(self, table, fitted);
        let mut config = DatabaseConfig::default();
        config.views.retain(|_| false);
        let mut changes = Vec::new();
        for TableView { view, shown_in } in &self.tables[table].views {
            let layout = view["type"].as_str().unwrap_or("unknown").to_owned();
            let kind = match &*layout {
                "table" | "list" => Some(ViewKind::Table),
                "board" => Some(ViewKind::Board),
                "gallery" => Some(ViewKind::Gallery),
                "calendar" | "timeline" => Some(ViewKind::Calendar),
                _ => None,
            };
            let mut name = words(view["name"].as_str().unwrap_or_default());
            if name.is_empty() {
                name = kind.map_or_else(
                    || first_upper(&layout),
                    |kind| kind.display_name().to_owned(),
                );
            }
            if let Some(page) = shown_in {
                name.push_str(&format!(" ({page})"));
            }
            let mut lost = Vec::new();
            if let Some(kind) = kind {
                let id = config.add_view(kind);
                if let Some(target) = config.view_mut(&id) {
                    target.name.clone_from(&name);
                    fields.fill(target, view, &mut lost);
                    if target.sort.is_empty() && order.len() <= MOST_ORDERED {
                        target.order.clone_from(order);
                    }
                }
            } else {
                lost.push(tr!("This app has no such view").to_string());
            }
            changes.push(ViewChange {
                name,
                layout,
                kind,
                lost,
            });
        }
        if config.views.is_empty() {
            let id = config.add_view(ViewKind::Table);
            if let Some(view) = config.view_mut(&id).filter(|_| order.len() <= MOST_ORDERED) {
                view.order.clone_from(order);
            }
        }
        (config, changes)
    }

    /// What the report says about a database after its properties.
    pub(super) fn more(&self, index: usize, fitted: &[Fitted]) -> String {
        let mut text = String::new();
        let (_, views) = self.settings(index, fitted);
        if !views.is_empty() {
            text.push_str(&table_head(&[
                tr!("View"),
                tr!("In Notion"),
                tr!("Here"),
                tr!("Different"),
            ]));
        }
        for view in views {
            text.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                cell(&view.name),
                cell(&first_upper(&view.layout)),
                view.kind
                    .map_or(tr!("Left out").as_str(), ViewKind::display_name),
                cell(&view.lost.join(". ")),
            ));
        }
        let table = &self.tables[index];
        let columns = self.databases[index].columns.iter().zip(&table.fields);
        for (column, field) in columns {
            let name = cell(&column.name);
            let rollup = &field.schema["rollup"];
            if let Some(formula) = field.schema["formula"]["expression"].as_str() {
                let formula = code_of(formula, "").text;
                let title = tr!("Formula of {name}:");
                text.push_str(&format!("\n{title}\n\n{formula}\n"));
            } else if let Some(function) = rollup["function"].as_str() {
                let of = |name: &str| cell(rollup[name].as_str().unwrap_or("?"));
                let rollup = tr!(
                    "Rollup of {name}: {function} of {property} through {relation}",
                    function = function.replace('_', " "),
                    property = of("rollup_property_name"),
                    relation = of("relation_property_name")
                );
                text.push_str(&format!("\n{rollup}\n"));
            }
        }
        if table.has_buttons {
            text.push_str(&format!("\n{}\n", tr!("Its buttons stayed in Notion.")));
        }
        text
    }
}

fn first_upper(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

impl<'a> Fields<'a> {
    fn new(account: &'a Account, table: usize, mut fitted: &'a [Fitted]) -> Self {
        let Table { title, fields, .. } = &account.tables[table];
        let mut columns = Vec::new();
        for (column, field) in account.databases[table].columns.iter().zip(fields) {
            let (own, rest) = fitted.split_at(column.width().min(fitted.len()));
            fitted = rest;
            let target = Target::Column {
                column,
                schema: &field.schema,
                fitted: own,
            };
            columns.push((&*field.id, target));
        }
        Self {
            account,
            title,
            columns,
        }
    }

    /// Notion names a property by its id or by its name.
    fn find(&self, name: &str) -> Option<Target<'a>> {
        let decoded = |id: &str| percent_decode_str(id).decode_utf8_lossy().into_owned();
        let id = decoded(name);
        let name = words(name);
        if id == "title" {
            return Some(Target::Title);
        }
        let mut columns = self.columns.iter();
        let found = columns.find(|(own, _)| decoded(own) == id);
        if let Some((_, target)) = found {
            return Some(*target);
        }
        if name == self.title {
            return Some(Target::Title);
        }
        let is_named = |target: &Target<'_>| match target {
            Target::Column { column, .. } => column.name == name,
            Target::Title => false,
        };
        let mut targets = self.columns.iter().map(|(_, target)| *target);
        targets.find(is_named)
    }

    /// The times that Notion itself keeps, when the table shows them.
    fn of_kind(&self, name: &str) -> Option<Target<'a>> {
        let wanted = Kind::read(name);
        let mut targets = self.columns.iter().map(|(_, target)| *target);
        targets.find(|target| match target {
            Target::Column { column, .. } => column.kind == wanted,
            Target::Title => false,
        })
    }

    fn name(&self, property: &str) -> String {
        match self.find(property) {
            Some(Target::Column { column, .. }) => column.name.clone(),
            Some(Target::Title) => self.title.to_owned(),
            None => words(property),
        }
    }

    fn fill(&self, view: &mut View, source: &Json, lost: &mut Vec<String>) {
        let settings = &source["configuration"];
        self.add_columns(view, settings, lost);
        let layout = source["type"].as_str().unwrap_or_default();
        match layout {
            "list" => lost.push(tr!("A table instead of a list").to_string()),
            "timeline" => lost.push(tr!("A calendar instead of a timeline").to_string()),
            _ => {}
        }
        if let Some(date) = settings["date_property_id"].as_str() {
            match self.find(date) {
                Some(Target::Column { column, fitted, .. })
                    if matches!(column.reading, Reading::Date(_)) =>
                {
                    view.date = fitted.first().map(|fitted| fitted.key.clone());
                }
                _ => lost.push(tr!("Not by the date {date}", date = self.name(date))),
            }
        }
        if let Some(end) = settings["end_date_property_id"].as_str() {
            lost.push(tr!("Without the end {end}", end = self.name(end)));
        }
        self.add_group(view, &settings["group_by"], lost);
        if settings["sub_group_by"].is_object() {
            lost.push(tr!("Without its second groups").to_string());
        }
        let cover = &settings["cover"];
        match (cover["type"].as_str(), cover["property_id"].as_str()) {
            (Some("property"), Some(property)) => match self.find(property) {
                Some(Target::Column { column, fitted, .. }) if column.kind == Kind::File => {
                    view.cover = fitted.first().map(|fitted| fitted.key.clone());
                }
                _ => lost.push(tr!("Without its pictures").to_string()),
            },
            (Some(_), _) => lost.push(tr!("Without the pictures of the pages").to_string()),
            _ => {}
        }

        let mut filters = Vec::new();
        self.add_filters(&source["filter"], &mut filters, lost);
        for (property, condition) in source["quick_filters"].as_object().into_iter().flatten() {
            // One without a value is only a place to choose it.
            if let Some(condition) = condition.as_object().filter(|fields| !fields.is_empty()) {
                let mut condition = condition.clone();
                condition.insert("property".to_owned(), Json::String(property.clone()));
                self.add_filters(&Json::Object(condition), &mut filters, lost);
            }
        }
        view.filters = filters.into_iter().collect();
        for sort in source["sorts"].as_array().into_iter().flatten() {
            let (target, name) = match (sort["property"].as_str(), sort["timestamp"].as_str()) {
                (Some(property), _) => (self.find(property), self.name(property)),
                (None, Some(time)) => (self.of_kind(time), time.replace('_', " ")),
                _ => continue,
            };
            let key = target.and_then(|target| target.key().map(str::to_owned));
            // The notes keep the time of the last change.
            let is_edited = sort["timestamp"] == "last_edited_time";
            let edited = is_edited.then(|| properties::database::EDITED_KEY.to_owned());
            let Some(key) = edited.or(key) else {
                lost.push(tr!("Not sorted by {name}"));
                continue;
            };
            view.sort.push(Sort {
                key,
                direction: match sort["direction"].as_str() {
                    Some("descending") => SortDirection::Descending,
                    _ => SortDirection::Ascending,
                },
                other: PropertyMap::default(),
            });
        }
    }

    fn add_columns(&self, view: &mut View, settings: &Json, lost: &mut Vec<String>) {
        let Some(shown) = settings["properties"].as_array() else {
            return;
        };
        for property in shown.iter().filter(|property| property["visible"] != false) {
            let target = property["property_id"]
                .as_str()
                .and_then(|id| self.find(id));
            if let Some(Target::Column { fitted, .. }) = target {
                let keys = fitted.iter().map(|fitted| fitted.key.clone());
                view.columns.extend(keys);
            }
        }
        if view.columns.is_empty() && !shown.is_empty() && !self.columns.is_empty() {
            lost.push(tr!("Shows every property, not only the name").to_string());
        }
    }

    fn add_group(&self, view: &mut View, group: &Json, lost: &mut Vec<String>) {
        let Some(property) = group["property_id"].as_str() else {
            return;
        };
        let name = self.name(property);
        let by = group["group_by"].as_str();
        let can_group = |column: &Column| match view.kind {
            ViewKind::Board => matches!(column.reading, Reading::Choice { .. }),
            _ => match column.reading {
                Reading::Choice { .. } | Reading::People | Reading::Checkbox => true,
                Reading::Text => {
                    matches!(by, None | Some("exact")) && !group["group_by"].is_object()
                }
                _ => false,
            },
        };
        match self.find(property) {
            Some(Target::Column { column, fitted, .. }) if can_group(column) => {
                view.group = fitted.first().map(|fitted| fitted.key.clone());
                if by == Some("group") {
                    lost.push(tr!("Grouped by every option of {name}"));
                }
            }
            _ => lost.push(tr!("Not grouped by {name}")),
        }
    }

    /// A view here takes the rows that fit all of its filters.
    fn add_filters(&self, source: &Json, filters: &mut Vec<Filter>, lost: &mut Vec<String>) {
        if let Some(all) = source["and"].as_array() {
            for source in all {
                self.add_filters(source, filters, lost);
            }
        } else if source.is_object() {
            match self.filter(source) {
                Some(filter) => filters.push(filter),
                None => lost.push(tr!(
                    "Without the filter: {source}",
                    source = self.describe(source)
                )),
            }
        }
    }

    fn filter(&self, source: &Json) -> Option<Filter> {
        if let Some(all) = source["and"].as_array() {
            return match &all[..] {
                [one] => self.filter(one),
                _ => None,
            };
        }
        let Some(any) = source["or"].as_array() else {
            return self.condition(source);
        };
        // A filter can have a list of values, and only then is it met by any of them.
        let mut any = any.iter().map(|source| self.filter(source));
        let mut joined = any.next()??;
        let list = |filter: &Filter| match (&filter.operator, &filter.value) {
            (FilterOperator::Is, Some(Value::List(values))) => Some(values.clone()),
            (
                FilterOperator::Is,
                Some(value @ (Value::String(_) | Value::Integer(_) | Value::Float(_))),
            ) => Some(vec![value.clone()]),
            _ => None,
        };
        let mut values = None;
        for filter in any {
            let filter = filter?;
            if filter.key != joined.key {
                return None;
            }
            let values = values.get_or_insert(list(&joined)?);
            values.extend(list(&filter)?);
        }
        if let Some(values) = values {
            joined.value = Some(Value::List(values));
        }
        Some(joined)
    }

    fn condition(&self, source: &Json) -> Option<Filter> {
        let (kind, mut condition) = condition_of(source)?;
        let target = match source["property"].as_str() {
            Some(property) => self.find(property)?,
            None => self.of_kind(source["timestamp"].as_str()?)?,
        };
        if kind == "formula" {
            condition = condition.as_object()?.values().next()?;
        }
        let (operator, wanted) = condition.as_object()?.iter().next()?;
        let is_empty = match &**operator {
            "is_empty" => Some(FilterOperator::IsEmpty),
            "is_not_empty" => Some(FilterOperator::IsNotEmpty),
            _ => None,
        };
        let (operator, value) = match (target, is_empty) {
            // Every note has a name.
            (Target::Title, Some(_)) => return None,
            (Target::Column { column, .. }, Some(_)) if column.reading == Reading::Checkbox => {
                return None;
            }
            (_, Some(operator)) => (operator, None),
            (Target::Title, None) => {
                let (operator, value) = text_test(operator, wanted)?;
                (operator, Some(value))
            }
            (
                Target::Column {
                    column,
                    schema,
                    fitted,
                },
                None,
            ) => {
                let (operator, value) =
                    self.test(column, schema, fitted.first()?, kind, operator, wanted)?;
                (operator, Some(value))
            }
        };
        Some(Filter {
            key: target.key()?.to_owned(),
            operator,
            value,
            other: PropertyMap::default(),
        })
    }

    fn test(
        &self,
        column: &Column,
        schema: &Json,
        fitted: &Fitted,
        kind: &str,
        operator: &str,
        wanted: &Json,
    ) -> Option<(FilterOperator, Value)> {
        let is_or_not = match operator {
            "equals" | "contains" | "group_equals" => Some(FilterOperator::Is),
            "does_not_equal" | "does_not_contain" | "group_does_not_equal" => {
                Some(FilterOperator::IsNot)
            }
            _ => None,
        };
        match column.reading {
            _ if matches!(column.kind, Kind::Rollup | Kind::Verification) => None,
            Reading::Checkbox => {
                let is_checked = wanted.as_bool()? == (is_or_not? == FilterOperator::Is);
                Some((FilterOperator::Is, Value::Bool(is_checked)))
            }
            Reading::Choice { .. } => {
                let names = strings(wanted)?;
                let names = match operator.starts_with("group_") {
                    true => options_of(&schema["status"], &names)?,
                    false => names,
                };
                let ids = names.iter().map(|name| fitted.option(&words(name)));
                Some((is_or_not?, Value::List(ids.collect::<Option<_>>()?)))
            }
            // The one of the person who looks is not in a note.
            Reading::People | Reading::Text if kind == "people" => {
                let person = self.account.people.get(&Id::parse(wanted.as_str()?)?)?;
                Some((is_or_not?, Value::String(words(person))))
            }
            Reading::Text => text_test(operator, wanted),
            Reading::Number => {
                let operator = match operator {
                    "greater_than" => FilterOperator::Greater,
                    "greater_than_or_equal_to" => FilterOperator::GreaterOrEqual,
                    "less_than" => FilterOperator::Less,
                    "less_than_or_equal_to" => FilterOperator::LessOrEqual,
                    _ => is_or_not?,
                };
                Some((operator, number(wanted)?))
            }
            Reading::Date(_) => {
                let operator = match operator {
                    "after" => FilterOperator::Greater,
                    "on_or_after" => FilterOperator::GreaterOrEqual,
                    "before" => FilterOperator::Less,
                    "on_or_before" => FilterOperator::LessOrEqual,
                    "equals" => FilterOperator::Is,
                    _ => return None,
                };
                let day = match wanted.as_str()? {
                    "today" => "$today",
                    day if day.len() == 10 && day.parse::<jiff::civil::Date>().is_ok() => day,
                    _ => return None,
                };
                Some((operator, Value::String(day.to_owned())))
            }
            Reading::People | Reading::Links => None,
        }
    }

    /// As a person reads it, such as "Status equals Done".
    fn describe(&self, source: &Json) -> String {
        for (name, between) in [("and", " and "), ("or", " or ")] {
            if let Some(all) = source[name].as_array() {
                let all: Vec<_> = all.iter().map(|source| self.describe(source)).collect();
                return format!("({})", all.join(between));
            }
        }
        let name = match (source["property"].as_str(), source["timestamp"].as_str()) {
            (Some(property), _) => self.name(property),
            (None, Some(time)) => time.replace('_', " "),
            _ => "unknown".to_owned(),
        };
        let mut text = name;
        let mut next = condition_of(source).map(|(_, condition)| condition);
        while let Some(condition) = next.take() {
            match condition {
                Json::Object(fields) => {
                    // The kind of a value inside of a formula or a rollup says nothing to a person.
                    if let Some((name, value)) = fields.iter().next() {
                        let is_kind = value.as_object().is_some_and(|inside| !inside.is_empty());
                        if !is_kind || matches!(&**name, "any" | "every" | "none") {
                            text.push_str(&format!(" {}", name.replace('_', " ")));
                        }
                        next = Some(value);
                    }
                }
                Json::Bool(true) => {}
                Json::String(value) => {
                    let person = Id::parse(value).and_then(|id| self.account.people.get(&id));
                    text.push_str(&format!(" {}", person.unwrap_or(value).replace('_', " ")));
                }
                Json::Array(_) => {
                    let values = strings(condition).unwrap_or_default();
                    text.push_str(&format!(" {}", values.join(", ")));
                }
                value => text.push_str(&format!(" {value}")),
            }
        }
        text
    }
}

/// The type of a condition and the condition itself.
fn condition_of(source: &Json) -> Option<(&str, &Json)> {
    let mut fields = source.as_object()?.iter();
    let (kind, condition) = fields.find(|(_, value)| value.is_object())?;
    Some((kind, condition))
}

fn text_test(operator: &str, wanted: &Json) -> Option<(FilterOperator, Value)> {
    let operator = match operator {
        "equals" => FilterOperator::Is,
        "does_not_equal" => FilterOperator::IsNot,
        "contains" => FilterOperator::Contains,
        "does_not_contain" => FilterOperator::NotContains,
        _ => return None,
    };
    Some((operator, Value::String(wanted.as_str()?.to_owned())))
}

/// One text or a list of them.
fn strings(value: &Json) -> Option<Vec<&str>> {
    match value.as_array() {
        Some(values) => values.iter().map(Json::as_str).collect(),
        None => Some(vec![value.as_str()?]),
    }
}

/// The names of the options in these groups of a status.
fn options_of<'s>(status: &'s Json, groups: &[&str]) -> Option<Vec<&'s str>> {
    let mut names = Vec::new();
    for group in groups {
        let mut known = status["groups"].as_array()?.iter();
        let group = known.find(|known| known["name"] == **group)?;
        for id in group["option_ids"].as_array()? {
            let mut options = status["options"].as_array()?.iter();
            let option = options.find(|option| option["id"] == *id)?;
            names.push(option["name"].as_str()?);
        }
    }
    Some(names)
}
