use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

use ignore::{WalkBuilder, WalkState};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    lookup,
    path::{CONFIG_FOLDER, VaultPath},
    snapshot::{Entry, FileStamp, differences},
};

const MAX_SCAN_THREADS: usize = 8;

const IGNORED_NAMES: [&str; 5] = [
    "Thumbs.db",
    "desktop.ini",
    "node_modules",
    ".DS_Store",
    ".git",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub location: PathBuf,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// Links are never followed, because their target can lie outside the vault.
    Symlink,
    UnsupportedName,
    DuplicateName,
    SpecialFile,
    Unreadable,
}

pub(crate) struct Scan {
    folder: VaultPath,
    children: FxHashMap<VaultPath, Vec<Entry>>,
    unreadable: FxHashSet<VaultPath>,
    pub skipped: Vec<Skipped>,
    /// Whether every folder could be read.
    pub is_complete: bool,
}

/// The names that the index leaves out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum HiddenNames {
    /// Every name that starts with a dot, and those that are never notes.
    #[default]
    LeftOut,
    /// Only those that are never notes.
    Shown,
}

impl HiddenNames {
    pub fn is_visible(self, name: &str) -> bool {
        let is_shown = match self {
            Self::LeftOut => !name.starts_with('.'),
            // The folder has only one name where the file system ignores case.
            Self::Shown => !name.eq_ignore_ascii_case(CONFIG_FOLDER),
        };
        is_shown && !IGNORED_NAMES.contains(&name)
    }
}

enum Visit {
    Entry(Entry),
    Skipped(Skipped),
    Unreadable(PathBuf),
    Failed,
}

impl Scan {
    pub fn read(location: &Path, folder: &VaultPath, hidden: HiddenNames) -> io::Result<Self> {
        fs::read_dir(location)?;
        let threads = thread::available_parallelism().map_or(1, usize::from);
        let (visits, visited) = mpsc::channel();
        WalkBuilder::new(location)
            .standard_filters(false)
            .follow_links(false)
            .threads(threads.min(MAX_SCAN_THREADS))
            .filter_entry(move |entry| {
                let name = entry.file_name().to_str();
                entry.depth() == 0 || name.is_none_or(|name| hidden.is_visible(name))
            })
            .build_parallel()
            .run(|| {
                let visits = visits.clone();
                Box::new(move |result| {
                    let visit = match result {
                        Ok(entry) if entry.depth() == 0 => return WalkState::Continue,
                        Ok(entry) => match visit(location, folder, &entry) {
                            Some(visit) => visit,
                            None => return WalkState::Continue,
                        },
                        Err(error) => match unreadable_path(&error) {
                            Some(path) => Visit::Unreadable(path.to_owned()),
                            None => {
                                log::warn!("vault scan: {error}");
                                Visit::Failed
                            }
                        },
                    };
                    match visits.send(visit) {
                        Ok(()) => WalkState::Continue,
                        Err(_) => WalkState::Quit,
                    }
                })
            });
        drop(visits);

        let mut scan = Self {
            folder: folder.clone(),
            children: FxHashMap::default(),
            unreadable: FxHashSet::default(),
            skipped: Vec::new(),
            is_complete: true,
        };
        for visit in visited {
            match visit {
                Visit::Entry(entry) => scan.add(entry),
                Visit::Skipped(skipped) => scan.skipped.push(skipped),
                Visit::Failed => scan.is_complete = false,
                Visit::Unreadable(path) => {
                    scan.is_complete = false;
                    scan.unreadable.extend(vault_path(location, folder, &path));
                    scan.skipped.push(Skipped {
                        location: path,
                        reason: SkipReason::Unreadable,
                    });
                }
            }
        }
        scan.drop_duplicate_names(location);
        Ok(scan)
    }

    fn add(&mut self, entry: Entry) {
        let path = entry.path().as_str();
        let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        match self.children.get_mut(parent) {
            Some(children) => children.push(entry),
            None => {
                let parent = entry.path().parent().unwrap_or_else(VaultPath::root);
                self.children.insert(parent, vec![entry]);
            }
        }
    }

    fn drop_duplicate_names(&mut self, location: &Path) {
        let folder = &self.folder;
        for children in self.children.values_mut() {
            children.sort_unstable_by(|left, right| {
                left.name()
                    .cmp(right.name())
                    .then_with(|| left.disk_name().cmp(right.disk_name()))
            });
            children.dedup_by(|entry, kept| {
                let duplicate = entry.path() == kept.path();
                if duplicate {
                    let mut location = location.to_owned();
                    let parent = entry.path().parent().unwrap_or_else(VaultPath::root);
                    location.extend(parent.components().skip(folder.components().count()));
                    location.push(entry.disk_name());
                    self.skipped.push(Skipped {
                        location,
                        reason: SkipReason::DuplicateName,
                    });
                }
                duplicate
            });
        }
    }

    pub fn into_children(mut self) -> Vec<Entry> {
        let folder = self.folder.clone();
        self.assemble(&folder)
    }

    fn assemble(&mut self, folder: &VaultPath) -> Vec<Entry> {
        let children = self.children.remove(folder).unwrap_or_default();
        children
            .into_iter()
            .map(|entry| {
                if !entry.is_folder() {
                    return entry;
                }
                let content = self.assemble(entry.path());
                entry.with_children(content)
            })
            .collect()
    }

    /// Splits off the paths at which the disk disagrees with `indexed`. Content of folders that
    /// could not be read is left out, because its absence proves nothing.
    pub fn compare(mut self, indexed: &Entry) -> (Vec<VaultPath>, Vec<Skipped>) {
        let unreadable = std::mem::take(&mut self.unreadable);
        let skipped = std::mem::take(&mut self.skipped);
        let folder = self.folder.clone();
        let scanned =
            Entry::folder(folder.clone(), folder.name()).with_children(self.into_children());
        let mut paths = Vec::new();
        differences(
            indexed.children(),
            scanned.children(),
            &|path| unreadable.contains(path),
            &mut paths,
        );
        (paths, skipped)
    }
}

fn visit(root: &Path, folder: &VaultPath, entry: &ignore::DirEntry) -> Option<Visit> {
    let skipped = |reason| {
        Some(Visit::Skipped(Skipped {
            location: entry.path().to_owned(),
            reason,
        }))
    };
    let Some(file_type) = entry.file_type() else {
        return skipped(SkipReason::SpecialFile);
    };
    if file_type.is_symlink() {
        return skipped(SkipReason::Symlink);
    }
    let (Some(path), Some(name)) = (
        vault_path(root, folder, entry.path()),
        entry.file_name().to_str(),
    ) else {
        return skipped(SkipReason::UnsupportedName);
    };
    if file_type.is_dir() {
        return Some(Visit::Entry(Entry::folder(path, name)));
    }
    if !file_type.is_file() {
        return skipped(SkipReason::SpecialFile);
    }
    match lookup::metadata(entry.path()) {
        Ok(metadata) => Some(Visit::Entry(Entry::file(
            path,
            name,
            FileStamp::new(&metadata),
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => skipped(SkipReason::Unreadable),
    }
}

pub(crate) fn vault_path(root: &Path, folder: &VaultPath, path: &Path) -> Option<VaultPath> {
    let below = path.strip_prefix(root).ok()?;
    if below.as_os_str().is_empty() {
        return Some(folder.clone());
    }
    folder.descendant_on_disk(below.to_str()?)
}

fn unreadable_path(error: &ignore::Error) -> Option<&Path> {
    match error {
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::WithDepth { err, .. } => unreadable_path(err),
        _ => None,
    }
}
