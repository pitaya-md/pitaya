//! The notes that the archive does not have: those of databases inside of a page, and the one that says
//! what became of the databases.

use import::Fitted;
use markdown::{PatchError, patch_frontmatter};
use notes_index::IncomingLinks;
use properties::database::DatabaseConfig;

use crate::{
    Source,
    column::{Column, Kind},
    database::Database,
    inline::{Line, Place, Style},
};

/// More rows than this stay in the order of their names, because the settings of a database would be
/// longer than the note.
const MOST_ORDERED: usize = 1000;

/// The settings with the table that the archive shows.
pub(crate) fn settings(database: &Database, fitted: &[Fitted]) -> DatabaseConfig {
    let mut config = DatabaseConfig::default();
    if let Some(view) = config.views.iter_mut().next() {
        let mut start = 0;
        for (index, column) in database.columns.iter().enumerate() {
            let own = fitted.iter().skip(start).take(column.width());
            start += column.width();
            if database.shown.contains(&index) {
                view.columns.extend(own.map(|fitted| fitted.key.clone()));
            }
        }
        if database.order.len() <= MOST_ORDERED {
            view.order.clone_from(&database.order);
        }
    }
    config
}

/// The note of a database that has no page of its own.
pub(crate) fn database_note(database: &Database, fitted: &[Fitted]) -> Result<String, PatchError> {
    let change = settings(database, fitted).change();
    Ok(patch_frontmatter("", &[change])?.apply(""))
}

pub(crate) fn report(source: &Source, links: &IncomingLinks, fitted: &[Vec<Fitted>]) -> String {
    let link = |database: &Database| {
        let text = database
            .note
            .as_ref()
            .and_then(|note| links.link_text(note));
        text.map_or_else(|| cell(&database.name), |text| format!("[[{text}]]"))
    };
    let mut text =
        "What the databases of Notion became here. Of their views, only the table that the \
                    export shows came along, without its filters and its sorting. Buttons and \
                    permissions are not in the export.\n"
            .to_owned();
    for (database, fitted) in source.databases.iter().zip(fitted) {
        let (title, rows) = match &database.note {
            Some(_) => (link(database), "row"),
            None if database.columns.is_empty() => continue,
            None => ("Pages outside of a database".to_owned(), "page"),
        };
        let plural = if database.row_count == 1 { "" } else { "s" };
        text.push_str(&format!(
            "\n## {title}\n\n{} {rows}{plural}\n",
            database.row_count
        ));
        if database.columns.is_empty() {
            continue;
        }
        text.push_str(
            "\n| In Notion | Type | Here | Type | Different |\n| --- | --- | --- | --- | --- |\n",
        );
        let mut fitted = fitted.iter();
        for column in &database.columns {
            let mut own = fitted.by_ref().take(column.width());
            let (name, whole) = (own.next(), own.next());
            let name = name.map_or("", |fitted| &*fitted.name);
            let targets = column
                .targets
                .iter()
                .map(|target| link(&source.databases[*target]));
            let different = different(column, whole, &targets.collect::<Vec<_>>());
            text.push_str(&format!(
                "| {} | {} | {} | {} | {different} |\n",
                cell(&column.name),
                column.kind.name(),
                cell(name),
                column.type_name(),
            ));
        }
    }
    text
}

fn different(column: &Column, whole: Option<&Fitted>, targets: &[String]) -> String {
    let mut parts = Vec::new();
    match column.kind {
        Kind::Relation if targets.is_empty() => parts.push("Links to the related notes".to_owned()),
        Kind::Relation => parts.push(format!("Links to the notes of {}", targets.join(", "))),
        Kind::Formula | Kind::Rollup => {
            parts.push("The value on the day of the export, not calculated again".to_owned());
        }
        Kind::CreatedTime | Kind::CreatedBy | Kind::EditedTime | Kind::EditedBy => {
            parts.push("The value in Notion, which does not change".to_owned());
        }
        Kind::Unknown => parts.push("A type that is not known, so it is text".to_owned()),
        _ => {}
    }
    if let Some(unit) = &column.unit {
        parts.push(format!("Without {}", cell(unit)));
    }
    if let Some(whole) = whole {
        let whole = cell(&whole.name);
        parts.push(format!("Only the day, and the hour or the end in {whole}"));
    }
    if column.is_unread {
        parts.push("Some values could not be read for sure, so it is text".to_owned());
    }
    parts.join(". ")
}

fn cell(text: &str) -> String {
    let mut line = Line::default();
    line.text(Style::default(), text);
    line.markdown(Place::Cell)
}
