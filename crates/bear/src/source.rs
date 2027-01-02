use language::tr;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    fs::File,
    io,
    path::{Path, PathBuf},
};

use import::{
    Allowance, Archive, ArchiveError, Entry, Findings, Incoming, LeftOut, LeftOutReason, Names,
    file_name, is_exceeded, portable,
};
use jiff::Timestamp;
use percent_encoding::percent_decode_str;
use serde_json::Value;
use vault::VaultPath;

use crate::Finding;

const BUNDLE: &str = ".textbundle";
const ATTACHMENTS: &str = "Attachments";
const ARCHIVE: &str = "Archive";
/// Enough for the first line of a note, which is its title.
const HEAD: u64 = 4 << 10;
const LARGEST_INFO: u64 = 1 << 20;

/// A backup of Bear, read but not yet imported.
pub struct Source {
    name: String,
    pub(crate) archive: Archive,
    pub(crate) allowance: Allowance,
    pub(crate) items: Vec<Item>,
    notes: usize,
    /// The notes by their titles in lower case.
    titles: HashMap<String, VaultPath>,
    ids: HashMap<String, VaultPath>,
    pub(crate) findings: Findings<Finding>,
    pub(crate) left_out: Vec<LeftOut>,
}

pub(crate) struct Item {
    pub path: VaultPath,
    pub key: String,
    pub entry: Entry,
    /// Absent for a file of a note.
    pub note: Option<Note>,
}

pub(crate) struct Note {
    pub title: String,
    pub created: Option<Timestamp>,
    pub changed: Option<Timestamp>,
    /// The files of the note by their names.
    pub files: HashMap<String, VaultPath>,
}

impl Incoming for Item {
    fn path(&self) -> &VaultPath {
        &self.path
    }

    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.key)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("{}", tr!("could not read {location}: {source}", location = .location.display()))]
    Unreadable {
        location: PathBuf,
        source: io::Error,
    },
    #[error("{}", tr!("the backup is damaged: {error}", error = .0))]
    Damaged(ArchiveError),
    #[error("{}", tr!("the backup holds far more than its size allows, so it is damaged or not \
                       safe to open"))]
    TooLarge,
    #[error("{}", tr!("this file is not a backup of Bear, or has no notes"))]
    NoNotes,
}

/// The folder of a note in the archive.
#[derive(Default)]
struct Bundle {
    info: Option<Entry>,
    text: Option<Entry>,
    files: Vec<(String, Entry)>,
}

/// What Bear says about a note.
#[derive(Default)]
struct Info {
    id: Option<String>,
    created: Option<Timestamp>,
    changed: Option<Timestamp>,
    is_trashed: bool,
    is_archived: bool,
    is_pinned: bool,
}

impl Info {
    fn parse(bytes: &[u8]) -> Self {
        let info: Value = serde_json::from_slice(bytes).unwrap_or_default();
        let own = &info["net.shinyfrog.bear"];
        let text = |name: &str| own[name].as_str();
        let time = |name: &str| text(name).and_then(|time| time.parse().ok());
        let is = |name: &str| own[name] == Value::Bool(true) || own[name].as_i64() == Some(1);
        Self {
            id: text("uniqueIdentifier").map(str::to_owned),
            created: time("creationDate"),
            changed: time("modificationDate"),
            is_trashed: is("trashed"),
            is_archived: is("archived"),
            is_pinned: is("pinned"),
        }
    }
}

impl Source {
    pub fn read(location: &Path) -> Result<Self, SourceError> {
        let unreadable = |source| SourceError::Unreadable {
            location: location.to_owned(),
            source,
        };
        let file = File::open(location).map_err(unreadable)?;
        let allowance = Allowance::for_archive(file.metadata().map_err(unreadable)?.len());
        let archive = Archive::open(file).map_err(SourceError::Damaged)?;
        let (entries, left_out) = archive.entries().map_err(SourceError::Damaged)?;
        let stem = location.file_stem().unwrap_or_default();
        let mut source = Self {
            name: stem.to_string_lossy().into_owned(),
            archive,
            allowance,
            items: Vec::new(),
            notes: 0,
            titles: HashMap::new(),
            ids: HashMap::new(),
            findings: Findings::default(),
            left_out,
        };
        let mut names = Names::default();
        for (folder, bundle) in bundles(entries) {
            match source.add(&folder, bundle, &mut names) {
                Err(error) if is_exceeded(&error) => return Err(SourceError::TooLarge),
                Err(error) => source.left_out.push(LeftOut {
                    path: folder,
                    reason: LeftOutReason::Unreadable(error.to_string()),
                }),
                Ok(()) => {}
            }
        }
        if source.notes == 0 {
            return Err(SourceError::NoNotes);
        }
        Ok(source)
    }

