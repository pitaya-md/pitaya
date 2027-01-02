use language::tr;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Take},
    path::{Path, PathBuf},
    time::SystemTime,
};

use import::{Incoming, LeftOut, LeftOutReason, Names, file_name, portable};
use vault::VaultPath;

use crate::{
    note::{Hash, Note, Resource},
    xml::{Xml, XmlError},
};

const ATTACHMENTS: &str = "Attachments";

/// The files that a person exported from Evernote.
#[derive(Debug, Default)]
pub struct Source {
    files: Vec<Notebook>,
    pub(crate) items: Vec<Item>,
    /// The one note with each title.
    pub(crate) titles: HashMap<String, Option<VaultPath>>,
    /// Where each attachment goes.
    pub(crate) attachments: HashMap<Hash, VaultPath>,
    pub(crate) folders: Vec<VaultPath>,
    pub(crate) left_out: Vec<LeftOut>,
    notes: usize,
}

/// A file with the notes of a notebook.
#[derive(Debug)]
struct Notebook {
    location: PathBuf,
    name: String,
    /// What tells that it is still the same file.
    size: u64,
    changed: Option<SystemTime>,
}

/// What comes into the vault.
#[derive(Debug)]
pub(crate) struct Item {
    pub path: VaultPath,
    pub key: String,
    pub file: usize,
    pub content: Content,
}

#[derive(Debug)]
pub(crate) enum Content {
    Note(Box<Note>),
    Attachment(Resource),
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
    Read {
        location: PathBuf,
        source: io::Error,
    },
    #[error("{}", tr!("this is not an export of Evernote"))]
    NoNotes,
}

impl Source {
    /// Goes through the files. What is damaged is left out, with the reason.
    pub fn read(locations: &[PathBuf]) -> Result<Self, SourceError> {
        let mut source = Self::default();
        let mut reading = Reading::default();
        for location in locations {
            let notebook = Notebook::open(location).map_err(|source| SourceError::Read {
                location: location.clone(),
                source,
            })?;
            source.files.push(notebook);
            source.read_last(&mut reading);
        }
        if source.notes == 0 {
            return Err(SourceError::NoNotes);
        }
        Ok(source)
    }

    /// The name of the notebook, when there is only one.
    pub fn name(&self) -> Option<&str> {
        match &*self.files {
            [file] => Some(&file.name),
            _ => None,
        }
    }

    pub fn notebook_count(&self) -> usize {
        self.files.len()
    }

    pub fn note_count(&self) -> usize {
        self.notes
    }

    pub fn attachment_count(&self) -> usize {
        self.items.len() - self.notes
    }

    /// Reads a part of a file that [`Source::read`] found.
    pub(crate) fn part(
        &self,
        file: usize,
        range: &std::ops::Range<u64>,
    ) -> io::Result<BufReader<Take<File>>> {
        let notebook = &self.files[file];
        let mut file = File::open(&notebook.location)?;
        if Notebook::state(&file.metadata()?) != (notebook.size, notebook.changed) {
            return Err(io::Error::other(
                tr!("the export changed during the import").as_str(),
            ));
        }
        file.seek(SeekFrom::Start(range.start))?;
        Ok(BufReader::new(file.take(range.end - range.start)))
    }

    fn read_last(&mut self, reading: &mut Reading) {
        let Some(notebook) = self.files.last() else {
            return;
        };
        let (location, name) = (notebook.location.clone(), notebook.name.clone());
        let root = VaultPath::root();
        let Some(folder) = reading.names.take(&root, &portable(&name), &[""]) else {
            return;
        };
        let count = self.notes;
        if let Err(error) = self.read_notes(&location, &folder, reading) {
            let path = location.display().to_string();
            self.leave_out(path, error);
        }
        if self.notes > count {
            self.folders.push(folder);
        }
    }

    fn leave_out(&mut self, path: String, error: impl ToString) {
        let reason = LeftOutReason::Unreadable(error.to_string());
        self.left_out.push(LeftOut { path, reason });
    }

    fn read_notes(
        &mut self,
        location: &Path,
        folder: &VaultPath,
        reading: &mut Reading,
    ) -> Result<(), XmlError> {
        let mut start = 0;
        loop {
            let mut file = File::open(location)?;
            file.seek(SeekFrom::Start(start))?;
            let file = BufReader::with_capacity(1 << 16, file);
            let mut xml = Xml::starting_at(file, start);
            let broken = loop {
                let Some(name) = xml.first()? else {
                    return Ok(());
                };
                match &*name {
                    "en-export" => {}
                    "note" => {
                        let start = xml.position();
                        let mut note = Note::default();
                        if let Err(error) = note.read(&mut xml) {
                            let title = match &*note.title {
                                "" => tr!("a note without a title").as_str(),
                                title => title,
                            };
                            let path = format!("{}: {title}", folder.name());
                            self.leave_out(path, error);
                            break start;
                        }
                        self.add(note, folder, reading);
                    }
                    _ => xml.skip()?,
                }
            };
            // One damaged note does not take those after it along.
            let Some(next) = next_note(location, broken)? else {
                return Ok(());
            };
            start = next;
        }
    }

