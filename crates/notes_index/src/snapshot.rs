use std::{
    cmp::Ordering,
    ops::Bound,
    sync::{Arc, OnceLock},
    time::SystemTime,
};

use imbl::{OrdMap, OrdSet, Vector};
use properties::{Collation, CollationError};
use vault::{FileStamp, VaultPath};

use crate::{
    LinkSyntax, Note,
    complete::{NoteNames, TagNames},
    file_ids::FileIds,
    tags::TagTree,
    target::{self, FileName, Target},
};

/// What the index knows at one moment.
///
/// A clone shares everything and costs a few reference counts. No method reads the disk or waits.
#[derive(Clone)]
pub struct Snapshot {
    pub(crate) files: Vector<Option<Arc<File>>>,
    /// The ids of removed files, to use again.
    pub(crate) free: Vector<FileId>,
    pub(crate) paths: OrdMap<VaultPath, FileId>,
    /// The files with a name, in the order in which a link prefers them.
    pub(crate) names: OrdMap<FileName, FileIds>,
    pub(crate) links: OrdMap<Target, FileIds>,
    pub(crate) tags: OrdMap<Arc<str>, FileIds>,
    pub(crate) properties: OrdMap<Arc<str>, FileIds>,
    pub(crate) mentions: OrdMap<Arc<str>, FileIds>,
    pub(crate) with_tasks: OrdSet<FileId>,
    pub(crate) inbox: Option<Arc<(VaultPath, Note)>>,
    pub(crate) waiting: usize,
    pub(crate) collation: Arc<Collation>,
    pub(crate) note_names: NoteNames,
    pub(crate) tag_views: Arc<TagViews>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FileId(pub u32);

/// A file of the vault that is not a folder.
#[derive(Debug)]
pub(crate) struct File {
    pub path: VaultPath,
    pub key: Arc<str>,
    pub note: Option<ReadNote>,
}

impl File {
    pub fn note(&self) -> Option<&Arc<Note>> {
        self.note.as_ref().map(|read| &read.note)
    }

    /// The name that links look for.
    pub fn name(&self) -> &str {
        target::name(&self.key)
    }
}

/// The size and the time of a file, which tell whether it changed since it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub size: u64,
    pub modified: SystemTime,
}

impl From<&FileStamp> for Stamp {
    fn from(stamp: &FileStamp) -> Self {
        Self {
            size: stamp.size,
            modified: stamp.modified,
        }
    }
}

/// A note with what the disk says about its file.
#[derive(Clone, Copy, Debug)]
pub struct NoteFile<'a> {
    pub path: &'a VaultPath,
    pub note: &'a Arc<Note>,
    pub size: u64,
    pub modified: SystemTime,
}

#[derive(Clone, Debug)]
pub(crate) struct ReadNote {
    pub note: Arc<Note>,
    /// Of the file from which the note was read.
    pub stamp: Stamp,
}

/// Made on first use from the tags of a snapshot, and shared until a tag changes.
#[derive(Default)]
pub(crate) struct TagViews {
    pub tree: OnceLock<TagTree>,
    pub names: OnceLock<TagNames>,
}

/// How a link names its file, from the vaguest to the most exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Match {
    /// Only the name is right.
    Name,
    /// The link has the last folders of the path.
    Suffix,
    /// The whole path from the root of the vault.
    Path,
    /// The path from the folder of the note.
    Near,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub file: FileId,
    pub by: Match,
}

impl Snapshot {
    pub(crate) fn new() -> Result<Self, CollationError> {
        Ok(Self {
            files: Vector::new(),
            free: Vector::new(),
            paths: OrdMap::new(),
            names: OrdMap::new(),
            links: OrdMap::new(),
            tags: OrdMap::new(),
            properties: OrdMap::new(),
            mentions: OrdMap::new(),
            with_tasks: OrdSet::new(),
            inbox: None,
            waiting: 0,
            collation: Arc::new(Collation::new("und")?),
            note_names: NoteNames::default(),
            tag_views: Arc::default(),
        })
    }

    /// How many notes changed and are not read again yet.
    pub fn waiting(&self) -> usize {
        self.waiting
    }

