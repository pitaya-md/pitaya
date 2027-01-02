use std::{
    borrow::Cow,
    fs::{self, FileTimes},
    io,
    path::Path,
    time::SystemTime,
};

use import::{Findings, Fitted, Import, ImportError, Incoming, Target, Written};
use jiff::Timestamp;
use notion_client::Id;
use vault::VaultPath;

use super::{Account, File, Page, page::Writer, unreadable};
use crate::{
    Finding,
    import::{add_findings, new_databases},
    links::Links,
    report::report_of,
};

/// What comes into the vault.
enum Item<'a> {
    Page(&'a Page),
    File(&'a File),
    Database(usize, &'a VaultPath, &'a str),
}

impl Incoming for Item<'_> {
    fn path(&self) -> &VaultPath {
        match self {
            Self::Page(page) => &page.path,
            Self::File(file) => &file.path,
            Self::Database(_, path, _) => path,
        }
    }

    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(match self {
            Self::Page(page) => page.id.as_str(),
            Self::File(file) => &file.key,
            Self::Database(.., key) => key,
        })
    }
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

/// Writes every page of `account` as a note into the vault, as [`import`](crate::import) does with an
/// archive. Nothing is asked of Notion.
pub fn import_account(
    account: &Account,
    fitted: &[Vec<Fitted>],
    target: &Target,
) -> Result<Import, ImportError> {
    let databases = account.databases.iter().enumerate();
    let databases = databases.filter_map(|(index, database)| {
        Some(Item::Database(
            index,
            database.note.as_ref()?,
            &database.key,
        ))
    });
    let mut items: Vec<_> = databases.collect();
    items.extend(account.pages.iter().map(Item::Page));
    items.extend(account.files.iter().map(Item::File));
    let plan = target.plan(&items)?;
    let links = Links { links: &plan.links };
    let fitted_to = |table: usize| fitted.get(table).map_or(&[][..], Vec::as_slice);
    let write = |item: &Item<'_>, location: &Path| match item {
        Item::Page(page) => write_page(account, links, page, fitted_to, location),
        Item::File(file) => copy(account, file, location),
        Item::Database(table, path, _) => {
            let mut writer = Writer::new(account, links, path.as_str());
            let text = match writer.database(*table, fitted_to(*table)) {
                Ok(text) => text,
                Err(error) => return Ok(Err(unreadable(&error.to_string()))),
            };
            write_text(location, &text)?;
            let needs = plan.links.attachments(path, &text);
            Ok(Ok((writer.findings, needs)))
        }
    };
    let (mut import, written) = target.bring(&plan, &items, &account.folders, write)?;

    import.stopped = import
        .stopped
        .or_else(|| account.stopped.as_ref().map(reason));
    import.databases = new_databases(&account.databases, &plan, target);
    let mut findings = account.findings.clone();
    add_findings(&account.databases, &mut findings);
    for (table, database) in account.databases.iter().enumerate() {
        let (_, changes) = account.settings(table, fitted_to(table));
        for view in changes.iter().filter(|view| !view.lost.is_empty()) {
            let example = format!("{}: {}", database.name, view.name);
            findings.add(Finding::View, example);
        }
    }
    written.into_iter().for_each(|own| findings.merge(own));
    import.findings = findings.map(Finding::text);
    import.left_out.extend(account.left_out.iter().cloned());
    let mut details = String::new();
    if !account.databases.is_empty() {
        let about = "## Databases\n\nWhat the databases of Notion became here. Buttons, permissions, \
                     templates, comments and automations stay in Notion.\n";
        let more = |table, fitted: &[Fitted]| account.more(table, fitted);
        details = report_of(&account.databases, &plan.links, fitted, about, true, more);
    }
    import.report("Notion", &details, target);
    Ok(import)
}

fn reason(stopped: &notion_client::Error) -> ImportError {
    match stopped {
        notion_client::Error::Stopped => ImportError::Cancelled,
        error => ImportError::Unfinished(error.to_string()),
    }
}

type Done = Written<Findings<Finding>>;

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
    let needs = links.links.attachments(&page.path, &text);
    Ok(Ok((writer.findings, needs)))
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
    Ok(Ok((Findings::default(), Vec::new())))
}
