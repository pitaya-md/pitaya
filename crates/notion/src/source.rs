use std::{
    collections::HashMap,
    fs::File,
    io,
    path::{Path, PathBuf},
};

use import::{Incoming, LeftOut, LeftOutReason};
use notes_index::in_parallel;
use percent_encoding::percent_decode_str;
use vault::VaultPath;
use zip::result::ZipError;

use crate::{
    archive::{Allowance, Archive, Entry, is_exceeded},
    column::{Seen, cells},
    database::{Collection, Database, Group, PageFacts, groups},
    dom::Dom,
    names::{Names, portable, split_id},
};

/// The head of a page, with its styles, its title and the start of its content.
const HEAD: u64 = 64 * 1024;
/// More than this is not a page that anyone wrote.
pub(crate) const LARGEST_PAGE: u64 = 64 << 20;
/// The note that says what became of the databases.
const REPORT: &str = "Notion import";
const LONGEST_ENDING: usize = 20;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("could not read {}: {source}", .location.display())]
    Unreadable {
        location: PathBuf,
        source: io::Error,
    },
    #[error("this file is not a zip archive, or it is damaged: {0}")]
    Damaged(ZipError),
    #[error(
        "the archive holds far more than its size allows, so it is damaged or not safe to open"
    )]
    TooLarge,
    /// The other format that Notion exports, which does not say what the properties are.
    #[error("this archive has Markdown and CSV files")]
    Markdown,
    #[error("this archive has no pages of Notion")]
    NoPages,
}

/// An archive that Notion exported, read but not yet imported.
pub struct Source {
    name: String,
    pub(crate) archives: Vec<Archive>,
    pub(crate) allowance: Allowance,
    pub(crate) files: Vec<SourceFile>,
    /// Every folder that the import makes.
    pub(crate) folders: Vec<VaultPath>,
    pub(crate) left_out: Vec<LeftOut>,
    pub(crate) databases: Vec<Database>,
    /// Where the note goes that says what became of the databases.
    pub(crate) report: Option<VaultPath>,
    places: Places,
}

pub(crate) struct SourceFile {
    pub archive: usize,
    pub entry: Entry,
    /// Where it goes in the new folder.
    pub path: VaultPath,
    /// Present for a page.
    pub title: Option<String>,
    /// The database, or other pages, that it shares its properties with.
    pub database: Option<usize>,
}

impl Incoming for SourceFile {
    fn path(&self) -> &VaultPath {
        &self.path
    }
}

/// Finds the file that a link leads to, by its index.
#[derive(Default)]
struct Places {
    paths: HashMap<String, usize>,
    pages: HashMap<String, usize>,
}

/// A file before it has a place.
struct Found {
    archive: usize,
    entry: Entry,
    page: Option<Page>,
}

struct Page {
    title: String,
    /// Without dashes, in lower case.
    id: Option<String>,
    seen: Vec<Seen>,
    collections: Vec<Collection>,
}