    fn add(&mut self, folder: &str, bundle: Bundle, names: &mut Names) -> io::Result<()> {
        let info = match &bundle.info {
            Some(info) => {
                let bytes = self.archive.read(info, LARGEST_INFO, &self.allowance)?;
                Info::parse(&bytes)
            }
            None => Info::default(),
        };
        let name = folder.rsplit('/').next().unwrap_or(folder);
        let name = name.get(..name.len() - BUNDLE.len()).unwrap_or(name);
        let Some(entry) = bundle.text else {
            return Err(io::Error::other(
                tr!("it has no text, or it is locked").as_str(),
            ));
        };
        if info.is_trashed {
            self.findings.add(Finding::Trashed, name);
            return Ok(());
        }
        let head = self.archive.read(&entry, HEAD, &self.allowance)?;
        let title = title_of(&String::from_utf8_lossy(&head)).unwrap_or_else(|| name.to_owned());
        let parent = if info.is_archived {
            self.findings.add(Finding::Archived, title.clone());
            ARCHIVE
        } else {
            ""
        };
        if info.is_pinned {
            self.findings.add(Finding::Pinned, title.clone());
        }
        let parent = VaultPath::parse(parent).unwrap_or_else(|_| VaultPath::root());
        let Some(path) = names.take(&parent, &portable(&title), &[".md"]) else {
            return Ok(());
        };
        let key = match (&info.id, info.created) {
            (Some(id), _) => id.clone(),
            (None, Some(created)) => format!("{created}/{title}"),
            (None, None) => folder.to_owned(),
        };
        let mut files = HashMap::new();
        for (name, entry) in bundle.files {
            let (stem, ending) = file_name(name.rsplit('/').next().unwrap_or(&name));
            let place = parent.resolve(ATTACHMENTS).ok();
            let Some(path) = place.and_then(|place| names.take(&place, &stem, &[&ending])) else {
                continue;
            };
            files.insert(name.to_lowercase(), path.clone());
            self.items.push(Item {
                path,
                key: format!("{key}/{name}"),
                entry,
                note: None,
            });
        }
        if let Some(id) = info.id {
            self.ids.insert(id.to_lowercase(), path.clone());
        }
        self.titles
            .entry(title.to_lowercase())
            .or_insert_with(|| path.clone());
        self.notes += 1;
        self.items.push(Item {
            path,
            key,
            entry,
            note: Some(Note {
                title,
                created: info.created,
                changed: info.changed,
                files,
            }),
        });
        Ok(())
    }

    /// The name of the file.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn note_count(&self) -> usize {
        self.notes
    }

    pub fn attachment_count(&self) -> usize {
        self.items.len() - self.notes
    }

    pub(crate) fn titled(&self, title: &str) -> Option<&VaultPath> {
        self.titles.get(&title.trim().to_lowercase())
    }

    /// The note that a link such as `bear://x-callback-url/open-note?id=…` opens.
    pub(crate) fn opened_by(&self, address: &str) -> Option<&VaultPath> {
        let (_, query) = address.split_once("/open-note?")?;
        query.split('&').find_map(|part| {
            let (name, value) = part.split_once('=')?;
            let value = value.replace('+', " ");
            let value = percent_decode_str(&value).decode_utf8_lossy();
            match name {
                "id" => self.ids.get(&value.to_lowercase()),
                "title" => self.titled(&value),
                _ => None,
            }
        })
    }
}

/// The files of an archive by the folders of their notes.
fn bundles(entries: Vec<Entry>) -> BTreeMap<String, Bundle> {
    let mut bundles = BTreeMap::<String, Bundle>::new();
    for entry in entries {
        let mut end = 0;
        let folder = entry.path.split('/').find_map(|part| {
            end += part.len();
            let is_bundle = part.to_ascii_lowercase().ends_with(BUNDLE);
            let found = is_bundle.then_some(end);
            end += 1;
            found
        });
        let Some(end) = folder.filter(|end| *end < entry.path.len()) else {
            continue;
        };
        let bundle = bundles.entry(entry.path[..end].to_owned()).or_default();
        let inner = entry.path[end + 1..].to_owned();
        match &*inner.to_lowercase() {
            "info.json" => bundle.info = Some(entry),
            "text.markdown" | "text.md" | "text.txt" => bundle.text = Some(entry),
            _ => {
                if let Some(name) = inner.strip_prefix("assets/") {
                    bundle.files.push((name.to_owned(), entry));
                }
            }
        }
    }
    bundles
}

/// The first line of a note with words, as Bear names it.
fn title_of(text: &str) -> Option<String> {
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    let marks = line.trim_start_matches('#');
    let line = if marks.starts_with(' ') { marks } else { line };
    let title = line.trim().trim_matches(['*', '_', '~', '=', '`']).trim();
    // A line that only shows something is not a title.
    let is_title = !title.is_empty() && !title.starts_with(['[', '!', '#']);
    is_title.then(|| title.to_owned())
}
