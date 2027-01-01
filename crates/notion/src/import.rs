use std::{fs, io, path::Path};

use import::{
    Findings, Fitted, ImportError, Incoming, LeftOut, LeftOutReason, Progress, Table, fill_folder,
};
use notes_index::{IncomingError, IncomingLinks, Snapshot};
use vault::{Vault, VaultPath};

use crate::{
    Finding, Source,
    archive::is_exceeded,
    convert,
    database::Database,
    markdown_page,
    report::{database_note, report},
    source::{LARGEST_PAGE, SourceFile},
};

/// What an import did.
#[derive(Clone, Debug)]
pub struct Import {
    pub notes: usize,
    pub attachments: usize,
    pub databases: usize,
    /// The note that says what became of the databases, by its path in the vault.
    pub report: Option<VaultPath>,
    pub findings: Findings<Finding>,
    pub left_out: Vec<LeftOut>,
}

/// What goes into the new folder.
enum Item<'a> {
    Copied(&'a SourceFile),
    /// A note that is not in the archive.
    Made(&'a VaultPath, String),
}

impl Incoming for Item<'_> {
    fn path(&self) -> &VaultPath {
        match self {
            Self::Copied(file) => file.path(),
            Self::Made(path, _) => path,
        }
    }
}

enum Written {
    Note(Findings<Finding>),
    Attachment,
    Made,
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

/// Writes every page of `source` as a note into the new folder `folder` of `vault`, with the files
/// that belong to them. The folder appears when everything is in it, and not at all when this fails or
/// is cancelled.
///
/// `files` is what the index knows of `vault`, to keep links from leading to notes that were there
/// before. `fitted` are the properties of the vault for [`Source::tables`].
pub fn import(
    source: &Source,
    vault: &Vault,
    files: &Snapshot,
    folder: &VaultPath,
    fitted: &[Vec<Fitted>],
    progress: &Progress,
) -> Result<Import, ImportError> {
    let databases = source.databases.iter().zip(fitted);
    let unpaged = databases.filter(|(database, _)| !database.has_page);
    let unpaged =
        unpaged.filter_map(|(database, fitted)| Some((database.note.as_ref()?, database, fitted)));
    let unpaged: Vec<_> = unpaged.collect();
    let paths = source.files.iter().map(|file| &file.path);
    let made = unpaged.iter().map(|(note, ..)| *note).chain(&source.report);
    let links = IncomingLinks::new(files, folder, paths.chain(made))?;

    let mut items: Vec<_> = source.files.iter().map(Item::Copied).collect();
    for (note, database, fitted) in unpaged {
        let text = database_note(database, fitted);
        let text = text.map_err(|error| {
            ImportError::write(Path::new(note.as_str()), io::Error::other(error))
        })?;
        items.push(Item::Made(note, text));
    }
    if let Some(note) = &source.report {
        items.push(Item::Made(note, report(source, &links, fitted)));
    }
    let write = |item: &Item<'_>, target: &Path| match item {
        Item::Copied(file) if file.title.is_some() => {
            write_note(source, &links, folder, file, fitted, target)
        }
        Item::Copied(file) => {
            let copied = source.archives[file.archive].copy(&file.entry, target, &source.allowance);
            Ok(copied?.map(|()| Written::Attachment))
        }
        Item::Made(_, text) => {
            fs::write(target, text).map_err(|error| ImportError::write(target, error))?;
            Ok(Ok(Written::Made))
        }
    };
    let filled = fill_folder(vault, folder, &source.folders, &items, progress, write)?;

    let report = source.report.as_ref();
    let report = report
        .map(|report| folder.resolve(report.as_str()))
        .transpose();
    let mut import = Import {
        notes: 0,
        attachments: 0,
        databases: source
            .databases
            .iter()
            .filter(|database| database.note.is_some())
            .count(),
        report: report.map_err(IncomingError::from)?,
        findings: Findings::default(),
        left_out: source.left_out.clone(),
    };
    add_findings(&source.databases, &mut import.findings);
    for name in &source.lacking {
        import.findings.add(Finding::RowsWithoutPage, name.clone());
    }
    import.left_out.extend(filled.left_out);
    for written in filled.written {
        match written {
            Written::Note(findings) => {
                import.notes += 1;
                import.findings.merge(findings);
            }
            Written::Attachment => import.attachments += 1,
            Written::Made => {}
        }
    }
    Ok(import)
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
    folder: &VaultPath,
    file: &SourceFile,
    fitted: &[Vec<Fitted>],
    target: &Path,
) -> Result<Result<Written, LeftOutReason>, ImportError> {
    let unreadable = |reason: String| Ok(Err(LeftOutReason::Unreadable(reason)));
    let archive = &source.archives[file.archive];
    let bytes = match archive.read(&file.entry, LARGEST_PAGE + 1, &source.allowance) {
        Ok(bytes) if bytes.len() as u64 > LARGEST_PAGE => {
            return unreadable("the page is too large".to_owned());
        }
        Ok(bytes) => bytes,
        Err(error) if is_exceeded(&error) => return Err(ImportError::TooLarge),
        Err(error) => return unreadable(error.to_string()),
    };
    let note = match file.head {
        Some(_) => markdown_page::note(source, links, folder, file, &bytes, fitted),
        None => convert::note(source, links, folder, file, &bytes, fitted),
    };
    let (text, findings) = match note {
        Ok(note) => note,
        Err(error) => return unreadable(error.to_string()),
    };
    fs::write(target, text).map_err(|error| ImportError::write(target, error))?;
    Ok(Ok(Written::Note(findings)))
}