impl Source {
    pub fn read(location: &Path) -> Result<Self, SourceError> {
        let unreadable = |source| SourceError::Unreadable {
            location: location.to_owned(),
            source,
        };
        let file = File::open(location).map_err(unreadable)?;
        let size = file.metadata().map_err(unreadable)?.len();
        let allowance = Allowance::for_archive(size);
        let damaged = |error| match error {
            ZipError::Io(error) if is_exceeded(&error) => SourceError::TooLarge,
            error => SourceError::Damaged(error),
        };
        let outer = Archive::open(file).map_err(damaged)?;
        let (entries, mut left_out) = outer.entries().map_err(damaged)?;

        // Notion puts the real archives into another one, in parts when there is much. An archive
        // next to pages is an attachment, and so is any archive inside a part.
        let is_page = |entry: &Entry| is_html(&entry.path) || entry.path.ends_with(".md");
        let is_part = |entry: &&Entry| {
            let path = entry.path.to_lowercase();
            path.ends_with(".zip") && !path.contains('/')
        };
        let parts: Vec<_> = match entries.iter().any(is_page) {
            true => Vec::new(),
            false => entries.iter().filter(is_part).collect(),
        };
        let mut archives = Vec::new();
        let mut found = Vec::new();
        if parts.is_empty() {
            archives.push(outer);
            found.extend(without_root(entries).into_iter().map(|entry| (0, entry)));
        } else {
            for part in parts {
                let archive = outer.inner(part, &allowance).map_err(damaged)?;
                let (entries, missing) = archive.entries().map_err(damaged)?;
                left_out.extend(missing);
                let index = archives.len();
                found.extend(
                    without_root(entries)
                        .into_iter()
                        .map(|entry| (index, entry)),
                );
                archives.push(archive);
            }
        }

        let read = |(archive, entry): &(usize, Entry)| -> io::Result<Option<Page>> {
            if !is_html(&entry.path) {
                return Ok(None);
            }
            let head = archives[*archive].read(entry, HEAD, &allowance)?;
            if (head.len() as u64) < HEAD || Page::read(entry, &head).is_none() {
                return Ok(Page::read(entry, &head));
            }
            let whole = archives[*archive].read(entry, LARGEST_PAGE, &allowance)?;
            Ok(Page::read(entry, &whole))
        };
        let pages = in_parallel(&found, read);
        let mut files = Vec::with_capacity(found.len());
        for ((archive, entry), page) in found.into_iter().zip(pages) {
            match page {
                // The list of all pages, which Notion makes for a browser.
                Ok(None) if entry.path == "index.html" => {}
                Ok(page) => files.push(Found {
                    archive,
                    entry,
                    page,
                }),
                Err(error) if is_exceeded(&error) => return Err(SourceError::TooLarge),
                Err(error) => left_out.push(LeftOut {
                    path: entry.path,
                    reason: LeftOutReason::Unreadable(error.to_string()),
                }),
            }
        }
        if !files.iter().any(|file| file.page.is_some()) {
            let is_markdown = |file: &Found| {
                let name = name_of(&file.entry.path);
                let name = name
                    .strip_suffix(".md")
                    .or_else(|| name.strip_suffix(".csv"));
                name.is_some_and(|name| split_id(name.trim_end_matches("_all")).1.is_some())
            };
            return Err(match files.iter().any(is_markdown) {
                true => SourceError::Markdown,
                false => SourceError::NoPages,
            });
        }
        let name = location.file_stem().unwrap_or_default();
        let mut source = Self {
            name: name.to_string_lossy().into_owned(),
            archives,
            allowance,
            files: Vec::new(),
            folders: Vec::new(),
            left_out,
            databases: Vec::new(),
            report: None,
            places: Places::default(),
        };
        source.place(files);
        Ok(source)
    }

