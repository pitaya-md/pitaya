use std::{borrow::Cow, fs, io, path::Path};

use import::{
    Findings, Fitted, Import, ImportError, Incoming, LeftOutReason, Plan, Table, Target, Written,
    is_exceeded,
};
use language::tr;
use notes_index::IncomingLinks;
use vault::VaultPath;

use crate::{
    Finding, Source, convert,
    database::Database,
    markdown_page,
    report::{database_note, report},
    source::{LARGEST_PAGE, SourceFile},
};

/// What comes into the vault.
enum Item<'a> {
    Copied(&'a SourceFile),
    /// The note of a database that has no page.
    Database(&'a VaultPath, &'a Database, &'a [Fitted]),
}

impl Incoming for Item<'_> {
    fn path(&self) -> &VaultPath {
        match self {
            Self::Copied(file) => file.path(),
            Self::Database(path, ..) => path,
        }
    }

    fn key(&self) -> Cow<'_, str> {
        match self {
            Self::Copied(file) => file.key(),
            Self::Database(_, database, _) => Cow::Borrowed(&database.key),
        }
    }
}

impl Source {
    /// The properties that the vault needs, for [`import::fit`]. [`import`] takes the answer.
    pub fn tables(&self) -> Vec<Table> {
        tables(&self.databases)
    }
}

pub(crate) fn tables(databases: &[Database]) -> Vec<Table> {
    let tables = databases.iter().map(|database| Table {
        name: database.name.clone(),
        columns: database
            .columns
            .iter()
            .flat_map(|column| column.wanted())
            .collect(),
    });
    tables.collect()
}

/// Writes every page of `source` as a note into the vault, with the files that belong to them. What is
/// there when it stops before the end stays.
///
/// `fitted` are the properties of the vault for [`Source::tables`].
pub fn import(
    source: &Source,
    fitted: &[Vec<Fitted>],
    target: &Target,
) -> Result<Import, ImportError> {
    let databases = source.databases.iter().zip(fitted);
    let unpaged = databases.filter(|(database, _)| !database.has_page);
    let unpaged = unpaged.filter_map(|(database, fitted)| {
        Some(Item::Database(database.note.as_ref()?, database, fitted))
    });
    let items: Vec<_> = unpaged
        .chain(source.files.iter().map(Item::Copied))
        .collect();
    let plan = target.plan(&items)?;
    let links = &plan.links;
    let write = |item: &Item<'_>, location: &Path| match item {
        Item::Copied(file) if file.title.is_some() => {
            write_note(source, links, file, fitted, location)
        }
        Item::Copied(file) => {
            let archive = &source.archives[file.archive];
            let copied = archive.copy(&file.entry, location, &source.allowance)?;
            Ok(copied.map(|()| (Findings::default(), Vec::new())))
        }
        Item::Database(path, database, fitted) => {
            let text = database_note(database, fitted).map_err(|error| {
                ImportError::write(Path::new(path.as_str()), io::Error::other(error))
            })?;
            fs::write(location, text).map_err(|error| ImportError::write(location, error))?;
            Ok(Ok((Findings::default(), Vec::new())))
        }
    };
    let (mut import, written) = target.bring(&plan, &items, &source.folders, write)?;

    import.databases = new_databases(&source.databases, &plan, target);
    let mut findings = Findings::default();
    add_findings(&source.databases, &mut findings);
    for name in &source.lacking {
        findings.add(Finding::RowsWithoutPage, name.clone());
    }
    written.into_iter().for_each(|own| findings.merge(own));
    import.findings = findings.map(Finding::text);
    import.left_out.extend(source.left_out.iter().cloned());
    let details = match source.databases.is_empty() {
        true => String::new(),
        false => report(source, links, fitted),
    };
    import.report("Notion", &details, target);
    Ok(import)
}

/// How many databases are in the vault now and were not before.
pub(crate) fn new_databases(databases: &[Database], plan: &Plan, target: &Target) -> usize {
    let snapshot = target.vault.snapshot();
    let notes = databases
        .iter()
        .filter_map(|database| database.note.as_ref());
    let is_new = |note: &&VaultPath| {
        let place = plan.links.place(note);
        !plan.is_here(note) && place.is_some_and(|place| snapshot.contains(place))
    };
    notes.filter(is_new).count()
}

/// What is different about the properties themselves.
pub(crate) fn add_findings(databases: &[Database], findings: &mut Findings<Finding>) {
    for database in databases {
        for column in &database.columns {
            let example = match &*database.name {
                "" => column.name.clone(),
                name => format!("{name}: {}", column.name),
            };
            for finding in column.findings() {
                findings.add(finding, example.clone());
            }
        }
    }
}

fn write_note(
    source: &Source,
    links: &IncomingLinks,
    file: &SourceFile,
    fitted: &[Vec<Fitted>],
    target: &Path,
) -> Written<Findings<Finding>> {
    let unreadable = |reason: String| Ok(Err(LeftOutReason::Unreadable(reason)));
    let archive = &source.archives[file.archive];
    let bytes = match archive.read(&file.entry, LARGEST_PAGE + 1, &source.allowance) {
        Ok(bytes) if bytes.len() as u64 > LARGEST_PAGE => {
            return unreadable(tr!("the page is too large").to_string());
        }
        Ok(bytes) => bytes,
        Err(error) if is_exceeded(&error) => return Err(ImportError::TooLarge),
        Err(error) => return unreadable(error.to_string()),
    };
    let note = match file.head {
        Some(_) => markdown_page::note(source, links, file, &bytes, fitted),
        None => convert::note(source, links, file, &bytes, fitted),
    };
    let (text, findings) = match note {
        Ok(note) => note,
        Err(error) => return unreadable(error.to_string()),
    };
    fs::write(target, &text).map_err(|error| ImportError::write(target, error))?;
    let needs = links.attachments(&file.path, &text);
    Ok(Ok((findings, needs)))
}