    /// The notes directly in a folder, by path.
    pub fn notes_in(&self, folder: &VaultPath) -> impl Iterator<Item = NoteFile<'_>> {
        let files = self.paths.range(folder.clone()..);
        files
            .take_while(|(path, _)| path.as_str().starts_with(folder.as_str()))
            .filter(|(path, _)| {
                if !path.is_markdown() {
                    return false;
                }
                let rest = path.as_str().strip_prefix(folder.as_str());
                let name = rest.and_then(|rest| rest.strip_prefix('/'));
                name.is_some_and(|name| !name.contains('/'))
            })
            .filter_map(|(path, id)| {
                let ReadNote { note, stamp } = self.file(*id)?.note.as_ref()?;
                Some(NoteFile {
                    path,
                    note,
                    size: stamp.size,
                    modified: stamp.modified,
                })
            })
    }

    /// The index of a note or a canvas, or nothing for other files and those that cannot be read.
    pub fn note(&self, path: &VaultPath) -> Option<&Arc<Note>> {
        self.file(self.id(path)?)?.note()
    }

    /// Every note that has been read, by path.
    pub fn notes(&self) -> impl Iterator<Item = (&VaultPath, &Arc<Note>)> {
        let notes = self.paths.iter().filter(|(path, _)| path.is_markdown());
        notes.filter_map(|(path, id)| Some((path, self.file(*id)?.note()?)))
    }

    /// The task inbox of the vault, which is not one of its notes.
    pub fn inbox(&self) -> Option<&Note> {
        self.inbox.as_ref().map(|inbox| &inbox.1)
    }

    pub(crate) fn id(&self, path: &VaultPath) -> Option<FileId> {
        self.paths.get(path).copied()
    }

    pub(crate) fn file(&self, id: FileId) -> Option<&Arc<File>> {
        self.files.get(id.0 as usize)?.as_ref()
    }

    /// The paths of files, in order.
    pub(crate) fn paths_of(&self, ids: impl IntoIterator<Item = FileId>) -> Vec<&VaultPath> {
        let paths = ids.into_iter().filter_map(|id| Some(&self.file(id)?.path));
        let mut paths: Vec<_> = paths.collect();
        paths.sort_unstable();
        paths
    }

    /// The file at `path` and those below it.
    pub(crate) fn files_within(&self, path: &VaultPath) -> Vec<(VaultPath, FileId)> {
        let below = format!("{path}/");
        let range = (Bound::Included(below.as_str()), Bound::Unbounded);
        let below = self
            .paths
            .range::<_, str>(range)
            .take_while(|(other, _)| other.as_str().starts_with(&below));
        let itself = self.paths.get_key_value(path);
        itself
            .into_iter()
            .chain(below)
            .map(|(path, id)| (path.clone(), *id))
            .collect()
    }

    /// Orders the files with one name as links prefer them: notes, then the shortest path.
    pub(crate) fn preference(&self, left: &File, right: &File) -> Ordering {
        let length = |file: &File| file.key.encode_utf16().count();
        (right.path.is_markdown().cmp(&left.path.is_markdown()))
            .then_with(|| length(left).cmp(&length(right)))
            .then_with(|| self.collation.compare(&left.key, &right.key))
            .then_with(|| left.path.cmp(&right.path))
    }

    /// Where a link in the note or canvas at `source` leads. A card names its file by the whole
    /// path, and never shows another file with the same name.
    pub(crate) fn find(
        &self,
        syntax: LinkSyntax,
        target: &str,
        source: &VaultPath,
    ) -> Option<Found> {
        let found = self.resolve(&Target::of(syntax, target, source)?)?;
        (syntax != LinkSyntax::Card || found.by == Match::Path).then_some(found)
    }

    /// The one place that decides which file a target names.
    pub(crate) fn resolve(&self, target: &Target) -> Option<Found> {
        let candidates = self.names.get(target.name())?;
        let files = || {
            candidates
                .iter()
                .filter_map(|id| Some((*id, self.file(*id)?.as_ref())))
        };
        let has_folder = target.path.contains('/');
        [true, false].into_iter().find_map(|is_note| {
            let mut best: Option<Found> = None;
            for (file, entry) in files().filter(|(_, file)| file.path.is_markdown() == is_note) {
                let by = if target.near.as_ref() == Some(&entry.key) {
                    Match::Near
                } else if target.path == entry.key {
                    Match::Path
                } else if has_folder && ends_with_path(&entry.key, &target.path) {
                    Match::Suffix
                } else {
                    Match::Name
                };
                // Paths that differ only in case are both exact, and then the last one counts.
                if best.is_none_or(|best| by > best.by || by == best.by && by >= Match::Path) {
                    best = Some(Found { file, by });
                }
            }
            best
        })
    }
}

fn ends_with_path(path: &str, end: &str) -> bool {
    path.strip_suffix(end)
        .is_some_and(|folder| folder.ends_with('/'))
}