    /// The name of the archive.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn note_count(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.title.is_some())
            .count()
    }

    pub fn attachment_count(&self) -> usize {
        self.files.len() - self.note_count()
    }

    /// Gives every file its place in the new folder.
    fn place(&mut self, mut found: Vec<Found>) {
        // The same names come out of the same archive, whatever the order of its files.
        found.sort_by(|left, right| left.entry.path.cmp(&right.entry.path));
        found.dedup_by(|second, first| {
            second.entry.path == first.entry.path && second.entry.is_same(&first.entry)
        });
        let mut places = Places::new(&found);
        let mut folders = Folders::new(&found);
        let facts = found.iter().enumerate().filter_map(|(index, file)| {
            let page = file.page.as_ref()?;
            Some(PageFacts {
                index,
                folder: folder_of(&file.entry.path),
                seen: &page.seen,
                collections: &page.collections,
            })
        });
        let facts: Vec<_> = facts.collect();
        let follow = |from: usize, link: &str| places.find(&found[from].entry.path, link);
        let groups = groups(&facts, |folder| folders.page_of(folder), follow);
        if !groups.is_empty() {
            let root = VaultPath::root();
            self.report = folders.names.take(&root, REPORT, &[".md"]);
        }
        folders.expect(&groups);
        // Notes come first, because their names are also those of the folders below them.
        for index in 0..found.len() {
            if found[index].page.is_some() {
                folders.note(&found, index);
            }
        }
        for (index, file) in found.iter().enumerate() {
            if file.page.is_none() {
                folders.attachment(file, index, &found);
            }
        }
        self.databases = plan(&found, &groups, &places, &folders);
        let Folders {
            mut paths, made, ..
        } = folders;
        self.folders = made.into_values().filter(|path| !path.is_root()).collect();
        self.folders.sort();
        self.folders.dedup();
        let mut group_of = HashMap::new();
        for (index, group) in groups.iter().enumerate() {
            group_of.extend(group.rows.iter().map(|row| (*row, index)));
        }
        let mut kept = HashMap::new();
        for (index, file) in found.into_iter().enumerate() {
            let Some(path) = paths.remove(&index) else {
                self.left_out.push(LeftOut {
                    path: file.entry.path,
                    reason: LeftOutReason::UnsupportedName,
                });
                continue;
            };
            kept.insert(index, self.files.len());
            self.files.push(SourceFile {
                archive: file.archive,
                entry: file.entry,
                path,
                title: file.page.map(|page| page.title),
                database: group_of.get(&index).copied(),
            });
        }
        places.renumber(&kept);
        self.places = places;
    }

    /// The database whose rows are all that `collection` of the page `from` shows. Without one, the
    /// rows are only in that table.
    pub(crate) fn behind(&self, from: &SourceFile, collection: &Collection) -> Option<&Database> {
        let mut links = collection.links.iter();
        let database_of = |link: &Option<String>| self.follow(from, link.as_deref()?)?.database;
        let first = database_of(links.next()?)?;
        let database = &self.databases[first];
        let is_whole = links.all(|link| database_of(link) == Some(first));
        (is_whole && database.note.is_some()).then_some(database)
    }

    /// The file that `link` of the page `from` leads to, and `None` when the archive has no such file.
    pub(crate) fn follow(&self, from: &SourceFile, link: &str) -> Option<&SourceFile> {
        let index = self.places.find(&from.entry.path, link)?;
        self.files.get(index)
    }
}

/// The databases as they come into the vault, in the order of `groups`.
fn plan(found: &[Found], groups: &[Group], places: &Places, folders: &Folders) -> Vec<Database> {
    let of_folder: HashMap<_, _> = groups
        .iter()
        .enumerate()
        .filter(|(_, group)| group.database.is_some())
        .map(|(index, group)| (&*group.folder, index))
        .collect();
    let target = |row: usize, link: &str| {
        let target = places.find(&found[row].entry.path, link)?;
        of_folder.get(folder_of(&found[target].entry.path)).copied()
    };
    let name_of = |row: usize| {
        let name = folders.paths.get(&row)?.name();
        Some(name.strip_suffix(".md")?.to_owned())
    };
    let plan = |group: &Group| {
        let rows = group.rows.iter().filter_map(|row| {
            let page = found[*row].page.as_ref()?;
            Some((*row, &*page.seen))
        });
        let rows: Vec<_> = rows.collect();
        let note = match group.database.as_ref() {
            Some(database) => match database.page {
                Some(page) => folders.paths.get(&page).cloned(),
                None => folders.notes.get(&group.folder).cloned(),
            },
            None => None,
        };
        Database::plan(group, &rows, target, note, name_of)
    };
    groups.iter().map(plan).collect()
}

impl Places {
    fn new(found: &[Found]) -> Self {
        let mut places = Self::default();
        for (index, file) in found.iter().enumerate() {
            let id = file.page.as_ref().and_then(|page| page.id.clone());
            if let Some(id) = id {
                places.pages.entry(id).or_insert(index);
            }
            places.paths.entry(file.entry.path.clone()).or_insert(index);
        }
        places
    }

    fn renumber(&mut self, kept: &HashMap<usize, usize>) {
        for places in [&mut self.paths, &mut self.pages] {
            places.retain(|_, place| match kept.get(place) {
                Some(kept) => {
                    *place = *kept;
                    true
                }
                None => false,
            });
        }
    }

