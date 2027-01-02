//! Finds the databases in an archive. Notion writes the rows of one as pages in a folder of their own,
//! and its table in the page of the database or in the one that shows it.

use std::collections::{BTreeMap, HashMap, HashSet};

use vault::VaultPath;

use crate::{
    column::{Column, Seen, shown_text, words},
    names::split_id,
    source::name_of,
};
use html_markdown::dom::Node;

/// The table of a database, as a page shows it.
pub(crate) struct Collection {
    pub title: Option<String>,
    pub headers: Vec<String>,
    /// The page of each row.
    pub links: Vec<Option<String>>,
}

pub(crate) fn is_collection(node: Node<'_>) -> bool {
    node.name() == "table" && node.has_class("collection-content")
}

pub(crate) fn is_collection_title(node: Node<'_>) -> bool {
    node.has_class("collection-title")
}

impl Collection {
    pub(crate) fn read(table: Node<'_>, title: Option<String>) -> Self {
        let mut headers = Vec::new();
        let mut links = Vec::new();
        for row in table.walk().filter(|node| node.name() == "tr") {
            let mut cells = row.elements().filter(|cell| cell.name() == "td").peekable();
            if cells.peek().is_none() {
                let names = row.elements().map(|cell| words(&shown_text(cell)));
                headers.extend(names);
                continue;
            }
            let cells: Vec<_> = cells.collect();
            let title = cells.iter().find(|cell| cell.has_class("cell-title"));
            let title = title.or_else(|| cells.first());
            let link = title.and_then(|cell| cell.find(|node| node.attribute("href").is_some()));
            let link = link.and_then(|link| link.attribute("href"));
            links.push(link.map(str::to_owned));
        }
        Self {
            title,
            headers,
            links,
        }
    }

    pub(crate) fn all(root: Node<'_>) -> Vec<Self> {
        let mut title = None;
        let mut all = Vec::new();
        for node in root.walk() {
            if is_collection_title(node) {
                title = Some(words(&shown_text(node))).filter(|title| !title.is_empty());
            } else if is_collection(node) {
                all.push(Self::read(node, title.take()));
            }
        }
        all
    }
}

/// Pages with the same properties, by their indexes in the archive.
pub(crate) struct Group {
    /// The folder in the archive that has them.
    pub folder: String,
    pub rows: Vec<usize>,
    /// Absent when nothing says that the pages are a database.
    pub database: Option<Place>,
}

pub(crate) struct Place {
    pub name: String,
    /// The page of the database itself. One inside of another page has none.
    pub page: Option<usize>,
    pub headers: Vec<String>,
    /// The rows that its table shows, in that order.
    pub order: Vec<usize>,
}

/// What grouping needs to know about a page.
pub(crate) struct PageFacts<'a> {
    pub index: usize,
    pub folder: &'a str,
    pub seen: &'a [Seen],
    pub collections: &'a [Collection],
}

/// A table, the page that has it, and the pages of its rows.
type Shown<'a> = (usize, &'a Collection, Vec<usize>);

