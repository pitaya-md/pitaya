use std::{
    fs::{self, FileTimes},
    io,
    path::Path,
    time::SystemTime,
};

use import::{Findings, Fitted, ImportError, Incoming, LeftOutReason, Progress, fill_folder};
use jiff::Timestamp;
use notes_index::{IncomingError, IncomingLinks, Snapshot};
use notion_client::Id;
use vault::{Vault, VaultPath};

use super::{Account, File, Page, page::Writer, unreadable};
use crate::{Finding, Import, import::add_findings, links::Links, report::report_of};

/// What goes into the new folder.
enum Item<'a> {
    Page(&'a Page),
    File(&'a File),
    Database(usize, &'a VaultPath),
    Report(&'a VaultPath, String),
}

impl Incoming for Item<'_> {
    fn path(&self) -> &VaultPath {
        match self {
            Self::Page(page) => &page.path,
            Self::File(file) => &file.path,
            Self::Database(_, path) | Self::Report(path, _) => path,
        }
    }
}

enum Written {
    Note(Findings<Finding>),
    Attachment,
    Made(Findings<Finding>),
}

impl Account {
    /// The note of a page or of a database.
    pub(super) fn note_of(&self, id: &Id) -> Option<&VaultPath> {
        if let Some(page) = self.page_at.get(id) {
            return Some(&self.pages[*page].path);
        }
        let tables = self.shown.get(id)?.iter();
        tables
            .filter_map(|table| self.databases[*table].note.as_ref())
            .next()
    }

    /// The file that is at `place` of a page, a block or a database.
    pub(super) fn file_of(&self, of: Option<Id>, place: String) -> Option<&VaultPath> {
        let file = self.file_at.get(&(of?, place))?;
        Some(&self.files[*file].path)
    }
}

/// Writes every page of `account` as a note into the new folder `folder` of `vault`, as
/// [`import`](crate::import) does with an archive. Nothing is asked of Notion.
pub fn import_account(
    account: &Account,
    vault: &Vault,
    files: &Snapshot,
    folder: &VaultPath,
    fitted: &[Vec<Fitted>],
    progress: &Progress,
) -> Result<Import, ImportError> {
    let mut items: Vec<_> = account.pages.iter().map(Item::Page).collect();
    items.extend(account.files.iter().map(Item::File));
    let databases = account.databases.iter().enumerate();
    let databases = databases
        .filter_map(|(index, database)| Some(Item::Database(index, database.note.as_ref()?)));
    items.extend(databases);
    let paths = items.iter().map(Incoming::path).chain(&account.report);
    let incoming = IncomingLinks::new(files, folder, paths)?;
    let links = Links {
        links: &incoming,
        folder,
    };
    if let Some(note) = &account.report {
        let about = "What the databases of Notion became here. Buttons, permissions, templates, \
                     comments and automations stay in Notion.\n";
        let more = |table, fitted: &[Fitted]| account.more(table, fitted);
        let text = report_of(&account.databases, &incoming, fitted, about, true, more);
        items.push(Item::Report(note, text));
    }
    let fitted_to = |table: usize| fitted.get(table).map_or(&[][..], Vec::as_slice);
    let write = |item: &Item<'_>, target: &Path| match item {
        Item::Page(page) => write_page(account, links, page, fitted_to, target),
        Item::File(file) => copy(account, file, target),
        Item::Database(table, path) => {
            let mut writer = Writer::new(account, links, path.as_str());
            let text = match writer.database(*table, fitted_to(*table)) {
                Ok(text) => text,
                Err(error) => return Ok(Err(unreadable(&error.to_string()))),
            };
            write_text(target, &text)?;
            Ok(Ok(Written::Made(writer.findings)))
        }
        Item::Report(_, text) => {
            write_text(target, text)?;
            Ok(Ok(Written::Made(Findings::default())))
        }
    };
    let filled = fill_folder(vault, folder, &account.folders, &items, progress, write)?;

    let report = account.report.as_ref();
    let report = report
        .map(|report| folder.resolve(report.as_str()))
        .transpose();
    let databases = account.databases.iter();
    let mut import = Import {
        notes: 0,
        attachments: 0,
        databases: databases.filter(|database| database.note.is_some()).count(),
        report: report.map_err(IncomingError::from)?,
        findings: account.findings.clone(),
        left_out: account.left_out.clone(),
    };
    add_findings(&account.databases, &mut import.findings);
    for (table, database) in account.databases.iter().enumerate() {
        let (_, changes) = account.settings(table, fitted_to(table));
        for view in changes.iter().filter(|view| !view.lost.is_empty()) {
            let example = format!("{}: {}", database.name, view.name);
            import.findings.add(Finding::View, example);
        }
    }
    import.left_out.extend(filled.left_out);
    for written in filled.written {
        match written {
            Written::Note(findings) => {
                import.notes += 1;
                import.findings.merge(findings);
            }
            Written::Attachment => import.attachments += 1,
            Written::Made(findings) => import.findings.merge(findings),
        }
    }
    Ok(import)
}

type Done = Result<Result<Written, LeftOutReason>, ImportError>;

fn write_page<'f>(
    account: &Account,
    links: Links<'_>,
    page: &Page,
    fitted: impl Fn(usize) -> &'f [Fitted],
    target: &Path,
) -> Done {
    let record = match account.download.page(&page.id) {
        Ok(Some(record)) => record,
        Ok(None) => return Ok(Err(unreadable("its download is gone"))),
        Err(error) => return Ok(Err(unreadable(&error.to_string()))),
    };
    let mut writer = Writer::new(account, links, page.path.as_str());
    let blocks = record.content.as_ref();
    let blocks = blocks.map_or(&[][..], |content| &content.blocks);
    let row = page.table.map(|table| (table, fitted(table)));
    let text = match writer.page(&record.page, &page.title, blocks, row) {
        Ok(text) => text,
        Err(error) => return Ok(Err(unreadable(&error.to_string()))),
    };
    write_text(target, &text)?;
    let edited = record.page["last_edited_time"].as_str();
    let edited: Option<Timestamp> = edited.and_then(|time| time.parse().ok());
    if let Some(edited) = edited {
        keep_time(target, edited);
    }
    Ok(Ok(Written::Note(writer.findings)))
}

/// Notes that sort by date keep their order.
fn keep_time(note: &Path, edited: Timestamp) {
    let times = FileTimes::new().set_modified(SystemTime::from(edited));
    let file = fs::File::options().write(true).open(note);
    if let Err(error) = file.and_then(|file| file.set_times(times)) {
        log::warn!("could not set the time of {}: {error}", note.display());
    }
}

fn write_text(target: &Path, text: &str) -> Result<(), ImportError> {
    fs::write(target, text).map_err(|error| ImportError::write(target, error))
}

fn copy(account: &Account, file: &File, target: &Path) -> Done {
    let source = account.download.file(&file.stored);
    let source = source.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound));
    let mut source = match source.and_then(fs::File::open) {
        Ok(source) => source,
        Err(error) => return Ok(Err(unreadable(&error.to_string()))),
    };
    let copied = fs::File::create_new(target).and_then(|mut file| io::copy(&mut source, &mut file));
    copied.map_err(|error| ImportError::write(target, error))?;
    Ok(Ok(Written::Attachment))
}
