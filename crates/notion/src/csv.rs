//! The tables of an export as Markdown, which Notion writes as CSV files.

use std::collections::HashMap;

use import::csv_records as records;

use crate::{column::words, database::Place, names::split_id};

/// The ending of the file that has every column. The one without it has those that the table showed.
const ALL: &str = "_all";

pub(crate) struct Table {
    pub name: String,
    /// Every column after the title, as the file spells it.
    pub columns: Vec<String>,
    shown: Vec<String>,
    /// The cells of each row, with the title first.
    rows: Vec<Vec<String>>,
    /// The rows by their titles. Nothing else says which page is which row.
    places: HashMap<String, Vec<usize>>,
}

/// The folder with the rows of the table at `path`, and whether the file has every column. A file
/// without an id is one that somebody attached.
pub(crate) fn folder(path: &str) -> Option<(&str, bool)> {
    let path = path.strip_suffix(".csv")?;
    let whole = path.strip_suffix(ALL);
    let folder = whole.unwrap_or(path);
    split_id(crate::source::name_of(folder)).1?;
    Some((folder, whole.is_some()))
}

/// Titles as they are compared. A row without one has a page that is called so.
pub(crate) fn title_key(title: &str) -> String {
    match words(title) {
        title if title == "Untitled" => String::new(),
        title => title,
    }
}

impl Table {
    /// `all` is the file with every column, and `shown` the other, when the archive has both.
    pub(crate) fn read(folder: &str, all: &str, shown: Option<&str>) -> Option<Self> {
        let mut rows = records(all).into_iter();
        let columns = rows.next().filter(|columns| !columns[0].is_empty())?;
        let rows: Vec<_> = rows.collect();
        let shown = match shown {
            Some(shown) => records(shown).into_iter().next().unwrap_or_default(),
            None => columns.clone(),
        };
        let mut places: HashMap<_, Vec<_>> = HashMap::new();
        for (index, row) in rows.iter().enumerate() {
            places.entry(title_key(&row[0])).or_default().push(index);
        }
        let named = |columns: Vec<String>| columns.into_iter().filter(|name| !name.is_empty());
        Some(Self {
            name: split_id(crate::source::name_of(folder)).0.to_owned(),
            shown: named(shown).map(|name| words(&name)).collect(),
            columns: columns.into_iter().skip(1).collect(),
            rows,
            places,
        })
    }

    /// The rows that the page with this title could be.
    pub(crate) fn rows_of(&self, title: &str) -> impl Iterator<Item = &[String]> {
        let places = self.places.get(&title_key(title)).into_iter().flatten();
        places.map(|row| &*self.rows[*row])
    }

    /// Whether every row has a page among those with `titles`. A title with a day can be another one
    /// in the page, such as `@Yesterday`, so as many pages as rows are enough too.
    pub(crate) fn is_whole(&self, titles: &[&str]) -> bool {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for title in titles {
            *counts.entry(title_key(title)).or_default() += 1;
        }
        let has_page = |(title, rows): (&String, &Vec<usize>)| {
            counts.get(title).is_some_and(|count| *count >= rows.len())
        };
        titles.len() >= self.rows.len() || self.places.iter().all(has_page)
    }

    /// `rows` are the pages with their titles, and `page` is that of the database.
    pub(crate) fn place(&self, rows: &[(usize, &str)], page: Option<usize>) -> Place {
        let mut pages: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, title) in rows {
            pages.entry(title_key(title)).or_default().push(*index);
        }
        let order = self.rows.iter().filter_map(|row| {
            let title = title_key(&row[0]);
            match (self.places[&title].len(), &**pages.get(&title)?) {
                (1, [page]) => Some(*page),
                _ => None,
            }
        });
        Place {
            name: self.name.clone(),
            page,
            headers: self.shown.clone(),
            order: order.collect(),
        }
    }
}