/// `page_of` gives the page of a folder, and `follow` where a link of a page leads.
pub(crate) fn groups<'a>(
    pages: &[PageFacts<'a>],
    page_of: impl Fn(&str) -> Option<usize>,
    follow: impl Fn(usize, &str) -> Option<usize>,
) -> Vec<Group> {
    let folders: HashMap<usize, &str> =
        pages.iter().map(|page| (page.index, page.folder)).collect();
    let mut rows: BTreeMap<&'a str, Vec<usize>> = BTreeMap::new();
    for page in pages {
        rows.entry(page.folder).or_default().push(page.index);
    }
    let mut tables: HashMap<&str, Vec<Shown<'_>>> = HashMap::new();
    for page in pages {
        for collection in page.collections {
            let links = collection.links.iter().flatten();
            let order: Vec<_> = links.filter_map(|link| follow(page.index, link)).collect();
            let folder = order.first().and_then(|row| folders.get(row));
            let is_one = |folder: &&&str| order.iter().all(|row| folders.get(row) == Some(*folder));
            if let Some(folder) = folder.filter(is_one) {
                let table = (page.index, collection, order);
                tables.entry(*folder).or_default().push(table);
            }
        }
    }
    let with_properties: HashSet<&str> = pages
        .iter()
        .filter(|page| !page.seen.is_empty())
        .map(|page| page.folder)
        .collect();
    let mut groups = Vec::new();
    for (folder, rows) in rows {
        let tables = tables.remove(folder).unwrap_or_default();
        if tables.is_empty() && !with_properties.contains(folder) {
            continue;
        }
        let page = page_of(folder);
        let is_own = |from: &usize| Some(*from) == page;
        // Another page can show a part of the rows too.
        let table = tables
            .iter()
            .max_by_key(|(from, _, order)| (is_own(from), order.len()));
        let has_own = table.is_some_and(|(from, ..)| is_own(from));
        let is_database = !folder.is_empty() && (page.is_none() || has_own);
        let database = is_database.then(|| {
            let title = table.and_then(|(_, collection, _)| collection.title.clone());
            let name = crate::source::name_of(folder);
            Place {
                name: title.unwrap_or_else(|| crate::names::split_id(name).0.to_owned()),
                page,
                headers: table.map_or(Vec::new(), |(_, table, _)| table.headers.clone()),
                order: table.map_or(Vec::new(), |(.., order)| order.clone()),
            }
        });
        groups.push(Group {
            folder: folder.to_owned(),
            rows,
            database,
        });
    }
    groups
}

/// A database as it comes into the vault.
pub(crate) struct Database {
    pub name: String,
    /// Absent for pages that only have properties.
    pub note: Option<VaultPath>,
    /// What stays the same when Notion exports it again: its id, if that is known.
    pub key: String,
    /// Whether the note has the text of a page too.
    pub has_page: bool,
    pub row_count: usize,
    pub columns: Vec<Column>,
    /// The columns of its table, and its rows by the names of their notes.
    pub shown: Vec<usize>,
    pub order: Vec<String>,
}

impl Database {
    /// `rows` is what each page of `group` says, and `target` the database that a link of it leads to.
    pub(crate) fn plan(
        group: &Group,
        rows: &[(usize, &[Seen])],
        target: impl Fn(usize, &str) -> Option<usize>,
        note: Option<VaultPath>,
        name_of: impl Fn(usize) -> Option<String>,
    ) -> Self {
        let mut names = Vec::new();
        let mut seen: HashMap<&str, Vec<(usize, &Seen)>> = HashMap::new();
        for (row, properties) in rows {
            for property in *properties {
                let known = seen.entry(&property.name).or_insert_with(|| {
                    names.push(&*property.name);
                    Vec::new()
                });
                known.push((*row, property));
            }
        }
        let database = group.database.as_ref();
        let headers = database.map_or(&[][..], |database| &database.headers);
        let place = |name: &&str| {
            let place = headers.iter().position(|header| header == name);
            place.unwrap_or(headers.len())
        };
        names.sort_by_key(place);
        let columns = names.iter().filter_map(|name| {
            let seen = &seen[name];
            let mut targets: Vec<_> = seen
                .iter()
                .filter_map(|(row, seen)| target(*row, seen.link()?))
                .collect();
            targets.sort_unstable();
            targets.dedup();
            let seen: Vec<_> = seen.iter().map(|(_, seen)| *seen).collect();
            Column::plan(&seen, targets)
        });
        let columns: Vec<_> = columns.collect();
        let shown = (0..columns.len()).filter(|index| headers.contains(&columns[*index].name));
        let order = database.map_or(&[][..], |database| &database.order);
        Self {
            name: database.map_or(String::new(), |database| database.name.clone()),
            note,
            key: key_of(&group.folder),
            has_page: database.is_some_and(|database| database.page.is_some()),
            row_count: rows.len(),
            shown: shown.collect(),
            order: order.iter().filter_map(|row| name_of(*row)).collect(),
            columns,
        }
    }
}

/// The id at the end of a path of the archive, or the whole path.
fn key_of(folder: &str) -> String {
    match split_id(name_of(folder)) {
        (_, Some(id)) => id.to_ascii_lowercase(),
        _ => folder.to_owned(),
    }
}