    fn add(&mut self, mut note: Note, folder: &VaultPath, reading: &mut Reading) {
        if note.title.is_empty() {
            "Untitled".clone_into(&mut note.title);
        }
        let key = match note.created {
            Some(created) => format!("{created}/{}", note.title),
            None => format!("{}/{}", hex(&note.content_hash), note.title),
        };
        // Someone can export a note twice, such as with its notebook and with all notes.
        if !reading.known.insert((key.clone(), note.content_hash)) {
            return;
        }
        let count = reading.keys.entry(key.clone()).or_default();
        *count += 1;
        let key = match *count {
            1 => key,
            count => format!("{key}/{count}"),
        };
        let name = portable(&note.title);
        let Some(path) = reading.names.take(folder, &name, &[".md"]) else {
            return;
        };
        let file = self.files.len() - 1;
        for resource in &note.resources {
            self.add_attachment(resource, &note.title, folder, reading);
        }
        let title = self.titles.entry(note.title.clone());
        title
            .and_modify(|known| *known = None)
            .or_insert_with(|| Some(path.clone()));
        self.notes += 1;
        self.items.push(Item {
            path,
            key,
            file,
            content: Content::Note(Box::new(note)),
        });
    }
    /// The same file can be in many notes, and comes once.
    fn add_attachment(
        &mut self,
        resource: &Resource,
        title: &str,
        folder: &VaultPath,
        reading: &mut Reading,
    ) {
        if self.attachments.contains_key(&resource.hash) {
            return;
        }
        let shown = resource.name.as_deref().unwrap_or(title);
        if resource.is_damaged {
            self.left_out.push(LeftOut {
                path: format!("{title}: {shown}"),
                reason: LeftOutReason::Unreadable(tr!("its data is damaged").into()),
            });
            return;
        }
        let (name, ending) = match &resource.name {
            Some(name) => file_name(name),
            None => (portable(title), String::new()),
        };
        let ending = match &*ending {
            "" => resource.ending(),
            ending => ending,
        };
        let place = folder.resolve(ATTACHMENTS).ok();
        let place = place.and_then(|folder| reading.names.take(&folder, &name, &[ending]));
        let Some(path) = place else {
            return;
        };
        self.attachments.insert(resource.hash, path.clone());
        self.items.push(Item {
            path,
            key: format!("file/{}", hex(&resource.hash)),
            file: self.files.len() - 1,
            content: Content::Attachment(resource.clone()),
        });
    }
}

/// Where the first note after `start` begins.
fn next_note(location: &Path, start: u64) -> io::Result<Option<u64>> {
    const NOTE: &[u8] = b"<note>";
    let mut file = File::open(location)?;
    file.seek(SeekFrom::Start(start))?;
    let mut file = BufReader::with_capacity(1 << 16, file);
    let (mut at, mut matched) = (start, 0);
    loop {
        let bytes = file.fill_buf()?;
        if bytes.is_empty() {
            return Ok(None);
        }
        for byte in bytes {
            at += 1;
            matched = match *byte {
                byte if byte == NOTE[matched] => matched + 1,
                b'<' => 1,
                _ => 0,
            };
            if matched == NOTE.len() {
                return Ok(Some(at - NOTE.len() as u64));
            }
        }
        let count = bytes.len();
        file.consume(count);
    }
}

/// What is known while the files are read.
#[derive(Default)]
struct Reading {
    names: Names,
    known: HashSet<(String, Hash)>,
    keys: HashMap<String, usize>,
}

impl Notebook {
    fn open(location: &Path) -> io::Result<Self> {
        let (size, changed) = Self::state(&fs::metadata(location)?);
        let name = location.file_stem().unwrap_or_default();
        Ok(Self {
            location: location.to_owned(),
            name: name.to_string_lossy().into_owned(),
            size,
            changed,
        })
    }

    fn state(metadata: &fs::Metadata) -> (u64, Option<SystemTime>) {
        (metadata.len(), metadata.modified().ok())
    }
}

pub(crate) fn hex(hash: &Hash) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}
