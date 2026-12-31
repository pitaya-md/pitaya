use std::{
    cmp::Ordering,
    fs::{File, Metadata},
    io,
    path::{Path, PathBuf},
    slice,
    sync::Arc,
    time::SystemTime,
};

use crate::{
    order::{compare_utf16, sort_key},
    path::{CaseRule, VaultPath},
};

#[derive(Debug, Clone)]
pub struct Snapshot {
    root: Entry,
    case: CaseRule,
    version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry(Arc<EntryData>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct EntryData {
    path: VaultPath,
    sort_key: Box<str>,
    /// Set when the name on disk is not in NFC and the file system may tell the two apart.
    disk_name: Option<Box<str>>,
    kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EntryKind {
    File(FileStamp),
    Folder(Vec<Entry>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size: u64,
    pub modified: SystemTime,
    pub created: Option<SystemTime>,
    pub(crate) inode: u64,
}

impl FileStamp {
    /// Whether both describe one file, which another program may have renamed in between.
    pub fn is_same_file(&self, other: &Self) -> bool {
        if cfg!(unix) {
            return self.inode != 0 && self.inode == other.inode && self.created == other.created;
        }
        self.created.is_some() && self == other
    }

    /// When the file was made, where the vault can keep that. On Linux a saved note is a new file
    /// with the time of the save.
    pub fn made(&self) -> Option<SystemTime> {
        self.created.filter(|_| !cfg!(target_os = "linux"))
    }

    pub(crate) fn new(metadata: &Metadata) -> Self {
        Self {
            size: metadata.len(),
            modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            created: metadata.created().ok(),
            inode: inode(metadata),
        }
    }
}

/// What tells a file or folder from a later one in the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileId(u64);

#[cfg(unix)]
impl FileId {
    pub fn at(location: &Path) -> io::Result<Self> {
        Ok(Self(inode(&location.metadata()?)))
    }

    /// The link itself, where `location` is one.
    pub fn of_link(location: &Path) -> io::Result<Self> {
        Ok(Self(inode(&location.symlink_metadata()?)))
    }

    pub fn of(file: &File) -> io::Result<Self> {
        Ok(Self(inode(&file.metadata()?)))
    }
}

#[cfg(windows)]
impl FileId {
    pub fn at(location: &Path) -> io::Result<Self> {
        Self::new(winapi_util::Handle::from_path_any(location)?)
    }

    /// The link itself, where `location` is one.
    pub fn of_link(location: &Path) -> io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let mut options = File::options();
        options
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        Self::of(&options.open(location)?)
    }

    pub fn of(file: &File) -> io::Result<Self> {
        Self::new(winapi_util::HandleRef::from_file(file))
    }

    fn new(handle: impl winapi_util::AsHandleRef) -> io::Result<Self> {
        Ok(Self(winapi_util::file::information(handle)?.file_index()))
    }
}

/// Windows has a number like this too, but only for an open file. A scan opens none.
#[cfg(unix)]
fn inode(metadata: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(metadata)
}

#[cfg(not(unix))]
fn inode(_: &Metadata) -> u64 {
    0
}

impl Entry {
    fn new(path: VaultPath, disk_name: &str, kind: EntryKind) -> Self {
        let name = path.name();
        Self(Arc::new(EntryData {
            sort_key: sort_key(name),
            disk_name: (name != disk_name).then(|| disk_name.into()),
            path,
            kind,
        }))
    }

    pub(crate) fn file(path: VaultPath, disk_name: &str, stamp: FileStamp) -> Self {
        Self::new(path, disk_name, EntryKind::File(stamp))
    }

    pub(crate) fn folder(path: VaultPath, disk_name: &str) -> Self {
        Self::new(path, disk_name, EntryKind::Folder(Vec::new()))
    }

    pub fn path(&self) -> &VaultPath {
        &self.0.path
    }

    pub fn name(&self) -> &str {
        self.0.path.name()
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.0.kind, EntryKind::Folder(_))
    }

    pub fn stamp(&self) -> Option<&FileStamp> {
        match &self.0.kind {
            EntryKind::File(stamp) => Some(stamp),
            EntryKind::Folder(_) => None,
        }
    }

    pub fn children(&self) -> &[Entry] {
        match &self.0.kind {
            EntryKind::File(_) => &[],
            EntryKind::Folder(children) => children,
        }
    }

    pub fn descendants(&self) -> Descendants<'_> {
        Descendants {
            pending: vec![self.children().iter()],
        }
    }

    pub(crate) fn disk_name(&self) -> &str {
        self.0.disk_name.as_deref().unwrap_or(self.name())
    }

    pub(crate) fn with_children(mut self, mut children: Vec<Entry>) -> Self {
        children.sort_unstable_by(Self::display_order);
        Arc::make_mut(&mut self.0).kind = EntryKind::Folder(children);
        self
    }

    pub(crate) fn moved_to(&self, path: VaultPath) -> Self {
        let kind = self.kind_below(&path);
        let name = path.name().to_owned();
        Self::new(path, &name, kind)
    }

    fn kind_below(&self, path: &VaultPath) -> EntryKind {
        match &self.0.kind {
            EntryKind::File(stamp) => EntryKind::File(*stamp),
            EntryKind::Folder(children) => EntryKind::Folder(
                children
                    .iter()
                    .map(|child| {
                        let path = path.child(child.name());
                        Self(Arc::new(EntryData {
                            kind: child.kind_below(&path),
                            path,
                            sort_key: child.0.sort_key.clone(),
                            disk_name: child.0.disk_name.clone(),
                        }))
                    })
                    .collect(),
            ),
        }
    }

    pub(crate) fn display_order(left: &Self, right: &Self) -> Ordering {
        left.compare_to(right.is_folder(), &right.0.sort_key)
            .then_with(|| compare_utf16(left.name(), right.name()))
    }

    fn compare_to(&self, is_folder: bool, sort_key: &str) -> Ordering {
        is_folder
            .cmp(&self.is_folder())
            .then_with(|| compare_utf16(&self.0.sort_key, sort_key))
    }
}

pub struct Descendants<'a> {
    pending: Vec<slice::Iter<'a, Entry>>,
}

