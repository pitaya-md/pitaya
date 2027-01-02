//! The notes that the archive does not have: those of databases inside of a page, and what the report
//! says about databases.

use import::Fitted;
use language::{Text, tr};
use markdown::{PatchError, patch_frontmatter};
use notes_index::IncomingLinks;
use properties::database::DatabaseConfig;

use crate::{
    Source,
    column::{Column, Kind},
    database::Database,
};
use html_markdown::inline::{Line, Place, Style};

/// More rows than this stay in the order of their names, because the settings of a database would be
/// longer than the note.
pub(crate) const MOST_ORDERED: usize = 1000;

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
    let mut about = about_databases(
        tr!(
            "What the databases of Notion became here. Of their views, only the table that the \
             export shows came along, without its filters and its sorting. Buttons and \
             permissions are not in the export."
        )
        .as_str(),
    );
    if !source.has_types() {
        let found = tr!(
            "An export as Markdown does not say the types of properties. Those below were found \
             by their values, and a property is text where a value could be something else. An \
             export as HTML has the types, and the options with their colors."
        );
        about.extend(["\n", found.as_str(), "\n"]);
    }
    let has_types = source.has_types();
    report_of(
        &source.databases,
        links,
        fitted,
        &about,
        has_types,
        |_, _| String::new(),
    )
}

pub(crate) fn about_databases(about: &str) -> String {
    format!("## {}\n\n{about}\n", tr!("Databases"))
}

/// `more` is what else there is to say about a database, by its index.
pub(crate) fn report_of(
    databases: &[Database],
    links: &IncomingLinks,
    fitted: &[Vec<Fitted>],
    about: &str,
    has_types: bool,
    more: impl Fn(usize, &[Fitted]) -> String,
) -> String {
    let link = |database: &Database| {
        let text = database
            .note
            .as_ref()
            .and_then(|note| links.link_text(note));
        text.map_or_else(|| cell(&database.name), |text| format!("[[{text}]]"))
    };
    let mut text = about.to_owned();
    for (index, (database, fitted)) in databases.iter().zip(fitted).enumerate() {
        let count = database.row_count;
        let (title, rows) = match &database.note {
            Some(_) => (
                link(database),
                tr!(count, one: "{count} row", other: "{count} rows"),
            ),
            None if database.columns.is_empty() => continue,
            None => (
                tr!("Pages outside of a database").to_string(),
                tr!(count, one: "{count} page", other: "{count} pages"),
            ),
        };
        text.push_str(&format!("\n### {title}\n\n{rows}\n"));
        if database.columns.is_empty() {
            text.push_str(&more(index, fitted));
            continue;
        }
        text.push_str(&table_head(&[
            tr!("In Notion"),
            tr!("Type"),
            tr!("Here"),
            tr!("Type"),
            tr!("Different"),
        ]));
        let mut places = fitted.iter();
        for column in &database.columns {
            let mut own = places.by_ref().take(column.width());
            let (name, whole) = (own.next(), own.next());
            let name = name.map_or("", |fitted| &*fitted.name);
            let targets = column
                .targets
                .iter()
                .map(|target| link(&databases[*target]));
            let different = different(column, whole, &targets.collect::<Vec<_>>());
            text.push_str(&format!(
                "| {} | {} | {} | {} | {different} |\n",
                cell(&column.name),
                if has_types {
                    column.kind.name()
                } else {
                    tr!("Not in the export")
                },
                cell(name),
                column.type_name(),
            ));
        }
        text.push_str(&more(index, fitted));
    }
    text
}

pub(crate) fn table_head(names: &[Text]) -> String {
    let names = names.iter().map(|name| format!(" {name} |"));
    let names: String = names.collect();
    format!(
        "\n|{names}\n|{}\n",
        " --- |".repeat(names.matches('|').count())
    )
}

fn different(column: &Column, whole: Option<&Fitted>, targets: &[String]) -> String {
    let mut parts = Vec::new();
    match column.kind {
        Kind::Relation if targets.is_empty() => {
            parts.push(tr!("Links to the related notes").to_string())
        }
        Kind::Relation => parts.push(tr!(
            "Links to the notes of {targets}",
            targets = targets.join(", ")
        )),
        Kind::Formula | Kind::Rollup => {
            parts.push(tr!("The value that it had in Notion, not calculated again").to_string());
        }
        Kind::CreatedTime | Kind::CreatedBy | Kind::EditedTime | Kind::EditedBy => {
            parts.push(tr!("The value in Notion, which does not change").to_string());
        }
        Kind::Unknown => parts.push(tr!("A type that is not known, so it is text").to_string()),
        _ => {}
    }
    match column.unit.as_deref() {
        None => {}
        // The API gives the number behind it.
        Some("percent") => parts.push(tr!("A part of one, so 15% is 0.15").to_string()),
        Some(unit) => parts.push(tr!("Without {unit}", unit = cell(unit))),
    }
    if let Some(whole) = whole {
        let whole = cell(&whole.name);
        parts.push(tr!("Only the day, and the hour or the end in {whole}"));
    }
    if column.is_unread {
        parts.push(tr!("Some values could not be read for sure, so it is text").to_string());
    }
    parts.join(". ")
}

pub(crate) fn cell(text: &str) -> String {
    let mut line = Line::default();
    line.text(Style::default(), text);
    line.markdown(Place::Cell)
}
