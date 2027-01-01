//! The values of a row, as the properties of its note.

use import::Fitted;
use markdown::{PropertyChange, Value};

use crate::{
    column::{Cell, Kind, Reading, cells, choices, shown_text, stamp, words},
    convert::Page,
    database::Database,
    number::number,
};
use html_markdown::dom::Node;

impl Page<'_> {
    /// `fitted` are the properties of the vault for the columns of `database`, in their order.
    pub(crate) fn properties(
        &mut self,
        root: Node<'_>,
        database: &Database,
        fitted: &[Fitted],
    ) -> Vec<PropertyChange> {
        let mut changes = Vec::new();
        let mut fitted = fitted.iter();
        let cells = cells(root);
        for column in &database.columns {
            let mut places = fitted.by_ref().take(column.width());
            let (Some(own), whole) = (places.next(), places.next()) else {
                break;
            };
            let Some(cell) = cells.iter().find(|cell| cell.name == column.name) else {
                continue;
            };
            let mut set = |fitted: &Fitted, value: Option<Value>| {
                let key = fitted.key.clone();
                changes.extend(value.map(|value| PropertyChange::Set { key, value }));
            };
            set(own, self.value(cell, column.reading, own));
            if let (Some(whole), Reading::Date(_)) = (whole, column.reading) {
                let (text, stamp) = stamp(cell.value, self.file.entry.year);
                let has_more = stamp.is_some_and(|stamp| stamp.has_more);
                set(whole, has_more.then_some(Value::String(text)));
            }
        }
        changes
    }

    fn value(&mut self, cell: &Cell<'_>, reading: Reading, fitted: &Fitted) -> Option<Value> {
        let list = |items: Vec<Value>| (!items.is_empty()).then_some(Value::List(items));
        match reading {
            Reading::Text => {
                let text = self.plain(cell);
                (!text.is_empty()).then_some(Value::String(text))
            }
            Reading::Number => number(&shown_text(cell.value)).map(|(number, _)| number),
            Reading::Checkbox => {
                let is_on = cell
                    .value
                    .find(|node| node.has_class("checkbox-on"))
                    .is_some();
                Some(Value::Bool(is_on))
            }
            Reading::Choice { is_multiple } => {
                let choices = choices(cell.value);
                let mut ids = choices
                    .iter()
                    .filter_map(|(label, _)| fitted.option(label.as_str()));
                match is_multiple {
                    true => list(ids.collect()),
                    false => ids.next(),
                }
            }
            Reading::Date(order) => {
                let (_, stamp) = stamp(cell.value, self.file.entry.year);
                stamp?.day(order).map(Value::String)
            }
            Reading::People => {
                let is_user = |node: &Node<'_>| node.has_class("user");
                let mut people: Vec<_> = cell.value.walk().filter(is_user).collect();
                if people.is_empty() {
                    people.push(cell.value);
                }
                let names = people.iter().map(|person| words(&shown_text(*person)));
                let names = names.filter(|name| !name.is_empty());
                list(names.map(Value::String).collect())
            }
            Reading::Links => list(self.links(cell.value)),
        }
    }

    /// Related pages and files. What is not in the archive keeps its name or its address.
    fn links(&mut self, value: Node<'_>) -> Vec<Value> {
        let mut links = Vec::new();
        let mut seen = Vec::new();
        for node in value.walk() {
            let Some(address) = linked(node) else {
                continue;
            };
            // A picture is also a link to itself.
            if seen.contains(&address) {
                continue;
            }
            seen.push(address);
            let name = words(&shown_text(node));
            let link = match self.source.follow(self.file, address) {
                Some(target) => {
                    self.link_to(target, if target.title.is_some() { &name } else { "" })
                }
                None if address.starts_with("http://") || address.starts_with("https://") => {
                    match self.is_notion(address) && !name.is_empty() {
                        true => name,
                        false => address.to_owned(),
                    }
                }
                None => {
                    self.miss(address);
                    name
                }
            };
            if !link.is_empty() {
                links.push(Value::String(link));
            }
        }
        if links.is_empty() {
            let text = words(&shown_text(value));
            links.extend((!text.is_empty()).then_some(Value::String(text)));
        }
        links
    }

    fn is_notion(&self, address: &str) -> bool {
        crate::source::is_notion_address(address)
    }

    /// Text that is not Markdown, with its links as they can be written there.
    fn plain(&mut self, cell: &Cell<'_>) -> String {
        let mut text = String::new();
        self.add_plain(cell.value, &mut text);
        let text = text.trim();
        match cell.kind {
            Kind::Text | Kind::Unknown => text.to_owned(),
            _ => words(text),
        }
    }

    fn add_plain(&mut self, node: Node<'_>, text: &mut String) {
        if let Some(own) = node.own_text() {
            return text.push_str(own);
        }
        if node.has_class("icon") || matches!(node.name(), "svg" | "style" | "script") {
            return;
        }
        if node.has_class("checkbox") {
            let is_on = node.has_class("checkbox-on");
            return text.push_str(if is_on { "true" } else { "false" });
        }
        if node.name() == "br" {
            return text.push('\n');
        }
        // Values of a list stand next to each other, with nothing between them.
        let is_value = |node: Node<'_>| {
            crate::column::is_choice(node) || node.has_class("user") || node.name() == "a"
        };
        if let Some(address) = node.attribute("href").filter(|_| node.name() == "a") {
            let label = words(&shown_text(node));
            let link = match self.source.follow(self.file, address) {
                Some(target) => self.link_to(target, &label),
                None if label.is_empty() => address.to_owned(),
                None if !address.contains("://") || self.is_same(address, &label) => label,
                None => format!("{label} ({address})"),
            };
            return text.push_str(&link);
        }
        let mut follows_value = false;
        for child in node.children() {
            let is_next = is_value(child);
            if follows_value && is_next {
                text.push_str(", ");
            }
            self.add_plain(child, text);
            follows_value = is_next;
        }
    }

    fn is_same(&self, address: &str, label: &str) -> bool {
        let bare = |text: &str| {
            let text = text.split_once("://").map_or(text, |(_, rest)| rest);
            text.trim_end_matches('/').to_owned()
        };
        bare(address) == bare(label)
    }
}

fn linked(node: Node<'_>) -> Option<&str> {
    match node.name() {
        "a" => node.attribute("href"),
        "img" if !node.has_class("icon") => node.attribute("src"),
        _ => None,
    }
}
