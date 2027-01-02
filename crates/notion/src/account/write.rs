use std::{borrow::Cow, fs, io, path::Path, time::SystemTime};

use import::{
    Findings, Fitted, Import, ImportError, Incoming, LeftOutReason, Links, Target, Written,
    set_times,
};
use jiff::Timestamp;
use language::tr;
use notion_client::Id;
use vault::VaultPath;

use super::{Account, File, Page, page::Writer, unreadable};
use crate::{
    Finding,
    import::{add_findings, new_databases},
    report::{about_databases, report_of},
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
    if import.stopped.is_none() {
        for page in account.pages.iter().filter(|page| plan.is_here(&page.path)) {
            relink(account, links, page, fitted_to, target);
        }
    }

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
        let about = about_databases(
            tr!(
                "What the databases of Notion became here. Buttons, permissions, templates, \
                 comments and automations stay in Notion."
            )
            .as_str(),
        );
        let more = |table, fitted: &[Fitted]| account.more(table, fitted);
        details = report_of(&account.databases, &plan.links, fitted, &about, true, more);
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
    let rendered = match render(account, links, page, fitted) {
        Ok(rendered) => rendered,
        Err(reason) => return Ok(Err(reason)),
    };
    write_text(target, &rendered.text)?;
    set_times(target, None, rendered.edited);
    let needs = links.links.attachments(&page.path, &rendered.text);
    Ok(Ok((rendered.findings, needs)))
}

/// A page as the text of its note.
struct Rendered {
    text: String,
    /// When someone last changed it in Notion, which is also the time of the note.
    edited: Option<SystemTime>,
    findings: Findings<Finding>,
}

fn render<'f>(
    account: &Account,
    links: Links<'_>,
    page: &Page,
    fitted: impl Fn(usize) -> &'f [Fitted],
) -> Result<Rendered, LeftOutReason> {
    let record = match account.download.page(&page.id) {
        Ok(Some(record)) => record,
        Ok(None) => return Err(unreadable(tr!("its download is gone"))),
        Err(error) => return Err(unreadable(&error.to_string())),
    };
    let mut writer = Writer::new(account, links, page.path.as_str());
    let blocks = record.content.as_ref();
    let blocks = blocks.map_or(&[][..], |content| &content.blocks);
    let row = page.table.map(|table| (table, fitted(table)));
    let text = writer.page(&record.page, &page.title, blocks, row);
    let text = text.map_err(|error| unreadable(&error.to_string()))?;
    let edited = record.page["last_edited_time"].as_str();
    let edited = edited.and_then(|time| time.parse::<Timestamp>().ok());
    Ok(Rendered {
        text,
        edited: edited.map(SystemTime::from),
        findings: writer.findings,
    })
}

/// Lets a note that came before lead to those that came after it. Its links went to Notion until now. A
/// note that still has the time of its page is as the import wrote it, and any other stays as it is.
fn relink<'f>(
    account: &Account,
    links: Links<'_>,
    page: &Page,
    fitted: impl Fn(usize) -> &'f [Fitted],
    target: &Target,
) {
    let Some(place) = links.links.place(&page.path) else {
        return;
    };
    let location = target.vault.location_of(place);
    let changed = fs::metadata(&location).and_then(|metadata| metadata.modified());
    let (Ok(changed), Ok(rendered)) = (changed, render(account, links, page, fitted)) else {
        return;
    };
    if rendered.edited != Some(changed) {
        return;
    }
    let replaced = target.vault.read(place).and_then(|note| {
        if *note.text == *rendered.text {
            return Ok(());
        }
        target
            .vault
            .replace(place, note.revision, rendered.text.as_bytes())?;
        set_times(&location, None, rendered.edited);
        Ok(())
    });
    if let Err(error) = replaced {
        log::warn!("could not correct the links of {place}: {error}");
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
