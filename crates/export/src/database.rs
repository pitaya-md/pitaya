use language::tr;
use properties::{
    Actor, Authors, BaseType, BuiltInType, NoteSource, PropertyType, ResolvedProperty, Value,
    database::{Database, Evaluation},
    is_empty, system_value, value_list,
};

use crate::CsvRow;

/// The rows that a view of a database shows, in its order, below a row with the names of its
/// columns.
///
/// Values are in the forms that other programs read: dates as in the notes, and the labels of
/// options and the names of people instead of their ids.
pub fn view_rows(database: &Database, evaluation: &Evaluation, authors: &Authors) -> Vec<CsvRow> {
    let columns = database.columns(evaluation.view());
    let names = columns.iter().map(|column| column.name().to_owned());
    let header = std::iter::once(tr!("Name").to_string())
        .chain(names)
        .collect();
    let rows = evaluation.rows().iter().filter_map(|id| database.row(*id));
    let rows = rows.map(|row| {
        let cells = columns.iter().map(|column| {
            let value = row.properties.get(column.key());
            let value = system_value(&column.kind(), value, &NoteSource::default());
            let base = column.base(&database.environment().types);
            value.map_or_else(String::new, |value| cell(column, base, &value, authors))
        });
        std::iter::once(row.title.clone()).chain(cells).collect()
    });
    std::iter::once(header).chain(rows).collect()
}

fn cell(column: &ResolvedProperty, base: BaseType, value: &Value, authors: &Authors) -> String {
    if is_empty(value) {
        return String::new();
    }
    let is_author = matches!(
        column.kind(),
        PropertyType::BuiltIn(BuiltInType::CreatedBy | BuiltInType::LastEditedBy)
    );
    let item = |value: &Value| {
        let text = value.to_text();
        let option = column.definition().and_then(|it| it.option(&text));
        if let Some(option) = option {
            return option.label.to_string();
        }
        if base == BaseType::Person || is_author {
            return author(&text, authors);
        }
        text.into_owned()
    };
    let items = value_list(Some(value)).iter().map(item);
    items.collect::<Vec<_>>().join(", ")
}

fn author(id: &str, authors: &Authors) -> String {
    match authors.resolve(id) {
        Actor::Person { person, .. } => person.label.clone(),
        Actor::Device { label, .. } => label.unwrap_or(id).to_owned(),
        Actor::Unknown => id.to_owned(),
    }
}