impl<'a> Iterator for Descendants<'a> {
    type Item = &'a Entry;

    fn next(&mut self) -> Option<&'a Entry> {
        loop {
            match self.pending.last_mut()?.next() {
                Some(entry) => {
                    if entry.is_folder() {
                        self.pending.push(entry.children().iter());
                    }
                    return Some(entry);
                }
                None => {
                    self.pending.pop();
                }
            }
        }
    }
}

pub(crate) struct Resolved {
    pub path: VaultPath,
    pub location: PathBuf,
}

impl Snapshot {
    pub(crate) fn new(children: Vec<Entry>, case: CaseRule) -> Self {
        Self {
            root: Entry::folder(VaultPath::root(), "").with_children(children),
            case,
            version: 0,
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn root(&self) -> &Entry {
        &self.root
    }

    pub fn entries(&self) -> Descendants<'_> {
        self.root.descendants()
    }

    pub fn entry(&self, path: &VaultPath) -> Option<&Entry> {
        path.components().try_fold(&self.root, |folder, name| {
            Some(&folder.children()[self.position(folder.children(), name)?])
        })
    }

    pub fn contains(&self, path: &VaultPath) -> bool {
        self.entry(path).is_some()
    }

    pub fn available_path(&self, path: &VaultPath) -> VaultPath {
        numbered_paths(path)
            .find(|candidate| !self.contains(candidate))
            .unwrap_or_else(|| path.clone())
    }

    /// Where a file is below the folder of the vault, with the names as the disk spells them.
    pub fn disk_path(&self, path: &VaultPath) -> PathBuf {
        self.resolve(path).location
    }

    pub(crate) fn resolve(&self, path: &VaultPath) -> Resolved {
        let mut location = PathBuf::new();
        let mut known = Some(&self.root);
        let mut spelling = VaultPath::root();
        for name in path.components() {
            known = known.and_then(|folder| {
                Some(&folder.children()[self.position(folder.children(), name)?])
            });
            match known {
                Some(entry) => {
                    location.push(entry.disk_name());
                    spelling = entry.path().clone();
                }
                None => {
                    location.push(name);
                    spelling = spelling.child(name);
                }
            }
        }
        Resolved {
            path: spelling,
            location,
        }
    }

    /// The outermost folder on the way to `path` that is not indexed as a folder, or `path`.
    pub(crate) fn outermost_unindexed(&self, path: &VaultPath) -> VaultPath {
        let mut folder = &self.root;
        for name in path.parent().iter().flat_map(VaultPath::components) {
            let child = self
                .position(folder.children(), name)
                .map(|index| &folder.children()[index])
                .filter(|child| child.is_folder());
            match child {
                Some(child) => folder = child,
                None => return folder.path().child(name),
            }
        }
        path.clone()
    }

    fn position(&self, children: &[Entry], name: &str) -> Option<usize> {
        let key = sort_key(name);
        [true, false].into_iter().find_map(|is_folder| {
            let start = children.partition_point(|child| child.compare_to(is_folder, &key).is_lt());
            children[start..]
                .iter()
                .take_while(|child| child.compare_to(is_folder, &key).is_eq())
                .position(|child| self.case.same_name(child.name(), name))
                .map(|offset| start + offset)
        })
    }

    fn children_mut(&mut self, folder: &VaultPath) -> Option<&mut Vec<Entry>> {
        let mut positions = Vec::new();
        let mut current = &self.root;
        for name in folder.components() {
            let index = self.position(current.children(), name)?;
            current = &current.children()[index];
            positions.push(index);
        }
        if !current.is_folder() {
            return None;
        }

        let mut entry = &mut self.root;
        for index in positions {
            match &mut Arc::make_mut(&mut entry.0).kind {
                EntryKind::Folder(children) => entry = &mut children[index],
                EntryKind::File(_) => return None,
            }
        }
        match &mut Arc::make_mut(&mut entry.0).kind {
            EntryKind::Folder(children) => Some(children),
            EntryKind::File(_) => None,
        }
    }

    pub(crate) fn advance(&mut self) {
        self.version += 1;
    }

    pub(crate) fn insert(&mut self, entry: Entry) -> bool {
        let Some(folder) = entry.path().parent() else {
            return false;
        };
        self.remove(entry.path());
        let Some(children) = self.children_mut(&folder) else {
            return false;
        };
        let index = children.partition_point(|child| Entry::display_order(child, &entry).is_lt());
        children.insert(index, entry);
        true
    }

    pub(crate) fn remove(&mut self, path: &VaultPath) -> Option<Entry> {
        let folder = path.parent()?;
        let index = self.position(self.entry(&folder)?.children(), path.name())?;
        Some(self.children_mut(&folder)?.remove(index))
    }

    pub(crate) fn relocate(&mut self, from: &VaultPath, to: &VaultPath) -> bool {
        let has_folder = to
            .parent()
            .and_then(|folder| self.entry(&folder))
            .is_some_and(Entry::is_folder);
        if !has_folder {
            return false;
        }
        match self.remove(from) {
            Some(entry) => self.insert(entry.moved_to(to.clone())),
            None => false,
        }
    }
}

pub(crate) fn numbered_paths(path: &VaultPath) -> impl Iterator<Item = VaultPath> {
    let folder = path.parent().unwrap_or_else(VaultPath::root);
    let (stem, extension) = path.split_extension();
    let stem = stem.to_owned();
    let extension = extension.map_or_else(String::new, |extension| format!(".{extension}"));
    std::iter::once(path.clone())
        .chain((2u32..).map(move |number| folder.child(&format!("{stem} {number}{extension}"))))
}

/// Paths at which a scan and the index disagree. A new or missing folder stands for its content.
pub(crate) fn differences(
    indexed: &[Entry],
    scanned: &[Entry],
    is_unreadable: &impl Fn(&VaultPath) -> bool,
    found: &mut Vec<VaultPath>,
) {
    let (mut left, mut right) = (indexed.iter().peekable(), scanned.iter().peekable());
    loop {
        let order = match (left.peek(), right.peek()) {
            (None, None) => return,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(old), Some(new)) => Entry::display_order(old, new),
        };
        let old = if order.is_le() { left.next() } else { None };
        let new = if order.is_ge() { right.next() } else { None };
        match (old, new) {
            (Some(old), Some(new)) if old.is_folder() => {
                if !is_unreadable(new.path()) {
                    differences(old.children(), new.children(), is_unreadable, found);
                }
            }
            (Some(old), Some(new)) if old.stamp() == new.stamp() => {}
            (Some(entry), _) | (None, Some(entry)) => found.push(entry.path().clone()),
            (None, None) => return,
        }
    }
}