    /// Where `link` leads in the page that is at `from` in the archive.
    fn find(&self, from: &str, link: &str) -> Option<usize> {
        let link = link.split(['#', '?']).next().unwrap_or_default();
        let is_web = link.contains("://");
        let once = decoded(link);
        let index = match is_web {
            true => None,
            false => {
                let path = resolve(from, &once);
                let found = path.and_then(|path| self.paths.get(&path));
                found.or_else(|| {
                    let path = resolve(from, &decoded(&once))?;
                    self.paths.get(&path)
                })
            }
        };
        let is_notion = !is_web || is_notion_address(link);
        let index = index.or_else(|| {
            let name = name_of(&once);
            let name = name.strip_suffix(".html").unwrap_or(name);
            let id = match split_id(name) {
                (_, Some(id)) => id,
                // An address has dashes between its words.
                _ => name
                    .rsplit('-')
                    .next()
                    .filter(|id| split_id(id).1.is_some())?,
            };
            let index = self.pages.get(&id.to_ascii_lowercase());
            index.filter(|_| is_notion)
        });
        index.copied()
    }
}

pub(crate) fn is_notion_address(link: &str) -> bool {
    let host = link.split("://").nth(1).unwrap_or_default();
    let host = host.split('/').next().unwrap_or_default();
    ["notion.so", "notion.site", "notion.com"]
        .iter()
        .any(|known| host == *known || host.ends_with(&format!(".{known}")))
}

fn is_html(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".html")
}

pub(crate) fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn decoded(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

/// The path in the archive that a relative `link` of the page `from` names.
fn resolve(from: &str, link: &str) -> Option<String> {
    let mut parts: Vec<&str> = match folder_of(from) {
        "" => Vec::new(),
        folder => folder.split('/').collect(),
    };
    for part in link.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Takes the folder `Export-…` away that holds everything in some archives.
fn without_root(mut entries: Vec<Entry>) -> Vec<Entry> {
    let root = entries.first().and_then(|entry| {
        let (root, _) = entry.path.split_once('/')?;
        root.starts_with("Export-").then(|| format!("{root}/"))
    });
    if let Some(root) = root
        && entries.iter().all(|entry| entry.path.starts_with(&root))
    {
        for entry in &mut entries {
            entry.path.drain(..root.len());
        }
    }
    entries
}

impl Page {
    /// Nothing when the file is not a page that Notion wrote, but a file that someone attached.
    fn read(entry: &Entry, head: &[u8]) -> Option<Self> {
        let name = name_of(&entry.path);
        let name = &name[..name.len() - ".html".len()];
        let (name, id) = split_id(name);
        let head = Dom::parse(head);
        let article = head.root().find(|node| node.name() == "article");
        let article = article.filter(|article| article.has_class("page"));
        let own_id = article.and_then(|article| article.attribute("id"));
        let own_id = own_id.map(|id| id.replace('-', ""));
        let id = own_id.or_else(|| id.map(str::to_owned));
        if article.is_none() && id.is_none() {
            return None;
        }
        // The name of the file leaves out the end of a long title.
        let title = head.root().find(|node| node.name() == "title");
        let title = title.map(|title| title.text().trim().to_owned());
        let title = title.filter(|title| !title.is_empty());
        let cells = cells(head.root());
        Some(Self {
            title: title.unwrap_or_else(|| name.to_owned()),
            id: id.map(|id| id.to_ascii_lowercase()),
            seen: cells
                .iter()
                .map(|cell| Seen::of(cell, entry.year))
                .collect(),
            collections: Collection::all(head.root()),
        })
    }
}

/// Gives names while it goes through the folders of the archive.
struct Folders {
    names: Names,
    /// The folder of the archive, and the one that is made for it.
    made: HashMap<String, VaultPath>,
    paths: HashMap<usize, VaultPath>,
    /// Pages by their path without the ending, and by that without the id too, because some archives
    /// leave it out of the names of folders.
    pages: HashMap<String, usize>,
    short: HashMap<String, usize>,
    /// The folders of databases by their own pages, and the names of those without one.
    databases: HashMap<usize, String>,
    unpaged: HashMap<String, String>,
    /// The notes of the latter.
    notes: HashMap<String, VaultPath>,
}

impl Folders {
    fn new(found: &[Found]) -> Self {
        let mut folders = Self {
            names: Names::default(),
            made: HashMap::from([(String::new(), VaultPath::root())]),
            paths: HashMap::new(),
            pages: HashMap::new(),
            short: HashMap::new(),
            databases: HashMap::new(),
            unpaged: HashMap::new(),
            notes: HashMap::new(),
        };
        let pages = found.iter().enumerate();
        for (index, file) in pages.filter(|(_, file)| file.page.is_some()) {
            let path = &file.entry.path[..file.entry.path.len() - ".html".len()];
            let (short, _) = split_id(path);
            folders.pages.entry(path.to_owned()).or_insert(index);
            folders.short.entry(short.to_owned()).or_insert(index);
        }
        folders
    }

    /// The page whose folder this is in the archive.
    fn page_of(&self, folder: &str) -> Option<usize> {
        let page = self.pages.get(folder).or_else(|| self.short.get(folder));
        page.copied()
    }

    fn expect(&mut self, groups: &[Group]) {
        for group in groups {
            let folder = group.folder.clone();
            match &group.database {
                None => {}
                Some(database) => match database.page {
                    Some(page) => _ = self.databases.insert(page, folder),
                    None => _ = self.unpaged.insert(folder, database.name.clone()),
                },
            }
        }
    }

    /// Makes the folder of a database, with a place for the note that has the same name.
    fn database(&mut self, parent: &VaultPath, name: &str) -> Option<(VaultPath, VaultPath)> {
        let folder = self.names.take(parent, &portable(name), &["", ".md"])?;
        let note = self.names.take(&folder, folder.name(), &[".md"])?;
        Some((folder, note))
    }

    fn note(&mut self, found: &[Found], index: usize) -> Option<VaultPath> {
        if let Some(path) = self.paths.get(&index) {
            return Some(path.clone());
        }
        let page = found[index].page.as_ref()?;
        let folder = self.folder(found, folder_of(&found[index].entry.path))?;
        if let Some(own) = self.databases.get(&index).cloned() {
            let (folder, note) = self.database(&folder, &page.title)?;
            self.made.insert(own, folder);
            self.paths.insert(index, note.clone());
            return Some(note);
        }
        // The name is also that of the folder for what is below the page.
        let name = portable(&page.title);
        let path = self.names.take(&folder, &name, &[".md", ""])?;
        self.paths.insert(index, path.clone());
        Some(path)
    }

    fn attachment(&mut self, file: &Found, index: usize, found: &[Found]) -> Option<()> {
        let folder = self.folder(found, folder_of(&file.entry.path))?;
        let name = decoded(name_of(&file.entry.path));
        let (stem, ending) = match name.rsplit_once('.') {
            Some((stem, ending)) if ending.len() <= LONGEST_ENDING && !stem.is_empty() => {
                (stem, format!(".{}", portable(ending)))
            }
            _ => (&*name, String::new()),
        };
        let path = self.names.take(&folder, &portable(stem), &[&ending])?;
        self.paths.insert(index, path);
        Some(())
    }

    fn folder(&mut self, found: &[Found], path: &str) -> Option<VaultPath> {
        if let Some(made) = self.made.get(path) {
            return Some(made.clone());
        }
        let folder = match self.page_of(path) {
            Some(page) => {
                let note = self.note(found, page)?;
                match self.databases.contains_key(&page) {
                    true => note.parent()?,
                    false => VaultPath::parse(note.as_str().strip_suffix(".md")?).ok()?,
                }
            }
            None => {
                let parent = self.folder(found, folder_of(path))?;
                if let Some(name) = self.unpaged.get(path).cloned() {
                    let (folder, note) = self.database(&parent, &name)?;
                    self.notes.insert(path.to_owned(), note);
                    self.made.insert(path.to_owned(), folder.clone());
                    return Some(folder);
                }
                let (name, _) = split_id(name_of(path));
                self.names.take(&parent, &portable(name), &[""])?
            }
        };
        self.made.insert(path.to_owned(), folder.clone());
        Some(folder)
    }
}
